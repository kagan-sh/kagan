use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{App, AppContext as _, AsyncApp, Context, Entity, Task, WeakEntity};
use kg_core::{CoreEvent, CoreEventItem, CoreEventSubscription};
use kg_domain::{Op, OpResult, PluginId, PreferenceOp, prefs};
use serde_json::Value;

use super::dispatch::dispatch;
use super::{PluginHost, PluginHostGlobal, SafeMode, activate, failed_earlier, load_status};
use crate::runtime::preview::Previews;
use crate::runtime::{PluginWorkspace, async_runtime};
use crate::source::clear_staging;
use crate::{HostUi, Result, index, manifest, secret, web_store};

/// Starts the plugin host without running installed plugins. Call after `Workspace::open`.
///
/// # Errors
/// When the workspace has not been initialized or plugin discovery fails.
pub fn init(cx: &mut App, workspace: kg_core::WorkspaceHandle) -> Task<Result<()>> {
    init_inner(cx, false, workspace)
}

/// Starts the plugin host with safe mode forced for this run.
///
/// # Errors
/// When the workspace has not been initialized or plugin discovery fails.
pub fn init_safe_mode(cx: &mut App, workspace: kg_core::WorkspaceHandle) -> Task<Result<()>> {
    init_inner(cx, true, workspace)
}

type PendingRequest = (
    kg_core::PluginRequest,
    tokio::sync::oneshot::Sender<Result<OpResult>>,
);

fn spawn_dispatch(cx: &mut App, incoming: async_channel::Receiver<PendingRequest>) {
    cx.spawn(async move |cx| {
        while let Ok((request, reply)) = incoming.recv().await {
            cx.update(|cx| {
                let task = dispatch(request, cx);
                cx.spawn(async move |_| {
                    let result = task.await;
                    let _ = reply.send(result);
                })
                .detach();
            });
        }
    })
    .detach();
}

fn init_inner(
    cx: &mut App,
    safe_mode: bool,
    workspace: kg_core::WorkspaceHandle,
) -> Task<Result<()>> {
    #[cfg(not(any(test, feature = "test")))]
    crate::runtime::keychain::use_keychain();
    HostUi::init(cx);
    crate::PluginStrip::init(cx);
    let (records, data_dir, events) = match workspace.read(|workspace, _| {
        (
            workspace.plugins(),
            workspace.data_dir().to_owned(),
            workspace.subscribe_events(),
        )
    }) {
        Ok(values) => values,
        Err(error) => return Task::ready(Err(error)),
    };
    let host_workspace = workspace.clone();
    let host_data = data_dir.clone();
    let host = cx.new(move |cx: &mut Context<PluginHost>| PluginHost {
        safe: SafeMode {
            flag: safe_mode,
            ..SafeMode::default()
        },
        workspace: host_workspace,
        secrets: secret::Store::new(keyring_core::get_default_store(), host_data.clone()),
        data_dir: host_data,
        installing: Rc::default(),
        indexes: Ok(Vec::new()),
        install_stop: Rc::default(),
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
        drop_pages: None,
        _events: cx.spawn(async move |host, cx| {
            listen(events, host, cx).await;
        }),
        _quit: cx.on_app_quit(|host, _| {
            host.previews.quit_all();
            host.stop_programs()
        }),
        #[cfg(test)]
        holds: BTreeMap::new(),
    });
    cx.set_global(PluginHostGlobal(host.clone()));
    let (requests, incoming) = async_channel::unbounded::<PendingRequest>();
    let plugin_dispatch: kg_core::PluginDispatch = std::sync::Arc::new(move |request| {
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
    });
    if let Err(error) = workspace.update(|workspace, _| {
        workspace.set_plugin_host(plugin_dispatch);
    }) {
        return Task::ready(Err(error));
    }
    cx.set_global(PluginWorkspace(workspace));
    spawn_dispatch(cx, incoming);
    let booted = host.clone();
    cx.spawn(async move |cx| {
        let result = boot(host, records, data_dir, cx).await;
        if result.is_err() {
            booted.update(cx, |host, cx| {
                if !host.started {
                    host.mark_started(cx);
                }
            });
        }
        result
    })
}

async fn boot(
    host: Entity<PluginHost>,
    records: impl std::future::Future<Output = Result<Vec<kg_domain::Plugin>>>,
    data_dir: PathBuf,
    cx: &mut AsyncApp,
) -> Result<()> {
    let dir = kg_core::plugins_dir(&data_dir);
    let data = data_dir.clone();
    let runtime = async_runtime(cx);
    let indexes = runtime.spawn_blocking(move || index::load(&data));
    runtime.spawn_blocking(move || clear_staging(&dir)).await;
    let indexes = indexes.await;
    host.update(cx, |host, cx| {
        host.indexes = indexes;
        cx.notify();
    });
    let workspace = host.read_with(cx, |host, _| host.workspace.clone());
    let saved = workspace
        .dispatch(Op::Preference(PreferenceOp::Get {
            key: prefs::PLUGIN_SAFE_MODE.into(),
        }))
        .await;
    let safe_mode = matches!(saved, Ok(OpResult::Setting(Value::Bool(true))));
    host.update(cx, |host, cx| {
        host.set_safe_mode_preference(safe_mode, cx);
    });
    let records = records.await?;
    let known: BTreeSet<_> = records.iter().map(|record| record.id.clone()).collect();
    if !host.read_with(cx, |host, _| host.safe_mode()) {
        web_store::retry_orphan_stores(&data_dir, &known, cx).await;
    }
    let reads = records.iter().map(|record| {
        let root = record.root.clone();
        let data = data_dir.clone();
        runtime.spawn_blocking(move || manifest::read(&root, &data))
    });
    let manifests = futures::future::join_all(reads).await;
    for (record, manifest) in records.into_iter().zip(manifests) {
        load_record(&host, record, manifest, &runtime, cx).await;
    }
    host.update(cx, PluginHost::mark_started);
    let with_status: Vec<PluginId> = host.read_with(cx, |host, _| {
        host.active
            .iter()
            .filter(|(_, active)| active.manifest.ui.status.is_some())
            .map(|(id, _)| id.clone())
            .collect()
    });
    for id in with_status {
        load_status(&host, &id, cx).await;
    }
    Ok(())
}

async fn load_record(
    host: &Entity<PluginHost>,
    mut record: kg_domain::Plugin,
    manifest: std::result::Result<manifest::Manifest, kg_domain::OpError>,
    runtime: &kg_core::Runtime,
    cx: &mut AsyncApp,
) {
    let mut outdated = false;
    if let Ok(manifest) = manifest {
        let reason = manifest.outdated();
        let skills = if reason.is_some() {
            Vec::new()
        } else {
            manifest.skills.clone()
        };
        if record.skills != skills && !host.read_with(cx, |host, _| host.safe_mode()) {
            let (id, skills) = (record.id.clone(), skills.clone());
            let workspace = host.read_with(cx, |host, _| host.workspace.clone());
            let saved = match workspace
                .read(|workspace, _| workspace.set_plugin_skills(id, skills.clone()))
            {
                Ok(task) => task.await,
                Err(error) => Err(error),
            };
            match saved {
                Ok(()) => record.skills = skills,
                Err(error) => host.update(cx, |host, _| {
                    host.warnings.insert(record.id.clone(), error.to_string());
                }),
            }
        }
        host.update(cx, |host, _| {
            host.identities
                .insert(manifest.id.clone(), (manifest.name, manifest.version));
        });
        if let Some(reason) = reason {
            let id = record.id.clone();
            let message = reason.clone();
            host.update(cx, |host, _| {
                host.outdated.insert(id.clone(), reason);
                host.secrets
                    .note_later(&id, crate::Level::Warn, &message, runtime);
            });
            outdated = true;
        }
    }
    host.update(cx, |host, _| {
        host.records.insert(record.id.clone(), record.clone());
    });
    if record.enabled && !outdated {
        start_record(host, &record, cx).await;
    }
}

async fn listen(
    mut events: CoreEventSubscription,
    host: WeakEntity<PluginHost>,
    cx: &mut AsyncApp,
) {
    loop {
        let event = match events.recv().await {
            CoreEventItem::Event(event) => event,
            CoreEventItem::Lagged(_) => {
                let runtime = async_runtime(cx);
                let reconciled = host.update(cx, |host, cx| {
                    let workspace = host.workspace.clone();
                    let exe = host.previews.exe.clone();
                    let ended = host.previews.take_where(|running| {
                        running.info.thread_id.as_ref().is_some_and(|thread| {
                            workspace
                                .read(|workspace, _| {
                                    workspace
                                        .thread(thread)
                                        .is_none_or(|thread| thread.record().archived_at.is_some())
                                })
                                .unwrap_or(true)
                        })
                    });
                    for running in ended {
                        drop(crate::runtime::preview::shut_down_later(
                            running, &exe, &runtime,
                        ));
                    }
                    cx.notify();
                });
                if reconciled.is_err() {
                    break;
                }
                continue;
            }
            CoreEventItem::Closed => break,
        };
        let CoreEvent::ThreadEvent { project_id, event } = event.as_ref() else {
            continue;
        };
        let delivered = host.update(cx, |host, cx| {
            let runtime = crate::runtime::app_runtime(cx);
            host.previews.end_on(event, &runtime);
            host.deliver_workspace_event(event, project_id, cx);
        });
        if delivered.is_err() {
            break;
        }
    }
}

async fn start_record(host: &Entity<PluginHost>, record: &kg_domain::Plugin, cx: &mut AsyncApp) {
    if let Err(error) = activate(host, record, None, cx).await {
        host.update(cx, |host, _| {
            host.warnings.insert(record.id.clone(), error.to_string());
        });
    }
    if let Some(reason) = host.read_with(cx, |host, _| host.runtime_failure(&record.id)) {
        let message = failed_earlier(&record.id, &reason);
        host.update(cx, |host, _| {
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

async fn resume_enabled(host: &Entity<PluginHost>, cx: &mut AsyncApp) {
    let records: Vec<kg_domain::Plugin> = host.read_with(cx, |host, _| {
        host.records
            .values()
            .filter(|record| record.enabled && !host.outdated.contains_key(&record.id))
            .cloned()
            .collect()
    });
    for record in records {
        if host.read_with(cx, |host, _| host.safe_mode()) {
            break;
        }
        start_record(host, &record, cx).await;
    }
    if !host.read_with(cx, |host, _| host.safe_mode()) {
        let with_status: Vec<PluginId> = host.read_with(cx, |host, _| {
            host.active
                .iter()
                .filter(|(_, active)| active.manifest.ui.status.is_some())
                .map(|(id, _)| id.clone())
                .collect()
        });
        for id in with_status {
            if host.read_with(cx, |host, _| host.safe_mode()) {
                break;
            }
            load_status(host, &id, cx).await;
        }
    }
    host.update(cx, |host, cx| {
        host.safe.restore = None;
        cx.notify();
    });
}

impl PluginHost {
    pub(crate) fn set_safe_mode_preference(&mut self, on: bool, cx: &mut Context<Self>) {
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
            self.safe.restore = Some(cx.spawn(async move |host, cx| {
                if let Some(host) = host.upgrade() {
                    resume_enabled(&host, cx).await;
                }
            }));
        }
        if now != was {
            cx.notify();
        }
    }
}
