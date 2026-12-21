use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui::{App, AppContext as _, AsyncApp, Context, Entity, Global, Subscription, Task};
use kg_core::{PluginRequest, Workspace};
use kg_domain::{
    Event, Op, OpError, OpResult, PluginId, PluginLog, PreferenceOp, ThemeFile, prefs,
};
use serde_json::{Map, Value};

use crate::ask::{Job, post};
use crate::jobs::Jobs;
use crate::manifest::{self, AgentChoice, Grant, Manifest};
use crate::runtime::{async_runtime, blocking};
use crate::secret;
use crate::source::clear_staging;
use crate::{
    DropPages, HostUi, Result, commands, downloads, event_data, index, ops, process, web_store,
};

mod activation;
pub(crate) mod engine;
mod loading;
mod plugin_commands;
mod status;
mod tools;
mod views;

pub(crate) use engine::{Bridge, Runtime as ScriptRuntime};

pub(crate) use activation::{activate, discover};
pub(crate) use status::load_status;
pub(crate) use tools::instruct;

use tools::{call_tool, tools};

pub(crate) struct PluginHostGlobal(pub(crate) Entity<PluginHost>);
impl Global for PluginHostGlobal {}

/// Starts the plugin host without running installed plugins. Call after `Workspace::open`.
///
/// # Errors
/// When the installed plugin records cannot be read.
pub fn init(cx: &mut App) -> Task<Result<()>> {
    init_inner(cx, false)
}

/// Starts the plugin host with safe mode forced for this run.
///
/// # Errors
/// When the installed plugin records cannot be read.
pub fn init_safe_mode(cx: &mut App) -> Task<Result<()>> {
    init_inner(cx, true)
}

fn init_inner(cx: &mut App, safe_mode: bool) -> Task<Result<()>> {
    // Tests keep secrets in files, so they never touch the person's keychain.
    #[cfg(not(any(test, feature = "test")))]
    crate::runtime::keychain::use_keychain();
    HostUi::init(cx);
    crate::PluginStrip::init(cx);
    let workspace = Workspace::global(cx);
    let records = workspace.read(cx).plugins();
    let data_dir = workspace.read(cx).data_dir().to_owned();
    let host = cx.new(|cx: &mut Context<PluginHost>| PluginHost {
        safe: SafeMode {
            flag: safe_mode,
            ..SafeMode::default()
        },
        secrets: secret::Store::new(keyring_core::get_default_store(), data_dir.clone()),
        data_dir: data_dir.clone(),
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
        previews: crate::runtime::preview::Previews::new(&workspace, cx),
        next_activation: 0,
        next_generation: 0,
        permits: BTreeMap::new(),
        drop_pages: None,
        _events: cx.subscribe(&workspace, |host, _, event, cx| {
            host.deliver_workspace_event(event, cx);
        }),
        _quit: cx.on_app_quit(PluginHost::stop_programs),
        #[cfg(test)]
        holds: BTreeMap::new(),
    });
    cx.set_global(PluginHostGlobal(host.clone()));
    workspace.update(cx, |workspace, _| {
        workspace.set_plugin_host(Rc::new(dispatch));
    });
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
    let saved = cx
        .update(|cx| {
            Workspace::dispatch(
                Op::Preference(PreferenceOp::Get {
                    key: prefs::PLUGIN_SAFE_MODE.into(),
                }),
                cx,
            )
        })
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
    for (mut record, manifest) in records.into_iter().zip(manifests) {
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
                let workspace = cx.update(|cx| Workspace::global(cx));
                match workspace
                    .read_with(cx, |workspace, _| {
                        workspace.set_plugin_skills(id, skills.clone())
                    })
                    .await
                {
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
                host.update(cx, |host, cx| {
                    host.outdated.insert(id.clone(), reason);
                    host.secrets
                        .note_later(&id, crate::Level::Warn, &message, cx);
                });
                outdated = true;
            }
        }
        host.update(cx, |host, _| {
            host.records.insert(record.id.clone(), record.clone());
        });
        if record.enabled && !outdated {
            start_record(&host, &record, cx).await;
        }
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

#[derive(Default)]
struct SafeMode {
    flag: bool,
    preference: bool,
    restore: Option<Task<()>>,
}

impl std::fmt::Debug for PluginHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost")
            .field("data_dir", &self.data_dir)
            .finish_non_exhaustive()
    }
}

pub struct PluginHost {
    safe: SafeMode,
    pub(crate) data_dir: PathBuf,
    pub(crate) secrets: secret::Store,
    /// The source of the install that runs now, if one does. One install runs at a time.
    pub(crate) installing: Rc<RefCell<Option<String>>>,
    /// Index locations, searched in this order, or why the saved list cannot be read.
    pub(crate) indexes: std::result::Result<Vec<String>, index::Error>,
    /// Dropping this sender stops the install that runs now.
    pub(crate) install_stop: Rc<RefCell<Option<async_channel::Sender<()>>>>,
    /// Each installed plugin's name and version from its manifest, kept whether or not it runs.
    pub(crate) identities: BTreeMap<PluginId, (String, String)>,
    pub(crate) warnings: BTreeMap<PluginId, String>,
    /// Plugins whose manifests are made for kagan's old native plugin UI.
    pub(crate) outdated: BTreeMap<PluginId, String>,
    pub(crate) records: BTreeMap<PluginId, kg_domain::Plugin>,
    pub(crate) running_commands: BTreeMap<PluginId, BTreeMap<String, RunningCommand>>,
    pub(crate) command_states: BTreeMap<PluginId, BTreeMap<String, commands::CommandState>>,
    pub(crate) started: bool,
    started_waiters: Vec<futures::channel::oneshot::Sender<()>>,
    pub(crate) watcher: kg_watch::Watcher,
    pub(crate) active: BTreeMap<PluginId, Active>,
    pub(crate) previews: crate::runtime::preview::Previews,
    pub(crate) next_activation: u64,
    pub(crate) next_generation: u64,
    pub(crate) permits: BTreeMap<PluginId, Arc<Mutex<Option<u64>>>>,
    pub(crate) drop_pages: Option<DropPages>,
    pub(crate) _events: Subscription,
    pub(crate) _quit: Subscription,
    #[cfg(test)]
    pub(crate) holds: BTreeMap<Hold, async_channel::Receiver<()>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Hold {
    Keep,
    Commit,
    Write,
    Activation,
    Lifecycle,
    PreviewStart,
}

#[cfg(test)]
pub(crate) async fn hold(host: &Entity<PluginHost>, which: Hold, cx: &mut AsyncApp) -> bool {
    let Some(hold) = host.update(cx, |host, _| host.holds.remove(&which)) else {
        return false;
    };
    let _ = hold.recv().await;
    true
}

#[cfg(not(test))]
pub(crate) async fn hold(_host: &Entity<PluginHost>, _which: Hold, _cx: &mut AsyncApp) -> bool {
    false
}

pub(crate) struct RunningCommand {
    pub(crate) activation: Option<u64>,
    pub(crate) count: usize,
}

pub(crate) struct Active {
    pub(crate) root: PathBuf,
    pub(crate) manifest: Manifest,
    pub(crate) icon: Vec<u8>,
    pub(crate) icons: BTreeMap<String, Vec<u8>>,
    pub(crate) themes: Vec<(String, ThemeFile)>,
    pub(crate) grant: Grant,
    pub(crate) schemas: Vec<Schema>,
    pub(crate) settings: Rc<RefCell<Map<String, Value>>>,
    pub(crate) agents: Agents,
    pub(crate) bindings: BTreeMap<String, Option<String>>,
    pub(crate) fault: Option<String>,
    pub(crate) fault_kind: Option<kg_script::ScriptErrorKind>,
    pub(crate) loaded: Option<Loaded>,
    pub(crate) loading: Option<Loading>,
    /// Counts each load of this plugin, so a view from an older load can be told apart.
    pub(crate) generation: u64,
    /// Dropping these stops the plugin's schedules.
    pub(crate) _schedules: Vec<Task<()>>,
}

impl Active {
    fn subscribes(&self, kind: &str) -> bool {
        self.manifest
            .events
            .iter()
            .any(|sub| sub.strip_prefix("thread.") == Some(kind))
    }
}
pub(crate) struct Loading {
    pub(crate) generation: u64,
    pub(crate) waiters: Vec<async_channel::Sender<Result<Rc<Jobs>>>>,
}
// Kept apart from the other settings so `host.settings()` never shows them. `None` until picked.
pub(crate) type Agents = Rc<RefCell<BTreeMap<String, Option<AgentChoice>>>>;
pub(crate) struct Discovered {
    pub(crate) manifest: Manifest,
    pub(crate) schemas: Vec<Schema>,
    pub(crate) icon: Vec<u8>,
    pub(crate) icons: BTreeMap<String, Vec<u8>>,
    pub(crate) themes: Vec<(String, ThemeFile)>,
}
pub(crate) struct Schema {
    pub(crate) value: Value,
    pub(crate) validator: crate::schema::Validator,
}
pub(crate) struct Loaded {
    pub(crate) _runtime: ScriptRuntime,
    pub(crate) jobs: Rc<Jobs>,
    pub(crate) processes: Entity<process::Processes>,
    pub(crate) downloads: downloads::Downloads,
    pub(crate) watches: crate::runtime::watch::Watches,
    pub(crate) sidecar: crate::sidecar::Sidecar,
}
impl Drop for Loaded {
    fn drop(&mut self) {
        self.sidecar.close();
    }
}

/// Why a named export did not mount.
#[derive(Debug, thiserror::Error)]
pub enum MountError {
    /// The plugin does not declare this export. The generation stays mounted.
    #[error("{0}")]
    Missing(String),
    #[error("{0}")]
    Failed(String),
}

fn after_boot(
    host: &Entity<PluginHost>,
    cx: &mut App,
    run: impl AsyncFnOnce(Entity<PluginHost>, &mut AsyncApp) -> Result<OpResult> + 'static,
) -> Task<Result<OpResult>> {
    let host = host.clone();
    let wait = host.update(cx, |host, _| host.wait_started());
    cx.spawn(async move |cx| {
        if let Some(wait) = wait {
            let _ = wait.await;
        }
        run(host, cx).await
    })
}

pub(crate) fn dispatch(request: PluginRequest, cx: &mut App) -> Task<Result<OpResult>> {
    let host = cx.global::<PluginHostGlobal>().0.clone();
    match request {
        PluginRequest::Warnings => after_boot(&host, cx, async move |host, cx| {
            Ok(OpResult::Warnings(host.read_with(cx, |host, _| {
                let tool_notes = host.tool_notes();
                host.records
                    .keys()
                    .filter_map(|id| {
                        host.outdated
                            .get(id)
                            .map(|reason| format!("plugin {id}: outdated: {reason}"))
                            .or_else(|| {
                                host.failure(id)
                                    .or_else(|| tool_notes.get(id).cloned())
                                    .map(|error| format!("plugin {id}: {error}"))
                            })
                    })
                    .collect()
            })))
        }),
        PluginRequest::Commands => after_boot(&host, cx, async move |host, cx| {
            Ok(OpResult::PluginCommands(
                host.read_with(cx, |host, _| plugin_commands::running(host)),
            ))
        }),
        PluginRequest::Tools { thread_id } => after_boot(&host, cx, async move |host, cx| {
            tools(&host, &thread_id, cx).await
        }),
        PluginRequest::CallTool {
            thread_id,
            name,
            input,
        } => after_boot(&host, cx, async move |host, cx| {
            call_tool(&host, &thread_id, &name, input, cx).await
        }),
        PluginRequest::Instruct {
            thread_id,
            project_id,
        } => after_boot(&host, cx, async move |host, cx| {
            instruct(&host, &thread_id, &project_id, cx).await
        }),
        PluginRequest::Logs => after_boot(&host, cx, async move |host, cx| logs(&host, cx).await),
        PluginRequest::Plugin(op, requester) => after_boot(&host, cx, async move |host, cx| {
            ops::run(&host, op, requester, cx).await
        }),
        PluginRequest::Keymap(op) => after_boot(&host, cx, async move |host, cx| {
            commands::keymap(&host, op, cx).await
        }),
        PluginRequest::SafeMode(on) => after_boot(&host, cx, async move |host, cx| {
            host.update(cx, |host, cx| host.set_safe_mode_preference(on, cx));
            Ok(OpResult::Done)
        }),
        PluginRequest::SafeModeActive => after_boot(&host, cx, async move |host, cx| {
            Ok(OpResult::Setting(Value::Bool(
                host.read_with(cx, |host, _| host.safe_mode()),
            )))
        }),
    }
}
impl PluginHost {
    pub(crate) fn mark_started(&mut self, cx: &mut Context<Self>) {
        self.started = true;
        for waiter in self.started_waiters.drain(..) {
            let _ = waiter.send(());
        }
        cx.notify();
    }

    fn wait_started(&mut self) -> Option<futures::channel::oneshot::Receiver<()>> {
        if self.started {
            return None;
        }
        let (sender, receiver) = futures::channel::oneshot::channel();
        self.started_waiters.push(sender);
        Some(receiver)
    }

    /// Whether safe mode is on for this run, by flag or preference.
    #[must_use]
    pub fn safe_mode(&self) -> bool {
        self.safe.flag || self.safe.preference
    }

    /// Whether `--safe-mode` forced safe mode for this run.
    #[must_use]
    pub fn safe_mode_forced(&self) -> bool {
        self.safe.flag
    }

    /// Whether plugins are paused, including while a safe-mode resume is in flight.
    #[must_use]
    pub fn plugins_paused(&self) -> bool {
        self.safe_mode() || self.safe.restore.is_some()
    }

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
    /// Registers a UI hook that drops a plugin's native pages when it stops or is removed.
    pub fn set_drop_pages(&mut self, drop_pages: DropPages) {
        self.drop_pages = Some(drop_pages);
    }
    pub(crate) fn drop_pages(&self, id: &PluginId, stores: &[[u8; 16]], cx: &mut App) {
        if let Some(drop_pages) = &self.drop_pages {
            drop_pages(id, stores, cx);
        }
    }
    #[must_use]
    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<PluginHostGlobal>().0.clone()
    }
    #[must_use]
    pub fn try_global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<PluginHostGlobal>()
            .map(|global| global.0.clone())
    }
}
// No activation is numbered 0, so no write matches a paused gate.
const PAUSED: u64 = 0;

fn failed_earlier(id: &PluginId, reason: &str) -> String {
    format!("plugin {id} failed earlier: {reason}; reload it to try again")
}

pub(crate) struct Paused {
    gate: Arc<Mutex<Option<u64>>>,
    was: Option<u64>,
    armed: bool,
}

impl Paused {
    pub(crate) fn commit(mut self) {
        self.armed = false;
    }
}

impl Drop for Paused {
    fn drop(&mut self) {
        let Ok(mut gate) = self.gate.lock() else {
            return;
        };
        if self.armed && *gate == Some(PAUSED) {
            *gate = self.was;
        }
    }
}

impl PluginHost {
    #[must_use]
    pub fn activation(&self, id: &PluginId) -> Option<u64> {
        self.permits
            .get(id)
            .and_then(|permit| *kg_process::lock(permit))
            .filter(|activation| *activation != PAUSED)
    }

    pub(crate) fn permit(&self, id: &PluginId) -> Option<kg_core::Permit> {
        let gate = self.permits.get(id)?;
        Some(kg_core::Permit::new(self.activation(id)?, gate.clone()))
    }

    pub(crate) fn changed_while_saving(id: &PluginId) -> OpError {
        OpError::Invalid(format!("plugin {id} changed while this was saving"))
    }

    pub(crate) fn end_activation(&mut self, id: &PluginId) {
        self.retarget(id, None);
    }

    /// Stops writes until the guard is committed or dropped, restoring what was there.
    pub(crate) fn pause_activation(&mut self, id: &PluginId) -> Paused {
        let gate = self
            .permits
            .entry(id.clone())
            .or_insert_with(|| Arc::new(Mutex::new(None)))
            .clone();
        let was = kg_process::lock(&gate).replace(PAUSED);
        Paused {
            gate,
            was,
            armed: true,
        }
    }

    pub(crate) fn begin_activation(&mut self, id: &PluginId) {
        self.next_activation = self.next_activation.saturating_add(1);
        let activation = self.next_activation;
        self.retarget(id, Some(activation));
    }
    fn retarget(&mut self, id: &PluginId, activation: Option<u64>) {
        let permit = self
            .permits
            .entry(id.clone())
            .or_insert_with(|| Arc::new(Mutex::new(None)));
        *kg_process::lock(permit) = activation;
    }
    pub(crate) fn has_event_subscriber(&self, kind: &str) -> bool {
        self.active.values().any(|active| active.subscribes(kind))
    }
    fn deliver_event(
        &mut self,
        event: &Event,
        project_id: &kg_domain::ProjectId,
        cx: &mut Context<Self>,
    ) {
        let kind = event.kind.type_name();
        let plugins: Vec<PluginId> = self
            .active
            .iter()
            .filter(|(_, active)| active.subscribes(kind))
            .map(|(id, _)| id.clone())
            .collect();
        if plugins.is_empty() {
            return;
        }
        let data = event_data(&event.kind);
        let job = Job::Event {
            type_name: kind,
            thread_id: &event.thread_id,
            project_id,
            data: &data,
        };
        for plugin in plugins {
            post(self, &plugin, &job, cx);
        }
    }
    pub(crate) fn deliver_workspace_event(
        &self,
        event: &kg_core::WorkspaceEvent,
        cx: &mut Context<Self>,
    ) {
        let kg_core::WorkspaceEvent::Event { event, project_id } = event else {
            return;
        };
        if !self.has_event_subscriber(event.kind.type_name()) {
            return;
        }
        let (event, project_id) = (event.clone(), project_id.clone());
        cx.spawn(async move |host, cx| {
            // The host is gone when kagan is closing.
            let _ = host.update(cx, |host, cx| host.deliver_event(&event, &project_id, cx));
        })
        .detach();
    }
    pub(crate) fn stop_programs(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl std::future::Future<Output = ()> + use<> {
        let finished: Vec<_> = self
            .active
            .values()
            .filter_map(|active| active.loaded.as_ref())
            .flat_map(|loaded| {
                loaded.downloads.close();
                loaded
                    .processes
                    .update(cx, |processes, _| processes.close())
            })
            .collect();
        async move {
            futures::future::join_all(finished.into_iter().map(|finished| async move {
                let _closed = finished.recv().await;
            }))
            .await;
        }
    }

    pub(crate) fn unload(&mut self, id: &PluginId, cx: &mut App) {
        self.running_commands.remove(id);
        self.command_states.remove(id);
        if let Some(strip) = crate::PluginStrip::global(cx) {
            strip.update(cx, |strip, cx| strip.clear(id, cx));
        }
        if let Some(ui) = HostUi::global(cx) {
            ui.update(cx, |ui, _| ui.unload(id));
        }
        let watcher = self.watcher.clone();
        if let Some(active) = self.active.get_mut(id) {
            drop(active.loading.take());
            if let Some(loaded) = active.loaded.take() {
                loaded.jobs.close();
                loaded.downloads.close();
                loaded.watches.close(&watcher);
                loaded
                    .processes
                    .update(cx, |processes, _| processes.close());
            }
        }
    }
}

async fn logs(host: &Entity<PluginHost>, cx: &mut AsyncApp) -> Result<OpResult> {
    let (data_dir, ids) = host.read_with(cx, |host, _| {
        (
            host.data_dir.clone(),
            host.records.keys().cloned().collect::<Vec<PluginId>>(),
        )
    });
    let logs = blocking(cx, move || {
        ids.into_iter()
            .map(|id| {
                let counts = crate::log::counts(&data_dir, &id);
                PluginLog { id, counts }
            })
            .collect()
    })
    .await;
    Ok(OpResult::PluginLogs(logs))
}
