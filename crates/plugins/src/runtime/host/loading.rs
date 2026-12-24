use std::path::Path;
use std::sync::Arc;

use kg_domain::{OpError, PluginId};
use serde_json::Value;

use super::engine::{Engine, LoadRequest, Started};
use super::{Active, HostCx, Loaded, Loading, PluginHost, PluginHostHandle, failed_earlier};
use crate::discover::Schema;
use crate::jobs::Jobs;
use crate::manifest::{self, Setting, Tool};

use crate::{Result, downloads, process, sidecar};

impl Active {
    pub(super) fn value(&self, key: &str) -> Option<Value> {
        match kg_process::lock(&self.agents).get(key) {
            Some(choice) => serde_json::to_value(choice).ok(),
            None => kg_process::lock(&self.settings).get(key).cloned(),
        }
    }

    pub(crate) fn set(&self, key: &str, setting: &Setting, value: Value) -> Result<()> {
        if let Setting::Provider { .. } = setting {
            let choice = serde_json::from_value(value)?;
            kg_process::lock(&self.agents).insert(key.to_owned(), Some(choice));
        } else {
            kg_process::lock(&self.settings).insert(key.to_owned(), value);
        }
        Ok(())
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

fn load_read_roots(
    data_dir: &Path,
    id: &PluginId,
    active: &Active,
    data: &Path,
) -> Result<Vec<std::path::PathBuf>> {
    let failed = |error: &dyn std::fmt::Display| {
        OpError::Failed(format!("plugin {id} failed to load: {error}"))
    };
    let mut read = vec![active.root.clone(), data.to_path_buf()];
    read.extend(
        active
            .grant
            .paths
            .iter()
            .filter(|(key, path)| setting_holds(kg_process::lock(&active.settings).get(*key), path))
            .map(|(_, path)| path.clone()),
    );
    for entry in &active.grant.powers.read {
        match manifest::read_root(entry, data_dir) {
            Ok(Some(folder)) => read.push(folder),
            Ok(None) => {}
            Err(error) => return Err(failed(&error)),
        }
    }
    for fetch in &active.grant.powers.fetch {
        fetch.kind().map_err(|error| failed(&error))?;
    }
    Ok(read)
}

impl PluginHost {
    fn load_blocker(&self, id: &PluginId) -> Option<OpError> {
        if self.quitting {
            return Some(OpError::Failed(format!(
                "plugin {id} cannot load because the plugin host is closing"
            )));
        }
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
        cx: &mut HostCx,
    ) -> Option<kg_core::RuntimeTask<Result<Arc<Jobs>>>> {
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
        Some(cx.handle().spawn(async move {
            receiver
                .recv()
                .await
                .unwrap_or_else(|_| Err(OpError::Failed(unloaded)))
        }))
    }

    fn load_folders(&self, id: &PluginId, data: &Path) -> Result<()> {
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
            data.to_path_buf(),
        ];
        if let Some(checkout) = checkout.filter(|path| path != data) {
            folders.push(checkout);
        }
        for folder in folders {
            kg_core::private_data_folder(&folder)
                .map_err(|error| OpError::Failed(format!("plugin {id} failed to load: {error}")))?;
        }
        Ok(())
    }

    pub(crate) fn load(
        &mut self,
        id: &PluginId,
        cx: &mut HostCx,
    ) -> kg_core::RuntimeTask<Result<Arc<Jobs>>> {
        if let Some(error) = self.load_blocker(id) {
            return kg_core::RuntimeTask::ready(Err(error));
        }
        if let Some(jobs) = self
            .active
            .get(id)
            .and_then(|active| active.loaded.as_ref())
            .map(|loaded| loaded.jobs.clone())
        {
            return kg_core::RuntimeTask::ready(Ok(jobs));
        }
        if let Some(waiting) = self.join_loading(id, cx) {
            return waiting;
        }
        self.start_load(id, cx)
    }

    fn start_load(
        &mut self,
        id: &PluginId,
        cx: &mut HostCx,
    ) -> kg_core::RuntimeTask<Result<Arc<Jobs>>> {
        let data = self.plugin_data(id);
        if let Err(error) = self.load_folders(id, &data) {
            return kg_core::RuntimeTask::ready(Err(error));
        }
        let fs_watcher = self.watcher.clone();
        let Some(active) = self.active.get_mut(id) else {
            return kg_core::RuntimeTask::ready(Err(OpError::NotFound(format!(
                "plugin {id} is not enabled"
            ))));
        };
        let read = match load_read_roots(&self.data_dir, id, active, &data) {
            Ok(read) => read,
            Err(error) => return kg_core::RuntimeTask::ready(Err(error)),
        };
        let jobs = Jobs::new();
        let processes = Arc::new(process::Processes::default());
        let downloads = downloads::Downloads::default();
        let watch_set = crate::runtime::watch::Watches::new();
        let sidecar = sidecar::Sidecar::new(
            id.clone(),
            data.clone(),
            &active.grant,
            self.secrets.clone(),
            processes.clone(),
            cx.runtime(),
        );
        self.next_generation += 1;
        let generation = self.next_generation;
        active.generation = generation;
        let (waiter, receiver) = async_channel::bounded(1);
        let cleanup_watcher = fs_watcher.clone();
        active.loading = Some(Loading {
            generation,
            waiters: vec![waiter],
            processes: processes.clone(),
            downloads: downloads.shared(),
            watches: watch_set.clone(),
            sidecar: sidecar.clone(),
        });
        let request = LoadRequest {
            host: cx.handle().weak(),
            id: id.clone(),
            root: active.root.clone(),
            entry: active.manifest.entry.clone(),
            grant: active.grant.clone(),
            read_roots: read,
            data,
            processes: processes.clone(),
            downloads,
            sidecar,
            watches: watch_set,
            watcher: fs_watcher,
            jobs: jobs.clone(),
            settings: active.settings.clone(),
            secrets: self.secrets.clone(),
            status: active.manifest.ui.status.clone(),
            generation,
        };
        let Some(reply) = cx
            .handle()
            .with_engine::<Engine, _>(|engine| engine.submit(request))
        else {
            if let Some(loading) = self
                .active
                .get_mut(id)
                .and_then(|active| active.loading.take())
            {
                loading.close(&cleanup_watcher);
            }
            return kg_core::RuntimeTask::ready(Err(OpError::Failed(
                "the plugin engine is unavailable".into(),
            )));
        };
        let handle = cx.handle().clone();
        let loading_id = id.clone();
        cx.handle()
            .spawn(async move {
                let outcome = reply.recv().await;
                match outcome {
                    Ok(Ok(ready)) => handle.update(&mut (), |host, cx| {
                        host.complete_load(&loading_id, generation, ready, cx)
                    }),
                    Ok(Err(message)) => fail_open(&handle, &loading_id, generation, &message),
                    Err(_) => fail_open(&handle, &loading_id, generation, "the engine stopped"),
                }
            })
            .detach();
        let unloaded = format!("plugin {id} was unloaded while loading");
        cx.handle().spawn(async move {
            receiver
                .recv()
                .await
                .unwrap_or_else(|_| Err(OpError::Failed(unloaded)))
        })
    }

    fn complete_load(
        &mut self,
        id: &PluginId,
        generation: u64,
        started: Started,
        _cx: &mut HostCx,
    ) -> Result<Arc<Jobs>> {
        let unloaded = || OpError::Failed(format!("plugin {id} was unloaded while loading"));
        let watcher = self.watcher.clone();
        let stale = self.quitting
            || self
                .active
                .get(id)
                .and_then(|active| active.loading.as_ref())
                .is_none_or(|loading| loading.generation != generation);
        if stale {
            started.sidecar.close();
            started.watches.close(&watcher);
            started.processes.close();
            started.downloads.close();
            return Err(unloaded());
        }
        let Started {
            jobs,
            processes,
            downloads,
            watches,
            sidecar,
            driver,
        } = started;
        let Some(active) = self.active.get_mut(id).filter(|active| {
            active
                .loading
                .as_ref()
                .is_some_and(|loading| loading.generation == generation)
        }) else {
            sidecar.close();
            processes.close();
            downloads.close();
            watches.close(&watcher);
            return Err(unloaded());
        };
        active.loaded = Some(Loaded {
            _driver: driver,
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

fn fail_open(
    host: &PluginHostHandle,
    id: &PluginId,
    generation: u64,
    error: &str,
) -> Result<Arc<Jobs>> {
    let message = format!("plugin {id} failed to load: {error}");
    let current = host.update(&mut (), |host, _| {
        host.active
            .get(id)
            .and_then(|active| active.loading.as_ref())
            .is_some_and(|loading| loading.generation == generation)
    });
    if !current {
        return Err(OpError::Failed(format!(
            "plugin {id} was unloaded while loading"
        )));
    }
    let runtime = host.runtime();
    let waiters = host.update(&mut (), |host, cx| {
        let watcher = host.watcher.clone();
        let waiters = host
            .active
            .get_mut(id)
            .and_then(|active| active.loading.take())
            .map_or_else(Vec::new, |loading| {
                loading.close(&watcher);
                loading.waiters
            });
        host.command_states.remove(id);
        host.warnings.insert(id.clone(), message.clone());
        host.secrets
            .note_later(id, crate::Level::Error, &message, &runtime);
        if let Some(strip) = crate::PluginStrip::global(&()) {
            strip.clear_id(id);
        }
        cx.notify();
        waiters
    });
    for sender in waiters {
        let _ = sender.try_send(Err(OpError::Failed(message.clone())));
    }
    Err(OpError::Failed(message))
}

#[cfg(test)]
#[path = "loading_test.rs"]
mod loading_test;
