use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{App, AppContext as _, AsyncApp, Context, Entity, Task, WeakEntity};
use kg_domain::{OpError, PluginId};
use serde_json::Value;

use super::{Active, Bridge, Loaded, Loading, PluginHost, ScriptRuntime, failed_earlier};
use crate::discover::Schema;
use crate::jobs::Jobs;
use crate::manifest::{self, Setting, Tool};
use crate::module::HostModule;
use crate::runtime::modules;
use crate::{Level, Result, area, downloads, process, secret, sidecar};

struct Prepared {
    modules: Vec<HostModule>,
    fetch: Vec<manifest::Fetch>,
    processes: Entity<process::Processes>,
    downloads: downloads::Downloads,
    sidecar: sidecar::Sidecar,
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
        watcher: &kg_watch::Watcher,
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
                .filter(|(key, path)| setting_holds(self.settings.borrow().get(*key), path))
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
        let registry = crate::runtime::watch::Watches::new();
        let sidecar = sidecar::Sidecar::new(
            id.clone(),
            data.to_owned(),
            &self.grant,
            secrets.clone(),
            processes.clone(),
        );
        let bound = modules::Bound {
            grant: &self.grant,
            root: &self.root,
            read_roots: &read,
            processes: &processes,
            downloads: downloads.shared(),
            watcher,
            watches: &registry,
            sidecar: &sidecar,
        };
        let modules = modules::modules(
            id,
            modules::Values {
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
            modules::Gate::Always => true,
            modules::Gate::Area(area) => powers.areas.contains(area),
            modules::Gate::Downloads => !powers.downloads.is_empty(),
            modules::Gate::Sidecar => !powers.sidecar.is_empty(),
        })
        .map(|(_, module)| module)
        .collect();
        Ok(Prepared {
            modules,
            fetch: powers.fetch.clone(),
            processes,
            downloads,
            sidecar,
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

fn setting_holds(setting: Option<&Value>, path: &Path) -> bool {
    setting
        .and_then(Value::as_str)
        .is_some_and(|held| path.to_str() == Some(held))
}

struct Prepare<'a>(&'a PluginId, &'a Path, &'a Path);

struct InFlight {
    modules: Vec<HostModule>,
    fetch: Vec<manifest::Fetch>,
    processes: Entity<process::Processes>,
    downloads: downloads::Downloads,
    sidecar: sidecar::Sidecar,
    watches: crate::runtime::watch::Watches,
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
        watches,
        watcher,
        jobs,
        root,
        entry,
        data,
        secrets,
    } = in_flight;
    let (bridge, wakeup) = Bridge::new();
    let log = secret::sink(cx, id.clone(), secrets.clone());
    let mut script_modules = kg_script::HostModules::new().data_dir(&data).log(log);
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
            watches,
        }),
        Err(error) => {
            processes.update(cx, |processes, _| {
                processes.close();
            });
            downloads.close();
            watches.close(&watcher);
            Err(error.to_string())
        }
    }
}

impl PluginHost {
    fn load_blocker(&self, id: &PluginId) -> Option<OpError> {
        if self.safe_mode() {
            return Some(OpError::Failed(format!(
                "plugin {id} is paused because safe mode is on"
            )));
        }
        self.runtime_failure(id)
            .map(|reason| OpError::Failed(failed_earlier(id, &reason)))
    }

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
        if let Some(error) = self.load_blocker(id) {
            return Task::ready(Err(error));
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
        let plugin_dir = kg_core::plugin_dir(&self.data_dir, id);
        let checkout = self
            .active
            .get(id)
            .and_then(|active| active.root.strip_prefix(&plugin_dir).ok())
            .and_then(|relative| relative.components().next())
            .map(|component| plugin_dir.join(component));
        let mut folders = vec![
            kg_core::plugins_dir(&self.data_dir),
            plugin_dir,
            data.clone(),
        ];
        if let Some(checkout) = checkout.filter(|path| *path != data) {
            folders.push(checkout);
        }
        for folder in folders {
            if let Err(error) = kg_core::private_data_folder(&folder)
                .map_err(|error| OpError::Failed(format!("plugin {id} failed to load: {error}")))
            {
                return Task::ready(Err(error));
            }
        }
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
            watches,
        } = match active.prepare(&load, &jobs, &self.secrets, &watcher, cx) {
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
            watches,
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
                host.command_states.remove(id);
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
        let watcher = self.watcher.clone();
        let stale = self
            .active
            .get(id)
            .and_then(|active| active.loading.as_ref())
            .is_none_or(|loading| loading.generation != generation);
        if stale {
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
            watches.close(&watcher);
            return Err(unloaded());
        };
        active.loaded = Some(Loaded {
            _runtime: runtime,
            jobs: jobs.clone(),
            processes,
            downloads,
            sidecar,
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

#[cfg(test)]
#[path = "loading_test.rs"]
mod loading_test;
