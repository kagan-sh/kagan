use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use kg_core::WorkspaceHandle;
use kg_domain::{OpError, PluginId, ThemeFile, ThreadId};
use serde_json::{Map, Value};

use crate::discover::Schema;
use crate::jobs::Jobs;
use crate::manifest::{AgentChoice, Grant, Manifest};
use crate::{Contributions, DropPages, HostUi, Result, downloads, index, process, secret};

mod activation;
mod boot;
mod dispatch;
pub(crate) mod engine;
mod events;
mod handle;
mod loading;
mod plugin_commands;
mod status;
mod tools;
mod views;

#[cfg(test)]
pub(crate) struct PluginHostGlobal(pub(crate) PluginHostHandle);
#[cfg(test)]
impl gpui::Global for PluginHostGlobal {}

pub(crate) use activation::{activate, start};
pub use boot::{init, init_safe_mode};
#[cfg(test)]
pub(crate) use dispatch::dispatch;
pub(crate) use engine::Bridge;
pub use handle::{HostCx, PluginHostHandle, subscribe_changes};
pub(crate) use handle::{WeakHost, notify_changed};
pub(crate) use status::load_status;
#[cfg(test)]
pub(crate) use tools::instruct;

#[derive(Default)]
struct SafeMode {
    flag: bool,
    preference: bool,
    restore: Option<kg_core::RuntimeTask<()>>,
}

type Schedules = Vec<async_channel::Sender<()>>;

/// Enabled contributions, discovered without executing plugin code.
///
/// # Errors
/// When the plugin host has not been initialized.
pub fn contributions<C: ?Sized>(cx: &C) -> Result<Vec<(PluginId, Contributions)>> {
    let host = PluginHost::try_global(cx)
        .ok_or_else(|| OpError::Failed("the plugin host is unavailable".into()))?;
    Ok(host
        .read(cx)
        .active
        .iter()
        .map(|(id, active)| (id.clone(), active.manifest.ui.clone()))
        .collect())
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
    pub(crate) workspace: WorkspaceHandle,
    pub(crate) data_dir: PathBuf,
    pub(crate) secrets: secret::Store,
    /// The source of the install that runs now, if one does. One install runs at a time.
    pub(crate) installing: Arc<Mutex<Option<String>>>,
    /// Index locations, searched in this order, or why the saved list cannot be read.
    pub(crate) indexes: std::result::Result<Vec<String>, index::Error>,
    /// Dropping this sender stops the install that runs now.
    pub(crate) install_stop: Arc<Mutex<Option<async_channel::Sender<()>>>>,
    /// Each installed plugin's name and version from its manifest, kept whether or not it runs.
    pub(crate) identities: BTreeMap<PluginId, (String, String)>,
    pub(crate) warnings: BTreeMap<PluginId, String>,
    /// Plugins whose manifests are made for kagan's old native plugin UI.
    pub(crate) outdated: BTreeMap<PluginId, String>,
    pub(crate) records: BTreeMap<PluginId, kg_domain::Plugin>,
    pub(crate) running_commands: BTreeMap<PluginId, BTreeMap<String, RunningCommand>>,
    pub(crate) command_states: BTreeMap<PluginId, BTreeMap<String, CommandState>>,
    pub(crate) started: bool,
    started_waiters: Vec<futures::channel::oneshot::Sender<()>>,
    pub(crate) watcher: kg_watch::Watcher,
    pub(crate) active: BTreeMap<PluginId, Active>,
    pub(crate) previews: crate::runtime::preview::Previews,
    pub(crate) next_activation: u64,
    pub(crate) next_generation: u64,
    pub(crate) permits: BTreeMap<PluginId, Arc<Mutex<Option<u64>>>>,
    pub(crate) drop_pages: Option<DropPages>,
    pub(crate) window_keys: Vec<crate::keys::Taken>,
    pub(crate) _events: kg_core::EventSubscription,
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
pub(crate) async fn hold<C: ?Sized>(host: &PluginHostHandle, which: Hold, _cx: &C) -> bool {
    let Some(hold) = host.update(&mut (), |host, _| host.holds.remove(&which)) else {
        return false;
    };
    let _ = hold.recv().await;
    true
}

#[cfg(not(test))]
pub(crate) async fn hold<C: ?Sized>(_host: &PluginHostHandle, _which: Hold, _cx: &C) -> bool {
    false
}

pub(crate) fn record<C: ?Sized>(
    host: &PluginHostHandle,
    id: &PluginId,
    cx: &C,
) -> Result<kg_domain::Plugin> {
    host.read_with(cx, |host, _| host.records.get(id).cloned())
        .ok_or_else(|| OpError::NotFound(format!("plugin {id} is not installed")))
}

pub(crate) struct RunningCommand {
    pub(crate) activation: Option<u64>,
    pub(crate) count: usize,
}

#[derive(Default)]
pub(crate) struct CommandState {
    global_on: Option<bool>,
    thread_on: BTreeMap<ThreadId, bool>,
    global_title: Option<String>,
    thread_titles: BTreeMap<ThreadId, String>,
}

impl CommandState {
    pub(crate) fn on(&self, thread: Option<&ThreadId>) -> Option<bool> {
        thread
            .and_then(|thread| self.thread_on.get(thread).copied())
            .or(self.global_on)
    }

    pub(crate) fn title(&self, thread: Option<&ThreadId>) -> Option<&str> {
        thread
            .and_then(|thread| self.thread_titles.get(thread).map(String::as_str))
            .or(self.global_title.as_deref())
    }

    pub(crate) fn set_on(&mut self, thread: Option<ThreadId>, on: bool) {
        if let Some(thread) = thread {
            self.thread_on.insert(thread, on);
        } else {
            self.global_on = Some(on);
        }
    }

    pub(crate) fn set_title(&mut self, thread: Option<ThreadId>, title: String) {
        if let Some(thread) = thread {
            self.thread_titles.insert(thread, title);
        } else {
            self.global_title = Some(title);
        }
    }
}

pub(crate) struct Active {
    pub(crate) root: PathBuf,
    pub(crate) manifest: Manifest,
    pub(crate) icon: Vec<u8>,
    pub(crate) icons: BTreeMap<String, Vec<u8>>,
    pub(crate) themes: Vec<(String, ThemeFile)>,
    pub(crate) grant: Grant,
    pub(crate) schemas: Vec<Schema>,
    pub(crate) settings: Arc<Mutex<Map<String, Value>>>,
    pub(crate) agents: Agents,
    pub(crate) bindings: BTreeMap<String, Option<String>>,
    pub(crate) fault: Option<String>,
    pub(crate) fault_kind: Option<kg_script::ScriptErrorKind>,
    pub(crate) loaded: Option<Loaded>,
    pub(crate) loading: Option<Loading>,
    /// Counts each load of this plugin, so a view from an older load can be told apart.
    pub(crate) generation: u64,
    /// Dropping these stops the plugin's schedules.
    pub(crate) _schedules: Schedules,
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
    pub(crate) waiters: Vec<async_channel::Sender<Result<Arc<Jobs>>>>,
}
// Kept apart from the other settings so `host.settings()` never shows them. `None` until picked.
pub(crate) type Agents = Arc<Mutex<BTreeMap<String, Option<AgentChoice>>>>;
pub(crate) struct Loaded {
    pub(crate) _driver: crate::runtime::host::engine::Driver,
    pub(crate) jobs: Arc<Jobs>,
    pub(crate) processes: Arc<process::Processes>,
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

impl PluginHost {
    pub(crate) fn mark_started(&mut self, cx: &mut HostCx) {
        self.started = true;
        for waiter in self.started_waiters.drain(..) {
            let _ = waiter.send(());
        }
        cx.notify();
    }

    pub(crate) fn close(&mut self) {
        self.previews.quit_all();
        for active in self.active.values_mut() {
            if let Some(loaded) = active.loaded.take() {
                loaded.jobs.close();
                loaded.downloads.close();
                loaded.watches.close(&self.watcher);
                loaded.processes.close();
            }
        }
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

    pub fn set_window_keys(&mut self, keys: Vec<crate::keys::Taken>) {
        self.window_keys = keys;
    }

    /// Registers a UI hook that drops a plugin's native pages when it stops or is removed.
    pub fn set_drop_pages(&mut self, drop_pages: DropPages) {
        self.drop_pages = Some(drop_pages);
    }
    pub(crate) fn drop_pages(&self, id: &PluginId, stores: &[[u8; 16]]) {
        if let Some(drop_pages) = &self.drop_pages {
            drop_pages(id, stores);
        }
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
    pub(crate) fn stop_programs(&mut self) -> impl std::future::Future<Output = ()> + use<> {
        let finished: Vec<_> = self
            .active
            .values()
            .filter_map(|active| active.loaded.as_ref())
            .flat_map(|loaded| {
                loaded.downloads.close();
                loaded.processes.close()
            })
            .collect();
        async move {
            futures::future::join_all(finished.into_iter().map(|finished| async move {
                let _closed = finished.recv().await;
            }))
            .await;
        }
    }

    pub(crate) fn unload(&mut self, id: &PluginId, _cx: &mut HostCx) {
        self.running_commands.remove(id);
        self.command_states.remove(id);
        if let Some(strip) = crate::PluginStrip::global(&()) {
            strip.clear_id(id);
        }
        if let Some(ui) = HostUi::global(&()) {
            ui.unload(id);
        }
        let watcher = self.watcher.clone();
        if let Some(active) = self.active.get_mut(id) {
            drop(active.loading.take());
            if let Some(loaded) = active.loaded.take() {
                loaded.jobs.close();
                loaded.downloads.close();
                loaded.watches.close(&watcher);
                loaded.processes.close();
            }
        }
    }
}
