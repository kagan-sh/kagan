use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
#[cfg(any(test, feature = "test"))]
use std::time::Duration;
use std::time::Instant;

use async_channel::Sender;
use gpui::{App, AsyncApp, Context, Entity, EventEmitter, Global, Subscription, Task, WeakEntity};
use kg_domain::{
    EnvironmentId, Event, MessageOrigin, Op, OpError, OpResult, OptionRole, PendingInteractionId,
    PluginKeymap, PluginOp, ProjectId, ThreadId,
};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::common::closed;
use crate::host::database::{Database, DatabaseTask, Result};
use crate::runtime::Runtime;
use crate::{Environment, Project, Requester, Thread};

pub type UiDispatch = Rc<
    dyn Fn(crate::dispatch::ui::UiJob, &mut App) -> Task<std::result::Result<OpResult, OpError>>,
>;

mod approval;
mod clock;
mod data;
mod events;
pub use data::{seed_preview, seed_preview_interactive};
mod drivers;
pub(crate) mod entity;
pub(crate) mod handle;
mod keymap;
mod plugins;
mod programs;
mod questions;
mod raise;
pub(crate) mod refresh;
pub(crate) mod reload;
pub(crate) mod waiting;
pub use questions::NO_ONE_HERE;
mod screens;
mod state;

pub(crate) use data::{PreviewMode, open_data, preview_mode};
pub(crate) use drivers::drive;
pub(crate) use handle::{WorkspaceCx, WorkspaceHandle, detached};
pub use plugins::Permit;
pub(crate) use questions::{DeleteAnswer, ask_archived_delete};
pub(crate) use raise::{Question, take_reply};
pub(crate) use waiting::{Raised, Reply, Waiting, WaitingKind};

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
}

#[cfg(any(test, feature = "test"))]
pub(crate) async fn hold(this: &WeakEntity<Workspace>, which: Hold, cx: &mut AsyncApp) {
    if let Ok(Some(entered)) = this.update(cx, |workspace, _| {
        workspace.hold_reached.get(&which).cloned()
    }) {
        let _ = entered.try_send(());
    }
    if let Ok(Some(held)) = this.update(cx, |workspace, _| workspace.holds.get(&which).cloned()) {
        // A dropped sender also releases the hold.
        let _ = held.recv().await;
    }
}

#[cfg(not(any(test, feature = "test")))]
pub(crate) fn hold(_: &WeakEntity<Workspace>, _: Hold, _: &mut AsyncApp) -> std::future::Ready<()> {
    std::future::ready(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmRole {
    Primary,
    Destructive,
}

impl ConfirmRole {
    fn option_role(self) -> OptionRole {
        match self {
            Self::Primary => OptionRole::Primary,
            Self::Destructive => OptionRole::Destructive,
        }
    }
}

pub(crate) enum Request {
    Op(Op, Option<MessageOrigin>),
    RemoveProject {
        id: ProjectId,
        threads: Vec<ThreadId>,
    },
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
pub(crate) type Envelope = (Request, oneshot::Sender<Result<OpResult>>);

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

type TellParent = fn(&mut Workspace, &ThreadId, News<'_>, &mut Context<Workspace>);

/// Lets the plugin host serve its operations without core depending on it.
pub type PluginDispatch = Rc<dyn Fn(PluginRequest, &mut App) -> Task<Result<OpResult>>>;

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
    pub(crate) projects: BTreeMap<ProjectId, Entity<Project>>,
    pub(crate) preparing_projects: BTreeMap<ProjectId, usize>,
    pub(crate) removing_projects: BTreeSet<ProjectId>,
    pub(crate) environments: BTreeMap<EnvironmentId, Entity<Environment>>,
    pub(crate) threads: BTreeMap<ThreadId, Entity<Thread>>,
    pub(crate) tasks: BTreeMap<ThreadId, Task<()>>,
    pub(crate) runs: BTreeMap<ThreadId, crate::thread::Run>,
    /// Whether the task that watches `terminals` is running.
    pub(crate) watching: bool,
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
    // Wall time at open plus executor time, so grace deadlines follow GPUI's test clock.
    pub(crate) clock: (kg_domain::Timestamp, Instant),
    pub(crate) refresh: refresh::Refresh,
    pub(crate) bus: crate::bus::CoreEventBus,
    pub(crate) snapshot_generation: u64,
    pub(crate) snapshot: std::sync::Mutex<Option<std::sync::Arc<crate::bus::WorkspaceSnapshot>>>,
    #[cfg(any(test, feature = "test"))]
    pub(crate) holds: BTreeMap<Hold, async_channel::Receiver<()>>,
    #[cfg(any(test, feature = "test"))]
    pub(crate) hold_reached: BTreeMap<Hold, async_channel::Sender<()>>,
    pub(crate) _database_task: DatabaseTask,
    pub(crate) _requests_task: Task<()>,
    pub(crate) _retire_task: Task<()>,
    pub(crate) _automation_task: Task<()>,
    pub(crate) _bus: Subscription,
    pub(crate) _quit: Subscription,
}
#[derive(Clone, Debug)]
pub enum WorkspaceEvent {
    Open,
    Skills,
    Settings,
    ProjectSettings(kg_domain::ProjectId),
    SettingsPlugins,
    /// Show the automations page, with a new automation for this project when one is named
    Automations(Option<kg_domain::ProjectId>),
    NewPlugin,
    NewSkill,
    Window(kg_domain::WindowOp),
    Event {
        event: Box<Event>,
        project_id: ProjectId,
    },
    Changed,
    /// A terminal's screen changed: the program's, or an extra one by number.
    Screen(ThreadId, Option<u32>),
    Waiting(ThreadId),
    Finished(ThreadId),
    /// A thread may need the person; the window decides whether to post a system notification
    Notice(ThreadId, kg_domain::NotifyReason),
    /// A thread's waiting messages changed: the window redraws the rows over its box
    Queue(ThreadId),
    /// `kg notify test`: post one test system notification
    NotifyTest,
    /// An automation paused itself: its name, and why
    AutomationPaused(String, String),
}
impl EventEmitter<WorkspaceEvent> for Workspace {}

pub(crate) struct WorkspaceGlobal(pub(crate) Entity<Workspace>);
impl Global for WorkspaceGlobal {}
impl Workspace {
    #[must_use]
    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<WorkspaceGlobal>().0.clone()
    }

    #[must_use]
    pub fn try_global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<WorkspaceGlobal>()
            .map(|global| global.0.clone())
    }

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
        let sent = self.requests.try_send((request, reply));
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
}

#[cfg(any(test, feature = "test"))]
pub fn use_codex_source(cx: &mut App, codex_home: Option<std::path::PathBuf>, codex_url: String) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| {
        workspace.usage.use_source(codex_home, codex_url);
    });
}

#[cfg(any(test, feature = "test"))]
pub fn use_claude_path(cx: &mut App, path: Option<std::ffi::OsString>) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_claude_path(path));
}

#[cfg(any(test, feature = "test"))]
pub fn use_claude_timeout(cx: &mut App, timeout: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| {
        workspace.usage.use_claude_timeout(timeout);
    });
}

#[cfg(any(test, feature = "test"))]
pub fn use_codex_timeout(cx: &mut App, timeout: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_timeout(timeout));
}

#[cfg(any(test, feature = "test"))]
pub fn use_agy_path(
    cx: &mut App,
    path: Option<std::ffi::OsString>,
    home: Option<std::path::PathBuf>,
) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_agy_path(path, home));
}

#[cfg(any(test, feature = "test"))]
pub fn use_agy_timeout(cx: &mut App, timeout: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_agy_timeout(timeout));
}

#[cfg(any(test, feature = "test"))]
pub fn advance_usage_clock(cx: &mut App, by: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.advance(by));
}
