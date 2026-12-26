use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use kg_core::{Runtime, RuntimeTask, WorkspaceEvent, WorkspaceHandle};
use kg_domain::{Event, Op, OpResult, PluginId, PreferenceOp, ProjectId, prefs};
use serde_json::Value;

use super::engine::Engine;
use super::handle::{PluginHostHandle, Shared, WeakHost};
use super::{PluginHost, SafeMode, activate, dispatch::dispatch, failed_earlier};
use crate::PluginStrip;
use crate::runtime::preview::Previews;
use crate::runtime::ui_host::HostUi;
use crate::source::clear_staging;
use crate::{Result, index, manifest, secret, web_store};

/// Starts the plugin host without running installed plugins. Call after `Workspace::open`.
///
/// # Errors
/// When the workspace has not been initialized or plugin discovery fails.
pub fn init(workspace: WorkspaceHandle, runtime: Runtime) -> RuntimeTask<Result<()>> {
    init_inner(workspace, runtime, false)
}

/// Starts the plugin host with safe mode forced for this run.
///
/// # Errors
/// When the workspace has not been initialized or plugin discovery fails.
pub fn init_safe_mode(workspace: WorkspaceHandle, runtime: Runtime) -> RuntimeTask<Result<()>> {
    init_inner(workspace, runtime, true)
}

type PendingRequest = (
    kg_core::PluginRequest,
    tokio::sync::oneshot::Sender<Result<OpResult>>,
);

fn spawn_dispatch(host: &PluginHostHandle, incoming: async_channel::Receiver<PendingRequest>) {
    let host = host.clone();
    host.clone()
        .spawn(async move {
            while let Ok((request, reply)) = incoming.recv().await {
                let task_host = host.clone();
                task_host
                    .clone()
                    .spawn(async move {
                        let result = dispatch(&task_host, request).await;
                        let _ = reply.send(result);
                    })
                    .detach();
            }
        })
        .detach();
}

fn new_host(
    workspace: WorkspaceHandle,
    data_dir: &std::path::Path,
    runtime: Runtime,
    safe_mode: bool,
    subscription: kg_core::EventSubscription,
) -> Result<PluginHostHandle> {
    let ordered = kg_core::OrderedRuntime::new(&runtime).map_err(|error| {
        kg_domain::OpError::Failed(format!("the plugin host cannot start: {error}"))
    })?;
    let data_dir = data_dir.to_path_buf();
    let engine = Engine::new(&runtime);
    let state = PluginHost {
        safe: SafeMode {
            flag: safe_mode,
            ..SafeMode::default()
        },
        workspace,
        secrets: secret::Store::new(keyring_core::get_default_store(), data_dir.clone()),
        data_dir,
        installing: Arc::new(Mutex::new(None)),
        indexes: Ok(Vec::new()),
        install_stop: Arc::new(Mutex::new(None)),
        identities: BTreeMap::new(),
        warnings: BTreeMap::new(),
        outdated: BTreeMap::new(),
        records: BTreeMap::new(),
        running_commands: BTreeMap::new(),
        command_states: BTreeMap::new(),
        started: false,
        started_waiters: Vec::new(),
        watcher: kg_watch::Watcher::default(),
        active: BTreeMap::new(),
        previews: Previews::new(),
        next_activation: 0,
        next_generation: 0,
        permits: BTreeMap::new(),
        quitting: false,
        drop_pages: None,
        window_keys: Vec::new(),
        _events: subscription,
        #[cfg(test)]
        holds: BTreeMap::new(),
    };
    let host = PluginHostHandle::new(Shared {
        state: super::handle::HostState::new(state),
        runtime,
        ordered,
        engine: Mutex::new(None),
        clipboard_png: Mutex::new(None),
        open_url: Mutex::new(None),
        refresh: Mutex::new(None),
        changed: Mutex::new(None),
        setting_writer: tokio::sync::Mutex::new(()),
    });
    host.set_engine(engine);
    Ok(host)
}

fn init_inner(
    workspace: WorkspaceHandle,
    runtime: Runtime,
    safe_mode: bool,
) -> RuntimeTask<Result<()>> {
    #[cfg(not(any(test, feature = "test")))]
    crate::runtime::keychain::use_keychain();
    HostUi::init();
    PluginStrip::init();
    let (records, data_dir) = match workspace
        .read(|workspace, _| (workspace.plugins(), workspace.data_dir().to_owned()))
    {
        Ok(values) => values,
        Err(error) => return RuntimeTask::ready(Err(error)),
    };
    let (sent, events) = async_channel::unbounded();
    let subscription = workspace.subscribe(move |event| {
        if let WorkspaceEvent::Event { event, project_id } = event {
            let _ = sent.try_send((event.clone(), project_id.clone()));
        }
    });
    let host = match new_host(workspace, &data_dir, runtime, safe_mode, subscription) {
        Ok(host) => host,
        Err(error) => return RuntimeTask::ready(Err(error)),
    };
    host.set_current();
    let (requests, incoming) = async_channel::unbounded::<PendingRequest>();
    let plugin_dispatch: kg_core::PluginDispatch = {
        let requests = requests.clone();
        Arc::new(move |request| {
            let requests = requests.clone();
            Box::pin(async move {
                let (reply, receive) = tokio::sync::oneshot::channel();
                requests
                    .send((request, reply))
                    .await
                    .map_err(|_| kg_domain::OpError::Failed("plugin host is unavailable".into()))?;
                receive
                    .await
                    .map_err(|_| kg_domain::OpError::Failed("plugin host is unavailable".into()))?
            })
        })
    };
    if let Err(error) = host
        .workspace()
        .update(|workspace, _| workspace.set_plugin_host(plugin_dispatch))
    {
        return RuntimeTask::ready(Err(error));
    }
    spawn_dispatch(&host, incoming);
    let listen_host = host.clone();
    let listen_weak = host.weak();
    host.spawn(async move {
        let _host = listen_host;
        listen(events, listen_weak).await;
    })
    .detach();
    let booted = host.clone();
    host.spawn(async move {
        let result = boot(&booted, records, data_dir).await;
        if result.is_err() {
            booted.update(&mut (), |host, cx| {
                if !host.started {
                    host.mark_started(cx);
                }
            });
        }
        result
    })
}

async fn boot(
    host: &PluginHostHandle,
    records: impl std::future::Future<Output = Result<Vec<kg_domain::Plugin>>>,
    data_dir: PathBuf,
) -> Result<()> {
    let dir = kg_core::plugins_dir(&data_dir);
    let data = data_dir.clone();
    let runtime = host.runtime();
    let indexes = runtime.spawn_blocking(move || index::load(&data));
    runtime.spawn_blocking(move || clear_staging(&dir)).await;
    let indexes = indexes.await;
    host.update(&mut (), |host, cx| {
        host.indexes = indexes;
        cx.notify();
    });
    let workspace = host.read(&()).workspace.clone();
    let saved = workspace
        .dispatch(Op::Preference(PreferenceOp::Get {
            key: prefs::PLUGIN_SAFE_MODE.into(),
        }))
        .await;
    let safe_mode = matches!(saved, Ok(OpResult::Setting(Value::Bool(true))));
    host.update(&mut (), |host, cx| {
        host.set_safe_mode_preference(safe_mode, cx);
    });
    let records = records.await?;
    let known: BTreeSet<_> = records.iter().map(|record| record.id.clone()).collect();
    let safe_mode = host.read(&()).safe_mode();
    if !safe_mode {
        web_store::retry_orphan_stores(&data_dir, &known).await;
    }
    let reads = records.iter().map(|record| {
        let root = record.root.clone();
        let data = data_dir.clone();
        runtime.spawn_blocking(move || manifest::read(&root, &data))
    });
    let manifests = futures::future::join_all(reads).await;
    for (record, manifest) in records.into_iter().zip(manifests) {
        load_record(host, record, manifest, &runtime).await;
    }
    host.update(&mut (), PluginHost::mark_started);
    let with_status: Vec<PluginId> = host
        .read(&())
        .active
        .iter()
        .filter(|(_, active)| active.manifest.ui.status.is_some())
        .map(|(id, _)| id.clone())
        .collect();
    for id in with_status {
        super::status::load_status(host, &id, host).await;
    }
    Ok(())
}

async fn load_record(
    host: &PluginHostHandle,
    mut record: kg_domain::Plugin,
    manifest: std::result::Result<manifest::Manifest, kg_domain::OpError>,
    runtime: &Runtime,
) {
    let mut outdated = false;
    if let Ok(manifest) = manifest {
        let reason = manifest.outdated();
        let skills = if reason.is_some() {
            Vec::new()
        } else {
            manifest.skills.clone()
        };
        let safe_mode = host.read(&()).safe_mode();
        if record.skills != skills && !safe_mode {
            let (id, skills) = (record.id.clone(), skills.clone());
            let workspace = host.read(&()).workspace.clone();
            let saved = match workspace
                .read(|workspace, _| workspace.set_plugin_skills(id, skills.clone()))
            {
                Ok(task) => task.await,
                Err(error) => Err(error),
            };
            match saved {
                Ok(()) => record.skills = skills,
                Err(error) => host.update(&mut (), |host, _| {
                    host.warnings.insert(record.id.clone(), error.to_string());
                }),
            }
        }
        let (manifest_id, manifest_name, manifest_version) = (
            manifest.id.clone(),
            manifest.name.clone(),
            manifest.version.clone(),
        );
        host.update(&mut (), |host, _| {
            host.identities
                .insert(manifest_id, (manifest_name, manifest_version));
        });
        if let Some(reason) = manifest.outdated() {
            let id = record.id.clone();
            let message = reason.clone();
            host.update(&mut (), |host, _| {
                host.outdated.insert(id.clone(), reason);
                host.secrets
                    .note_later(&id, crate::Level::Warn, &message, runtime);
            });
            outdated = true;
        }
    }
    host.update(&mut (), |host, _| {
        host.records.insert(record.id.clone(), record.clone());
    });
    if record.enabled && !outdated {
        start_record(host, &record).await;
    }
}

async fn listen(events: async_channel::Receiver<(Box<Event>, ProjectId)>, host: WeakHost) {
    while let Ok((event, project_id)) = events.recv().await {
        let Some(host) = host.upgrade() else {
            break;
        };
        let runtime = host.runtime();
        host.update(&mut (), |host, cx| {
            host.previews.end_on(&event, &runtime);
            host.deliver_workspace_event(&event, &project_id, cx);
        });
    }
}

async fn start_record(host: &PluginHostHandle, record: &kg_domain::Plugin) {
    if let Err(error) = activate(host, record, None, host).await {
        host.update(&mut (), |host, _| {
            host.warnings.insert(record.id.clone(), error.to_string());
        });
    }
    let failed = host.read(&()).runtime_failure(&record.id);
    if let Some(reason) = failed {
        let message = failed_earlier(&record.id, &reason);
        host.update(&mut (), |host, _| {
            host.warnings
                .entry(record.id.clone())
                .and_modify(|warning| {
                    warning.push_str("; ");
                    warning.push_str(&message);
                })
                .or_insert(message);
        });
    }
}

async fn resume_enabled(host: &PluginHostHandle) {
    let records: Vec<kg_domain::Plugin> = {
        let state = host.read(&());
        state
            .records
            .values()
            .filter(|record| record.enabled && !state.outdated.contains_key(&record.id))
            .cloned()
            .collect()
    };
    for record in records {
        let safe_mode = host.read(&()).safe_mode();
        if safe_mode {
            break;
        }
        start_record(host, &record).await;
    }
    let safe_mode = host.read(&()).safe_mode();
    if !safe_mode {
        let with_status: Vec<PluginId> = host
            .read(&())
            .active
            .iter()
            .filter(|(_, active)| active.manifest.ui.status.is_some())
            .map(|(id, _)| id.clone())
            .collect();
        for id in with_status {
            let safe_mode = host.read(&()).safe_mode();
            if safe_mode {
                break;
            }
            super::status::load_status(host, &id, host).await;
        }
    }
    host.update(&mut (), |host, cx| {
        host.safe.restore = None;
        cx.notify();
    });
}

impl PluginHost {
    pub(crate) fn set_safe_mode_preference(&mut self, on: bool, cx: &mut super::HostCx) {
        let was = self.safe_mode();
        self.safe.preference = on;
        let now = self.safe_mode();
        if now && !was {
            self.safe.restore = None;
            let ids: Vec<PluginId> = self.active.keys().cloned().collect();
            for id in ids {
                self.disable_loaded(&id, cx);
            }
        } else if was && !now {
            let weak = cx.handle().weak();
            self.safe.restore = Some(cx.handle().spawn(async move {
                if let Some(host) = weak.upgrade() {
                    resume_enabled(&host).await;
                }
            }));
        }
        if now != was {
            cx.notify();
        }
    }
}
