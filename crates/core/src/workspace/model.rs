use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Instant;

use async_channel::Sender;
use kg_domain::{
    EnvironmentId, Event, MessageOrigin, Op, OpError, OpResult, OptionRole, PendingInteractionId,
    PluginKeymap, PluginOp, ProjectId, ThreadId,
};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::bus::WorkspaceEvent;
use crate::common::closed;
use crate::host::database::{Database, DatabaseTask, Result};
use crate::runtime::{OrderedRuntime, Runtime};
use crate::{Environment, Project, Requester, Thread};

use super::data::PreviewMode;
use super::refresh::Refresh;
use super::waiting::Waiting;

pub(crate) type PluginFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;
pub type UiDispatch = std::sync::Arc<
    dyn Fn(crate::dispatch::ui::UiJob) -> PluginFuture<std::result::Result<OpResult, OpError>>
        + Send
        + Sync,
>;

/// A step that waits in tests until a value is sent; outside tests `hold` returns at once.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Hold {
    Removal,
    Run,
    Delete,
    Screen,
    Start,
    Queue,
    Archive,
    Read,
    Vacuum,
    Refresh,
    EditTarget,
    TurnEnd,
    Rewind,
    Restart,
    EventSaved,
    Prompt,
}

#[cfg(any(test, feature = "test"))]
pub(crate) async fn hold(handle: &WorkspaceHandle, which: Hold) {
    let (entered, held) = handle
        .read(|workspace, _| {
            (
                workspace.hold_reached.get(&which).cloned(),
                workspace.holds.get(&which).cloned(),
            )
        })
        .unwrap_or((None, None));
    if let Some(entered) = entered {
        let _ = entered.try_send(());
    }
    if let Some(held) = held {
        let _ = held.recv().await;
    }
}

#[cfg(not(any(test, feature = "test")))]
pub(crate) fn hold(_: &WorkspaceHandle, _: Hold) -> std::future::Ready<()> {
    std::future::ready(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmRole {
    Primary,
    Destructive,
}

impl ConfirmRole {
    pub(crate) fn option_role(self) -> OptionRole {
        match self {
            Self::Primary => OptionRole::Primary,
            Self::Destructive => OptionRole::Destructive,
        }
    }
}

pub(crate) enum Request {
    Op(Op, Option<Requester>, Option<MessageOrigin>),
    Run(Box<crate::thread::PreparedRun>),
    Answer {
        thread_id: ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: std::collections::BTreeMap<String, serde_json::Value>,
    },
    AnswerStandalone {
        interaction_id: PendingInteractionId,
        option_id: String,
    },
    /// The person dismissed a question: its row goes and the asker is told it was cancelled.
    CancelQuestion {
        thread_id: ThreadId,
        interaction_id: PendingInteractionId,
    },
    Sweep,
    /// The first sweep after open: finish removals the previous process left.
    Leftovers,
    /// Folder I/O finished; apply the outcome only if the env is still `destroyed`.
    RemovalDone {
        environment: kg_domain::Environment,
        outcome: Result<()>,
        refusal: Option<String>,
    },
    /// The program in a thread's terminal ended; record how.
    Exited {
        thread_id: ThreadId,
        exit: kg_terminal::Exit,
    },
    /// A locked title stays, and the rename fails.
    RenameOnce {
        id: ThreadId,
        title: String,
    },
}

pub(crate) enum Envelope {
    Request(Box<Request>, oneshot::Sender<Result<OpResult>>),
    RemoveProject {
        id: ProjectId,
        threads: Vec<ThreadId>,
        reply: oneshot::Sender<Result<OpResult>>,
    },
}

/// The operations core hands to the plugin host.
impl std::fmt::Debug for PluginRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::Warnings => "Warnings",
            Self::Commands => "Commands",
            Self::Tools { .. } => "Tools",
            Self::CallTool { .. } => "CallTool",
            Self::Instruct { .. } => "Instruct",
            Self::Logs => "Logs",
            Self::Plugin(..) => "Plugin",
            Self::Keymap(..) => "Keymap",
            Self::SafeMode(..) => "SafeMode",
            Self::SafeModeActive => "SafeModeActive",
        };
        f.write_str(name)
    }
}

pub enum PluginRequest {
    Warnings,
    /// The `kg` commands of every running plugin, for the generated plugin-commands skill.
    Commands,
    Tools {
        thread_id: ThreadId,
    },
    CallTool {
        thread_id: ThreadId,
        name: String,
        input: Value,
    },
    Instruct {
        thread_id: ThreadId,
        project_id: ProjectId,
    },
    /// The log counts of each installed plugin, for diagnostics.
    Logs,
    Plugin(PluginOp, Option<Requester>),
    /// A shortcut of a plugin's command, named `<plugin-id>:<command>`
    Keymap(PluginKeymap),
    /// Sets the plugin-safe-mode preference; `true` pauses plugins, `false` resumes them.
    SafeMode(bool),
    /// Reports whether safe mode is active for this run.
    SafeModeActive,
}

#[derive(Clone, Copy)]
pub(crate) enum News<'a> {
    Asked(&'a str),
    Events(&'a [Event]),
}

type TellParent = fn(&mut Workspace, &ThreadId, News<'_>, &mut WorkspaceCx);

/// Lets the plugin host serve its operations without core depending on it.
pub type PluginDispatch =
    std::sync::Arc<dyn Fn(PluginRequest) -> PluginFuture<Result<OpResult>> + Send + Sync>;

impl std::fmt::Debug for Workspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Workspace")
            .field("data_dir", &self.data_dir)
            .finish_non_exhaustive()
    }
}

pub struct Workspace {
    pub(crate) pending: BTreeMap<PendingInteractionId, Waiting>,
    pub(crate) runtime: Runtime,
    pub(crate) database: Database,
    pub(crate) data_dir: PathBuf,
    pub(crate) cli: PathBuf,
    /// Where this app listens for `kg`; every process it starts gets it as `KG_SOCKET`.
    pub(crate) socket: Option<std::ffi::OsString>,
    /// Whether this data folder is a preview's, which `seed_preview` made.
    pub(crate) preview: PreviewMode,
    pub(crate) projects: BTreeMap<ProjectId, Project>,
    pub(crate) preparing_projects: BTreeMap<ProjectId, usize>,
    pub(crate) removing_projects: BTreeSet<ProjectId>,
    pub(crate) environments: BTreeMap<EnvironmentId, Environment>,
    pub(crate) threads: BTreeMap<ThreadId, Thread>,
    pub(crate) runs: BTreeMap<ThreadId, crate::thread::Run>,
    /// Whether the task that watches `terminals` is running.
    pub(crate) watching: bool,
    pub(crate) quitting: bool,
    pub(crate) watch: crate::thread::Watch,
    /// Environments whose folder removal is running outside the operation loop.
    pub(crate) removing: BTreeSet<EnvironmentId>,
    /// Whether the archived delete is removing threads and shrinking the file.
    pub(crate) freeing_space: bool,
    // The archived delete's waiting questions; a restore or archive withdraws the words they name.
    pub(crate) archived_delete_questions: BTreeSet<PendingInteractionId>,
    pub(crate) diffs: std::sync::Arc<crate::diff::Cache>,
    pub(crate) usage: crate::usage::Cache,
    pub(crate) saved_programs: Vec<kg_domain::SavedProgram>,
    pub(crate) saved_icons: BTreeMap<PathBuf, std::sync::Arc<[u8]>>,
    pub(crate) saved_icon_stamps: BTreeMap<PathBuf, (std::time::SystemTime, u64)>,
    pub(crate) updater: crate::update::Updater,
    pub(crate) keymap: kg_domain::Keymap,
    pub(crate) keymap_error: Option<String>,
    pub(crate) plugins: Option<PluginDispatch>,
    /// Where this workspace finds programs, when a test has set it; None is the login PATH
    #[cfg(any(test, feature = "test"))]
    pub(crate) program_environment: Option<crate::host::program::ProgramEnvironment>,
    /// Where a test says a program keeps its files, by the variable that names the folder.
    #[cfg(any(test, feature = "test"))]
    pub(crate) homes: BTreeMap<&'static str, PathBuf>,
    pub(crate) tell_parent: TellParent,
    pub(crate) ui: Option<UiDispatch>,
    pub(crate) sections: Vec<kg_domain::Section>,
    pub(crate) requests: Sender<Envelope>,
    // Wall time at open plus executor time, so grace deadlines follow the runtime's clock.
    pub(crate) clock: (kg_domain::Timestamp, Instant),
    pub(crate) refresh: Refresh,
    pub(crate) archived_purge_at: Option<kg_domain::Timestamp>,
    pub(crate) bus: crate::bus::CoreEventBus,
    pub(crate) preferences: crate::bus::PreferenceBus,
    pub(crate) snapshot_generation: u64,
    pub(crate) snapshot: std::sync::Mutex<Option<std::sync::Arc<crate::bus::WorkspaceSnapshot>>>,
    #[cfg(any(test, feature = "test"))]
    pub(crate) holds: BTreeMap<Hold, async_channel::Receiver<()>>,
    #[cfg(any(test, feature = "test"))]
    pub(crate) hold_reached: BTreeMap<Hold, async_channel::Sender<()>>,
    pub(crate) database_task: Option<DatabaseTask>,
}

impl WorkspaceHandle {
    /// # Errors
    ///
    /// Returns an error when the workspace has closed.
    pub fn updater(&self) -> Result<crate::update::Updater> {
        self.read(|workspace, _| workspace.updater.clone())
    }
}

impl Workspace {
    pub(crate) fn close(&mut self) {
        self.database_task.take();
        self.pending.clear();
        self.runs.clear();
    }

    pub(crate) fn changed(&mut self, cx: &mut WorkspaceCx) {
        self.touch();
        cx.emit(WorkspaceEvent::Changed);
    }

    pub(crate) fn emit_changed(&mut self, cx: &mut WorkspaceCx) {
        self.invalidate_snapshot();
        cx.emit(WorkspaceEvent::Changed);
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        self.close();
    }
}

impl Workspace {
    #[must_use]
    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }
    /// Finds this workspace's programs on `path` and starts them with `shell`, instead of the login
    /// PATH and the shell. A test calls this so its program list does not depend on the machine.
    #[cfg(any(test, feature = "test"))]
    pub fn use_program_environment(&mut self, path: &std::path::Path, shell: &std::path::Path) {
        self.program_environment = Some(crate::host::program::ProgramEnvironment {
            path: path.as_os_str().to_owned(),
            shell: shell.as_os_str().to_owned(),
        });
    }
    #[cfg(any(test, feature = "test"))]
    pub fn use_program_home(&mut self, home: &std::path::Path) {
        self.homes
            .insert(crate::host::program::home_variable(), home.to_owned());
    }
    pub(crate) fn submit(
        &self,
        request: Request,
    ) -> impl std::future::Future<Output = Result<OpResult>> + use<> {
        let (reply, receive) = oneshot::channel();
        let sent = self
            .requests
            .try_send(Envelope::Request(Box::new(request), reply));
        async move {
            sent.map_err(|_| closed("workspace closed"))?;
            receive.await.map_err(|_| closed("workspace closed"))?
        }
    }
}
impl Workspace {
    pub(crate) fn invalidate_snapshot(&mut self) {
        self.snapshot_generation += 1;
        *kg_process::lock(&self.snapshot) = None;
    }

    pub(crate) fn advance_thread_snapshot(&mut self, id: &ThreadId) {
        self.snapshot_generation += 1;
        let mut cached = kg_process::lock(&self.snapshot);
        if let Some(snapshot) = cached.as_mut()
            && let Some(record) = self.threads.get(id).map(Thread::record)
            && let Some(live) = Arc::get_mut(snapshot)
            && let Some(thread) = live.threads.iter_mut().find(|thread| &thread.id == id)
        {
            live.generation = self.snapshot_generation;
            thread.updated_at = record.updated_at;
            return;
        }
        *cached = None;
    }
}

pub(crate) struct Shared {
    pub(crate) state: Mutex<Workspace>,
    pub(crate) bus: crate::bus::CoreEventBus,
    pub(crate) preferences: crate::bus::PreferenceBus,
    pub(crate) operations: OrderedRuntime,
    pub(crate) closed: AtomicBool,
    pub(crate) watchers: Mutex<Vec<(u64, Watcher)>>,
    pub(crate) next_watcher: AtomicU64,
    pub(crate) pending_events: Mutex<VecDeque<(u64, Vec<WorkspaceEvent>)>>,
    pub(crate) publisher: Mutex<()>,
    pub(crate) event_writer: tokio::sync::RwLock<()>,
}

type Watcher = Arc<Mutex<Box<dyn FnMut(&WorkspaceEvent) + Send>>>;

impl Shared {
    pub(crate) fn publish_pending(&self) {
        let _one = kg_process::lock(&self.publisher);
        loop {
            let batch = kg_process::lock(&self.pending_events).pop_front();
            let Some((generation, events)) = batch else {
                break;
            };
            self.publish(&events, generation);
        }
    }

    pub(crate) fn queue(&self, generation: u64, events: Vec<WorkspaceEvent>) {
        kg_process::lock(&self.pending_events).push_back((generation, events));
    }

    fn publish(&self, events: &[WorkspaceEvent], generation: u64) {
        let has_subscribers = self.bus.has_subscribers();
        for event in events {
            if !has_subscribers {
                continue;
            }
            let core = match event {
                WorkspaceEvent::Changed => crate::bus::CoreEvent::WorkspaceChanged { generation },
                WorkspaceEvent::Event { event, project_id } => crate::bus::CoreEvent::ThreadEvent {
                    project_id: project_id.clone(),
                    event: event.clone(),
                },
                WorkspaceEvent::Screen(thread_id, extra) => crate::bus::CoreEvent::ScreenDirty {
                    thread_id: thread_id.clone(),
                    extra: *extra,
                },
                other => crate::bus::CoreEvent::Workspace(other.clone()),
            };
            let _ = self.bus.publish(core);
        }
        let watchers: Vec<(u64, Watcher)> = kg_process::lock(&self.watchers).clone();
        for event in events {
            for (_, watcher) in &watchers {
                if let Ok(mut callback) = watcher.lock() {
                    callback(event);
                }
            }
        }
    }
}

pub struct EventSubscription {
    pub(crate) shared: Weak<Shared>,
    pub(crate) id: u64,
}

impl std::fmt::Debug for EventSubscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventSubscription").finish_non_exhaustive()
    }
}

impl Drop for EventSubscription {
    fn drop(&mut self) {
        if let Some(shared) = self.shared.upgrade() {
            kg_process::lock(&shared.watchers).retain(|(id, _)| *id != self.id);
        }
    }
}

#[derive(Clone)]
pub struct WorkspaceHandle {
    pub(crate) shared: Arc<Shared>,
}

impl std::fmt::Debug for WorkspaceHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkspaceHandle").finish_non_exhaustive()
    }
}

pub struct WorkspaceCx {
    shared: Arc<Shared>,
    pub(crate) events: Vec<WorkspaceEvent>,
}

impl std::fmt::Debug for WorkspaceCx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkspaceCx").finish_non_exhaustive()
    }
}

impl WorkspaceCx {
    pub(crate) fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            events: Vec::new(),
        }
    }

    pub fn emit(&mut self, event: WorkspaceEvent) {
        self.events.push(event);
    }

    pub(crate) fn thread<R>(
        workspace: &Workspace,
        id: &ThreadId,
        read: impl FnOnce(&Thread) -> R,
    ) -> Option<R> {
        workspace.threads.get(id).map(read)
    }

    pub(crate) fn thread_mut<R>(
        workspace: &mut Workspace,
        id: &ThreadId,
        update: impl FnOnce(&mut Thread) -> R,
    ) -> Option<R> {
        let thread = workspace.threads.get_mut(id)?;
        Some(update(thread))
    }

    pub(crate) fn spawn<F, Fut>(&self, work: F)
    where
        F: FnOnce(WorkspaceHandle) -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let weak = WeakWorkspace(Arc::downgrade(&self.shared));
        self.shared
            .operations
            .spawn(async move {
                if let Ok(handle) = weak.upgrade() {
                    work(handle).await;
                }
            })
            .detach();
    }
}

#[derive(Clone)]
pub(crate) struct WeakWorkspace(pub(crate) Weak<Shared>);

impl WeakWorkspace {
    pub(crate) fn upgrade(&self) -> Result<WorkspaceHandle> {
        let shared = self.0.upgrade().ok_or_else(|| closed("workspace closed"))?;
        if shared.closed.load(Ordering::Acquire) {
            return Err(closed("workspace closed"));
        }
        Ok(WorkspaceHandle { shared })
    }
}

impl std::fmt::Debug for WeakWorkspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WeakWorkspace").finish_non_exhaustive()
    }
}

pub(crate) fn take_reply(workspace: &mut Workspace, id: &PendingInteractionId) -> Option<Waiting> {
    workspace.pending.remove(id)
}
