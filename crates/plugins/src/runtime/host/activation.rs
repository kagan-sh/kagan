use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::{
    App, AppContext as _, AsyncApp, Context, EmptyView, Entity, Task, WeakEntity, WindowOptions,
};
use gpui_shell::policy::{self, Policy};
use gpui_shell::{Capabilities, FrozenComponentRegistry, ShellRuntime};
use kg_core::Workspace;
use kg_domain::{OpError, PluginId};
use serde_json::{Map, Value};

use crate::jobs::Jobs;
use crate::manifest::{self, AgentChoice, Grant, Setting, Tool};
use crate::{
    Level, Result, area, commands, downloads, http_grants, process, schedule, secret, watchdog,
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
type Prepared = (Policy, Entity<process::Processes>, downloads::Downloads);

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

    fn policy(
        &self,
        id: &PluginId,
        data: &Path,
        workspace_dir: &Path,
        jobs: &Rc<Jobs>,
        secrets: &secret::Store,
        cx: &mut App,
    ) -> Result<Prepared> {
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
        let read_roots = read.clone();
        let powers = &self.grant.powers;
        let write = vec![data.to_owned()];
        // A plugin sees no environment variable it was not granted: the shell's defaults include
        // proxy URLs, which often carry a password.
        let capabilities = Capabilities::new()
            .default_env_variables([])
            .read_roots(read)
            .write_roots(write)
            .storage(true)
            .clipboard_read(powers.clipboard.read)
            .clipboard_write(powers.clipboard.write)
            .http_requests(http_grants(&powers.fetch).map_err(|error| failed(&error))?);

        let processes = cx.new(|_| process::Processes::default());
        let downloads = downloads::Downloads::default();
        let policy = Policy::new()
            .with_application(&id.0)
            .with_data_dir(data)
            .with_capabilities(capabilities)
            .with_storage_path(data.join("store.json"));
        let bound = area::Bound {
            grant: &self.grant,
            root: &self.root,
            read_roots: &read_roots,
            processes: &processes,
            downloads: downloads.shared(),
        };
        let policy = area::modules(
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
            area::Gate::Read => !powers.read.is_empty(),
        })
        .map(|(_, module)| module)
        .try_fold(policy, Policy::with_host_module)
        .map_err(|e| failed(&e))?;
        Ok((policy, processes, downloads))
    }

    pub(super) fn tool(&self, name: &str) -> Option<(&Tool, &Schema)> {
        self.manifest
            .tools
            .iter()
            .zip(&self.schemas)
            .find(|(tool, _)| tool.name == name)
    }
}
struct InFlight {
    generation: u64,
    runtime: Rc<ShellRuntime>,
    policy: Policy,
    processes: Entity<process::Processes>,
    downloads: downloads::Downloads,
    jobs: Rc<Jobs>,
    root: PathBuf,
    entry: String,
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

    #[expect(
        clippy::too_many_lines,
        reason = "the single-flight open with its driver, waiter broadcast and teardown"
    )]
    pub(crate) fn load(&mut self, id: &PluginId, cx: &mut Context<Self>) -> Task<Result<Rc<Jobs>>> {
        // A load whose view crashed is dead: retire it before handing out its queue again.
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
        let failed = |error: &dyn std::fmt::Display| {
            OpError::Failed(format!("plugin {id} failed to load: {error}"))
        };
        let runtime =
            match ShellRuntime::new_isolated_with_components(FrozenComponentRegistry::default())
                .map_err(|e| failed(&e))
            {
                Ok(runtime) => runtime,
                Err(error) => return Task::ready(Err(error)),
            };
        let data = self.plugin_data(id);
        if let Err(error) = std::fs::create_dir_all(&data).map_err(|e| failed(&e)) {
            return Task::ready(Err(error));
        }
        let Some(active) = self.active.get_mut(id) else {
            return Task::ready(Err(OpError::NotFound(format!(
                "plugin {id} is not enabled"
            ))));
        };
        let jobs = Jobs::new();
        let (policy, processes, downloads) =
            match active.policy(id, &data, &self.data_dir, &jobs, &self.secrets, cx) {
                Ok(prepared) => prepared,
                Err(error) => return Task::ready(Err(error)),
            };
        active.generation += 1;
        let generation = active.generation;
        // The starter waits like everyone else, so dropping its task never strands the load: the
        // work below always runs to completion, clears `loading`, and notifies the waiters.
        let (starter, receiver) = async_channel::bounded(1);
        active.loading = Some(Loading {
            generation,
            waiters: vec![starter],
        });
        let in_flight = InFlight {
            generation,
            runtime,
            policy,
            processes,
            downloads,
            jobs,
            root: active.root.clone(),
            entry: active.manifest.entry.clone(),
        };
        let id = id.clone();
        let unloaded = format!("plugin {id} was unloaded while loading");
        let unloaded_driver = unloaded.clone();
        let opening = cx.open_window(
            WindowOptions {
                show: false,
                focus: false,
                ..WindowOptions::default()
            },
            |_, cx| cx.new(|_| EmptyView),
        );
        cx.spawn(async move |this, cx| {
            let window = match opening.await {
                Ok(window) => window,
                Err(error) => {
                    return Self::fail_open(&this, &id, generation, &format!("{error:#}"), cx);
                }
            };
            // The host going away drops this update, so keep the pieces back to close.
            let mut window = Some(window);
            let mut in_flight = Some(in_flight);
            this.update(cx, |host, cx| match (window.take(), in_flight.take()) {
                (Some(window), Some(in_flight)) => host.complete_load(&id, window, in_flight, cx),
                _ => Err(OpError::Failed(format!(
                    "plugin {id} was unloaded while loading"
                ))),
            })
            .unwrap_or_else(|_| {
                if let Some(window) = window {
                    cx.update(|cx| {
                        let _ = window.update(cx, |_, window, _| window.remove_window());
                    });
                }
                if let Some(in_flight) = in_flight {
                    cx.update(|cx| {
                        in_flight
                            .processes
                            .update(cx, |processes, _| processes.close());
                    });
                }
                Err(OpError::Failed(unloaded_driver))
            })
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
        window: gpui_kit::WindowHandle<EmptyView>,
        in_flight: InFlight,
        cx: &mut Context<Self>,
    ) -> Result<Rc<Jobs>> {
        let InFlight {
            generation,
            runtime,
            policy,
            processes,
            downloads,
            jobs,
            root,
            entry,
        } = in_flight;
        let unloaded = || OpError::Failed(format!("plugin {id} was unloaded while loading"));
        let stale = self
            .active
            .get(id)
            .and_then(|active| active.loading.as_ref())
            .is_none_or(|loading| loading.generation != generation);
        if stale {
            let _ = window.update(cx, |_, window, _| window.remove_window());
            processes.update(cx, |processes, _| processes.close());
            downloads.close();
            return Err(unloaded());
        }
        let mounted = window
            .update(cx, |_, window, cx| {
                policy::set_default(policy);
                let mounted = runtime
                    .load_application(&root, &entry)
                    .and_then(|application| {
                        runtime
                            .mount_application(&application, window, cx)
                            .map(|view| (application, view))
                    });
                policy::set_default(Policy::new());
                mounted
            })
            .map_err(|error| format!("{error:#}"))
            .and_then(|mounted| mounted.map_err(|error| format!("{error:#}")));
        let (application, view) = match mounted {
            Ok(mounted) => mounted,
            Err(message) => {
                let message = format!("plugin {id} failed to load: {message}");
                processes.update(cx, |processes, _| processes.close());
                downloads.close();
                let _ = window.update(cx, |_, window, _| window.remove_window());
                let waiters = self
                    .active
                    .get_mut(id)
                    .and_then(|active| active.loading.take())
                    .map_or_else(Vec::new, |loading| loading.waiters);
                self.secrets.note_later(id, Level::Error, &message, cx);
                if let Some(strip) = crate::PluginStrip::global(cx) {
                    strip.update(cx, |strip, cx| strip.clear(id, cx));
                }
                self.warnings.insert(id.clone(), message.clone());
                for sender in waiters {
                    let _ = sender.try_send(Err(OpError::Failed(message.clone())));
                }
                cx.notify();
                return Err(OpError::Failed(message));
            }
        };
        let Some(active) = self.active.get_mut(id).filter(|active| {
            active
                .loading
                .as_ref()
                .is_some_and(|loading| loading.generation == generation)
        }) else {
            let _ = window.update(cx, |_, window, _| window.remove_window());
            processes.update(cx, |processes, _| processes.close());
            downloads.close();
            return Err(unloaded());
        };
        active.loaded = Some(Loaded {
            watchdog: watchdog::Watchdog::default(),
            runtime,
            window: window.into(),
            view,
            _application: application,
            jobs: jobs.clone(),
            processes,
            downloads,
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
