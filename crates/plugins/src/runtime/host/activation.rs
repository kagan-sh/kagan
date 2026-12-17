use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{App, AppContext as _, AsyncApp, Context, Entity, Task, WeakEntity};
use kg_core::Workspace;
use kg_domain::{OpError, PluginId};
use serde_json::{Map, Value};

use crate::host::{Bridge, ScriptRuntime};
use crate::jobs::Jobs;
use crate::manifest::{self, AgentChoice, Grant, Setting, Tool};
use crate::module::HostModule;
use crate::{
    Level, Result, area, commands, downloads, process, schedule, secret, sidecar, watchdog,
};

use super::{Active, Discovered, Hold, Loaded, Loading, PluginHost, Schema, hold};

pub(crate) fn discover(root: &Path, data_dir: &Path) -> Result<Discovered> {
    let manifest = manifest::read(root, data_dir)?;
    let icon = manifest
        .icon
        .as_ref()
        .and_then(|path| {
            let root = dunce::canonicalize(root).ok()?;
            let path = dunce::canonicalize(root.join(path)).ok()?;
            path.starts_with(&root)
                .then_some(path)
                .and_then(|path| std::fs::read(path).ok())
        })
        .unwrap_or_default();
    let schemas = manifest
        .tools
        .iter()
        .map(|tool| {
            let invalid = |message: String| {
                OpError::Invalid(format!(
                    "plugin {} tool {} input {}: {message}",
                    manifest.id,
                    tool.name,
                    tool.input.display()
                ))
            };
            let text = std::fs::read_to_string(root.join(&tool.input))
                .map_err(|error| invalid(error.to_string()))?;
            let value: Value =
                serde_json::from_str(&text).map_err(|error| invalid(error.to_string()))?;
            if value["type"] != "object" {
                return Err(invalid("the schema must have type object".into()));
            }
            let validator = crate::schema::Validator::compile(&value).map_err(invalid)?;
            Ok(Schema { value, validator })
        })
        .collect::<Result<_>>()?;
    let themes = manifest.themes(root).map_err(|message| {
        OpError::Invalid(format!(
            "{} in {}: {message}",
            manifest::FILE,
            root.display()
        ))
    })?;
    Ok(Discovered {
        manifest,
        schemas,
        icon,
        themes,
    })
}

pub(crate) async fn activate(
    host: &Entity<PluginHost>,
    record: &kg_domain::Plugin,
    discovered: Option<Discovered>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let discovered = if let Some(discovered) = discovered {
        discovered
    } else {
        let root = record.root.clone();
        let data_dir = host.read_with(cx, |host, _| host.data_dir.clone());
        cx.background_spawn(async move { discover(&root, &data_dir) })
            .await?
    };
    if discovered.manifest.id != record.id {
        return Err(OpError::Invalid(format!(
            "{} holds plugin {}, not {}",
            record.root.display(),
            discovered.manifest.id,
            record.id
        )));
    }
    if let Some(reason) = discovered.manifest.outdated() {
        let id = record.id.clone();
        host.update(cx, |host, cx| {
            host.unload(&id, cx);
            host.active.remove(&id);
            host.warnings.remove(&id);
            host.outdated.insert(id, reason);
            cx.notify();
        });
        return Ok(());
    }
    let approved = crate::ops::approved(record)?;
    let asked = Grant::of(&discovered.manifest, &record.root);
    if !asked.within(&approved) {
        host.update(cx, |host, cx| {
            host.end_activation(&record.id);
            host.unload(&record.id, cx);
            host.active.remove(&record.id);
        });
        return Err(OpError::Invalid(format!(
            "plugin {id} needs approval for: {}; run `kg plugin update {id}` from a thread",
            asked.added(&approved).join(", "),
            id = record.id
        )));
    }
    let mut grant = approved.intersect(&asked);
    let paused = host.update(cx, |host, _| host.pause_activation(&record.id));
    let workspace = cx.update(|cx| Workspace::global(cx));
    grant.keep_paths(&stored_grant(&record.id, &workspace, cx).await?);
    let declared = &discovered.manifest.settings;
    let (settings, agents) = stored_settings(&record.id, declared, &workspace, cx).await?;
    load_secrets(host, &record.id, discovered.manifest.settings.secrets(), cx).await;
    let bindings = plugin_setting(&record.id, &workspace, commands::BINDINGS, cx).await?;
    let bindings = bindings
        .map(serde_json::from_value)
        .transpose()
        .map_err(|error| OpError::Failed(error.to_string()))?
        .unwrap_or_default();
    host.update(cx, |host, cx| {
        host.unload(&record.id, cx);
        let generation = host
            .active
            .get(&record.id)
            .map_or(0, |active| active.generation);
        host.begin_activation(&record.id);
        host.warnings.remove(&record.id);
        host.outdated.remove(&record.id);
        let manifest = &discovered.manifest;
        let identity = (manifest.name.clone(), manifest.version.clone());
        host.identities.insert(record.id.clone(), identity);
        let schedules = schedule::start(&record.id, &manifest.schedules, cx);
        host.active.insert(
            record.id.clone(),
            Active {
                root: record.root.clone(),
                manifest: discovered.manifest,
                icon: discovered.icon,
                themes: discovered.themes,
                grant,
                schemas: discovered.schemas,
                settings: Rc::new(RefCell::new(settings)),
                agents: Rc::new(RefCell::new(agents)),
                bindings,
                fault: None,
                loaded: None,
                loading: None,
                generation,
                _schedules: schedules,
            },
        );
        cx.notify();
    });
    paused.commit();
    hold(host, Hold::Activation, cx).await;
    Ok(())
}

async fn stored_grant(
    id: &PluginId,
    workspace: &Entity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<Grant> {
    let id = id.clone();
    let plugins = workspace
        .read_with(cx, |workspace, _| workspace.plugins())
        .await?;
    let Some(plugin) = plugins.into_iter().find(|plugin| plugin.id == id) else {
        return Ok(Grant::default());
    };
    Ok(serde_json::from_value(plugin.approved).unwrap_or_default())
}

// The stored settings, with the agent picks kept apart from them.
async fn stored_settings(
    id: &PluginId,
    declared: &manifest::Settings,
    workspace: &Entity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<(Map<String, Value>, BTreeMap<String, Option<AgentChoice>>)> {
    let mut settings = Map::new();
    let mut agents = BTreeMap::new();
    for (key, setting) in declared.iter() {
        let stored = plugin_setting(id, workspace, key, cx).await?;
        match setting {
            Setting::Provider { .. } => {
                let choice = stored.and_then(|value| serde_json::from_value(value).ok());
                agents.insert(key.clone(), choice);
            }
            Setting::Secret { .. } => {
                // A key that was a plain setting before keeps no copy of its value in the database.
                if stored.is_some_and(|value| !value.is_null()) {
                    workspace
                        .read_with(cx, |workspace, _| {
                            workspace.set_plugin_value(id.clone(), key.clone(), Value::Null)
                        })
                        .await?;
                }
                settings.insert(key.clone(), Value::Null);
            }
            Setting::Project { .. } => {
                let value = stored
                    .filter(|value| value.is_null() || value.is_string())
                    .unwrap_or_else(|| setting.default_value());
                settings.insert(key.clone(), value);
            }
            Setting::Number { .. } => {
                let value = stored
                    .and_then(number_value)
                    .unwrap_or_else(|| setting.default_value());
                settings.insert(key.clone(), value);
            }
            Setting::String { .. }
            | Setting::Boolean { .. }
            | Setting::Select { .. }
            | Setting::Folder { .. } => {
                let value = stored.unwrap_or_else(|| setting.default_value());
                settings.insert(key.clone(), value);
            }
        }
    }
    Ok((settings, agents))
}

fn number_value(value: Value) -> Option<Value> {
    match value {
        Value::Number(number) if number.as_f64().is_some_and(f64::is_finite) => {
            Some(Value::Number(number))
        }
        Value::String(text) => match serde_json::from_str::<Value>(text.trim()) {
            Ok(Value::Number(number)) if number.as_f64().is_some_and(f64::is_finite) => {
                Some(Value::Number(number))
            }
            _ => None,
        },
        _ => None,
    }
}

// A secret the keychain will not give is left unset and named in the plugin log.
async fn load_secrets(
    host: &Entity<PluginHost>,
    id: &PluginId,
    declared: Vec<String>,
    cx: &mut AsyncApp,
) {
    let store = host.read_with(cx, |host, _| host.secrets.clone());
    let id = id.clone();
    cx.background_spawn(async move {
        for problem in store.load(&id, &declared) {
            store.note(&id, Level::Warn, &problem);
        }
    })
    .await;
}

async fn plugin_setting(
    id: &PluginId,
    workspace: &Entity<Workspace>,
    key: &str,
    cx: &mut AsyncApp,
) -> Result<Option<Value>> {
    workspace
        .read_with(cx, |workspace, _| {
            workspace.plugin_value(id.clone(), key.to_owned())
        })
        .await
}
struct Prepared {
    modules: Vec<HostModule>,
    fetch: Vec<manifest::Fetch>,
    processes: Entity<process::Processes>,
    downloads: downloads::Downloads,
    sidecar: sidecar::Sidecar,
    #[cfg(unix)]
    watches: crate::runtime::watch::Watches,
}

impl Active {
    pub(super) fn value(&self, key: &str) -> Option<Value> {
        match self.agents.borrow().get(key) {
            Some(choice) => serde_json::to_value(choice).ok(),
            None => self.settings.borrow().get(key).cloned(),
        }
    }

    pub(crate) fn set(&self, key: &str, setting: &Setting, value: Value) -> Result<()> {
        if let Setting::Provider { .. } = setting {
            let choice = serde_json::from_value(value)?;
            self.agents
                .borrow_mut()
                .insert(key.to_owned(), Some(choice));
        } else {
            self.settings.borrow_mut().insert(key.to_owned(), value);
        }
        Ok(())
    }

    fn prepare(
        &self,
        load: &Prepare<'_>,
        jobs: &Rc<Jobs>,
        secrets: &secret::Store,
        #[cfg(unix)] watcher: &kg_watch::Watcher,
        cx: &mut App,
    ) -> Result<Prepared> {
        let (id, data, workspace_dir) = (load.0, load.1, load.2);
        let failed = |error: &dyn std::fmt::Display| {
            OpError::Failed(format!("plugin {id} failed to load: {error}"))
        };
        let mut read = vec![self.root.clone(), data.to_owned()];
        // Only a folder a person approved, and only while the setting still holds it.
        read.extend(
            self.grant
                .paths
                .iter()
                .filter(|(key, path)| {
                    self.settings.borrow().get(*key).and_then(Value::as_str) == path.to_str()
                })
                .map(|(_, path)| path.clone()),
        );
        for entry in &self.grant.powers.read {
            if let Some(folder) =
                crate::manifest::read_root(entry, workspace_dir).map_err(|error| failed(&error))?
            {
                read.push(folder);
            }
        }
        let powers = &self.grant.powers;
        for fetch in &powers.fetch {
            fetch.kind().map_err(|error| failed(&error))?;
        }
        let processes = cx.new(|_| process::Processes::default());
        let downloads = downloads::Downloads::default();
        #[cfg(unix)]
        let registry = crate::runtime::watch::Watches::new();
        let sidecar = sidecar::Sidecar::new(
            id.clone(),
            data.to_owned(),
            &self.grant,
            secrets.clone(),
            processes.clone(),
        );
        let bound = area::Bound {
            grant: &self.grant,
            root: &self.root,
            read_roots: &read,
            processes: &processes,
            downloads: downloads.shared(),
            #[cfg(unix)]
            watcher,
            #[cfg(unix)]
            watches: &registry,
            sidecar: &sidecar,
        };
        let modules = area::modules(
            id,
            area::Values {
                settings: self.settings.clone(),
                secrets: secrets.clone(),
                status: self.manifest.ui.status.clone(),
            },
            jobs,
            Some(&bound),
            data,
        )
        .into_iter()
        .filter(|(gate, _)| match gate {
            area::Gate::Always => true,
            area::Gate::Area(area) => powers.areas.contains(area),
            area::Gate::Downloads => !powers.downloads.is_empty(),
            area::Gate::Sidecar => !powers.sidecar.is_empty(),
        })
        .map(|(_, module)| module)
        .collect();
        Ok(Prepared {
            modules,
            fetch: powers.fetch.clone(),
            processes,
            downloads,
            sidecar,
            #[cfg(unix)]
            watches: registry,
        })
    }

    pub(super) fn tool(&self, name: &str) -> Option<(&Tool, &Schema)> {
        self.manifest
            .tools
            .iter()
            .zip(&self.schemas)
            .find(|(tool, _)| tool.name == name)
    }
}

struct Prepare<'a>(&'a PluginId, &'a Path, &'a Path);

struct InFlight {
    modules: Vec<HostModule>,
    fetch: Vec<manifest::Fetch>,
    processes: Entity<process::Processes>,
    downloads: downloads::Downloads,
    sidecar: sidecar::Sidecar,
    #[cfg(unix)]
    watches: crate::runtime::watch::Watches,
    #[cfg(unix)]
    watcher: kg_watch::Watcher,
    jobs: Rc<Jobs>,
    root: PathBuf,
    entry: String,
    data: PathBuf,
    secrets: secret::Store,
}

struct ScriptLoaded {
    script: kg_script::Script,
    bridge: Bridge,
    wakeup: async_channel::Receiver<()>,
    jobs: Rc<Jobs>,
    processes: Entity<process::Processes>,
    downloads: downloads::Downloads,
    sidecar: sidecar::Sidecar,
    #[cfg(unix)]
    watches: crate::runtime::watch::Watches,
}

fn start_script(
    cx: &mut App,
    id: &PluginId,
    in_flight: InFlight,
) -> std::result::Result<ScriptLoaded, String> {
    let InFlight {
        modules,
        fetch,
        processes,
        downloads,
        sidecar,
        #[cfg(unix)]
        watches,
        #[cfg(unix)]
        watcher,
        jobs,
        root,
        entry,
        data,
        secrets,
    } = in_flight;
    let (bridge, wakeup) = Bridge::new();
    let log_secrets = secrets.clone();
    let log_id = id.clone();
    let log_background = cx.background_executor().clone();
    let mut script_modules =
        kg_script::HostModules::new()
            .data_dir(&data)
            .log(move |level, message| {
                let level = match level {
                    kg_script::LogLevel::Debug => Level::Debug,
                    kg_script::LogLevel::Info => Level::Info,
                    kg_script::LogLevel::Warn => Level::Warn,
                    kg_script::LogLevel::Error => Level::Error,
                };
                let secrets = log_secrets.clone();
                let id = log_id.clone();
                let message = message.to_owned();
                log_background
                    .spawn(async move { secrets.note(&id, level, &message) })
                    .detach();
            });
    for module in modules {
        script_modules = script_modules.module(module.bind(&bridge));
    }
    script_modules = crate::fetch::install(script_modules, &bridge, &fetch, &downloads.shared());
    script_modules = crate::local_storage::install(script_modules, &data, id, &secrets);
    let loaded = area::enter_app(cx, || {
        kg_script::Script::load(&root, &entry, script_modules, kg_script::Limits::default())
    });
    match loaded {
        Ok(script) => Ok(ScriptLoaded {
            script,
            bridge,
            wakeup,
            jobs,
            processes,
            downloads,
            sidecar,
            #[cfg(unix)]
            watches,
        }),
        Err(error) => {
            processes.update(cx, |processes, _| {
                processes.close();
            });
            downloads.close();
            #[cfg(unix)]
            watches.close(&watcher);
            Err(error.to_string())
        }
    }
}

impl PluginHost {
    fn join_loading(
        &mut self,
        id: &PluginId,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<Rc<Jobs>>>> {
        self.active
            .get(id)
            .and_then(|active| active.loading.as_ref())?;
        let (sender, receiver) = async_channel::bounded(1);
        if let Some(loading) = self
            .active
            .get_mut(id)
            .and_then(|active| active.loading.as_mut())
        {
            loading.waiters.push(sender);
        }
        let unloaded = format!("plugin {id} was unloaded while loading");
        Some(cx.spawn(async move |_, _| {
            receiver
                .recv()
                .await
                .unwrap_or_else(|_| Err(OpError::Failed(unloaded)))
        }))
    }

    pub(crate) fn load(&mut self, id: &PluginId, cx: &mut Context<Self>) -> Task<Result<Rc<Jobs>>> {
        // A load whose script failed is dead: retire it before handing out its queue again.
        let crashed = self
            .active
            .get(id)
            .and_then(|active| active.loaded.as_ref())
            .is_some_and(|loaded| loaded.watchdog.error.is_some());
        if crashed {
            self.unload(id, cx);
        }
        if let Some(jobs) = self
            .active
            .get(id)
            .and_then(|active| active.loaded.as_ref())
            .map(|loaded| loaded.jobs.clone())
        {
            return Task::ready(Ok(jobs));
        }
        if let Some(waiting) = self.join_loading(id, cx) {
            return waiting;
        }
        let data = self.plugin_data(id);
        if let Err(error) = std::fs::create_dir_all(&data)
            .map_err(|error| OpError::Failed(format!("plugin {id} failed to load: {error}")))
        {
            return Task::ready(Err(error));
        }
        #[cfg(unix)]
        let watcher = self.watcher.clone();
        let Some(active) = self.active.get_mut(id) else {
            return Task::ready(Err(OpError::NotFound(format!(
                "plugin {id} is not enabled"
            ))));
        };
        let jobs = Jobs::new();
        let load = Prepare(id, &data, &self.data_dir);
        let Prepared {
            modules,
            fetch,
            processes,
            downloads,
            sidecar,
            #[cfg(unix)]
            watches,
        } = match active.prepare(
            &load,
            &jobs,
            &self.secrets,
            #[cfg(unix)]
            &watcher,
            cx,
        ) {
            Ok(prepared) => prepared,
            Err(error) => return Task::ready(Err(error)),
        };
        self.next_generation += 1;
        let generation = self.next_generation;
        active.generation = generation;
        let (starter, receiver) = async_channel::bounded(1);
        active.loading = Some(Loading {
            generation,
            waiters: vec![starter],
        });
        let in_flight = InFlight {
            modules,
            fetch,
            processes,
            downloads,
            sidecar,
            #[cfg(unix)]
            watches,
            #[cfg(unix)]
            watcher,
            jobs,
            root: active.root.clone(),
            entry: active.manifest.entry.clone(),
            data,
            secrets: self.secrets.clone(),
        };
        let id = id.clone();
        let unloaded = format!("plugin {id} was unloaded while loading");
        let unloaded_driver = unloaded.clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx.update(|cx| start_script(cx, &id, in_flight));
            match outcome {
                Ok(loaded) => this
                    .update(cx, |host, cx| {
                        host.complete_load(&id, generation, loaded, cx)
                    })
                    .unwrap_or_else(|_| Err(OpError::Failed(unloaded_driver))),
                Err(message) => Self::fail_open(&this, &id, generation, &message, cx),
            }
        })
        .detach();
        cx.spawn(async move |_, _| {
            receiver
                .recv()
                .await
                .unwrap_or_else(|_| Err(OpError::Failed(unloaded)))
        })
    }

    fn fail_open(
        this: &WeakEntity<Self>,
        id: &PluginId,
        generation: u64,
        error: &str,
        cx: &mut AsyncApp,
    ) -> Result<Rc<Jobs>> {
        let message = format!("plugin {id} failed to load: {error}");
        let current = this
            .update(cx, |host, _| {
                host.active
                    .get(id)
                    .and_then(|active| active.loading.as_ref())
                    .is_some_and(|loading| loading.generation == generation)
            })
            .unwrap_or(false);
        if !current {
            return Err(OpError::Failed(format!(
                "plugin {id} was unloaded while loading"
            )));
        }
        let waiters = this
            .update(cx, |host, cx| {
                let waiters = host
                    .active
                    .get_mut(id)
                    .and_then(|active| active.loading.take())
                    .map_or_else(Vec::new, |loading| loading.waiters);
                host.warnings.insert(id.clone(), message.clone());
                host.secrets.note_later(id, Level::Error, &message, cx);
                if let Some(strip) = crate::PluginStrip::global(cx) {
                    strip.update(cx, |strip, cx| strip.clear(id, cx));
                }
                waiters
            })
            .unwrap_or_default();
        for sender in waiters {
            let _ = sender.try_send(Err(OpError::Failed(message.clone())));
        }
        let _ = this.update(cx, |_, cx| cx.notify());
        Err(OpError::Failed(message))
    }

    fn complete_load(
        &mut self,
        id: &PluginId,
        generation: u64,
        loaded: ScriptLoaded,
        cx: &mut Context<Self>,
    ) -> Result<Rc<Jobs>> {
        let unloaded = || OpError::Failed(format!("plugin {id} was unloaded while loading"));
        #[cfg(unix)]
        let watcher = self.watcher.clone();
        let stale = self
            .active
            .get(id)
            .and_then(|active| active.loading.as_ref())
            .is_none_or(|loading| loading.generation != generation);
        if stale {
            #[cfg(unix)]
            loaded.watches.close(&watcher);
            let ScriptLoaded {
                processes,
                downloads,
                ..
            } = loaded;
            processes.update(cx, |processes, _| {
                processes.close();
            });
            downloads.close();
            return Err(unloaded());
        }
        let ScriptLoaded {
            script,
            bridge,
            wakeup,
            jobs,
            processes,
            downloads,
            sidecar,
            #[cfg(unix)]
            watches,
        } = loaded;
        let runtime = ScriptRuntime::start(cx, id.clone(), script, bridge, wakeup);
        let Some(active) = self.active.get_mut(id).filter(|active| {
            active
                .loading
                .as_ref()
                .is_some_and(|loading| loading.generation == generation)
        }) else {
            sidecar.close();
            processes.update(cx, |processes, _| {
                processes.close();
            });
            downloads.close();
            #[cfg(unix)]
            watches.close(&watcher);
            return Err(unloaded());
        };
        active.loaded = Some(Loaded {
            watchdog: watchdog::Watchdog::default(),
            _runtime: runtime,
            jobs: jobs.clone(),
            processes,
            downloads,
            sidecar,
            #[cfg(unix)]
            watches,
        });
        let waiters = active
            .loading
            .take()
            .map_or_else(Vec::new, |loading| loading.waiters);
        self.warnings.remove(id);
        for sender in &waiters {
            let _ = sender.try_send(Ok(jobs.clone()));
        }
        Ok(jobs)
    }
}
