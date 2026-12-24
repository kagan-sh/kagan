use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use async_channel::Sender;
use gpui::{App, AsyncApp, Entity, EventEmitter, Global, Subscription, Task, WeakEntity};
use kg_domain::{
    EnvironmentId, Event, MessageOrigin, Op, OpResult, PendingInteractionId, PluginKeymap,
    PluginOp, ProjectId, ThreadId,
};
use serde_json::Value;
use tokio::sync::oneshot;

use crate::bus::{CoreEvent, CoreEventSubscription};
use crate::host::database::DatabaseTask;
use crate::host::database::{Database, Result};
use crate::runtime::Runtime;
use crate::workspace::data::PreviewMode;
use crate::workspace::entity::{Environment, Project, Thread};
use crate::workspace::waiting::{Requester, Waiting};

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
        workspace.refresh.hold_reached.get(&which).cloned()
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

pub(crate) const QUIT_DEADLINE: Duration = Duration::from_secs(3);
pub(crate) enum Request {
    Op(Op, Option<MessageOrigin>),
    RemoveProject {
        id: ProjectId,
        threads: Vec<ThreadId>,
    },
    Run(Box<crate::thread::state::PreparedRun>),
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
    pub(crate) runs: BTreeMap<ThreadId, crate::thread::state::Run>,
    /// Whether the task that watches `terminals` is running.
    pub(crate) watching: bool,
    pub(crate) watch: crate::thread::state::Watch,
    /// Environments whose folder removal is running outside the operation loop.
    pub(crate) removing: BTreeSet<EnvironmentId>,
    /// Whether the archived delete is removing threads and shrinking the file.
    pub(crate) freeing_space: bool,
    // The archived delete's waiting questions; a restore or archive withdraws the words they name.
    pub(crate) archived_delete_questions: BTreeSet<PendingInteractionId>,
    pub(crate) diffs: std::sync::Arc<crate::diff::Cache>,
    pub(crate) usage: crate::usage::cache::Cache,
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
    pub(crate) ui: Option<crate::workspace::ui::UiDispatch>,
    pub(crate) sections: Vec<kg_domain::Section>,
    pub(crate) requests: Sender<Envelope>,
    // Wall time at open plus executor time, so grace deadlines follow GPUI's test clock.
    pub(crate) clock: (kg_domain::Timestamp, Instant),
    pub(crate) refresh: Refresh,
    pub(crate) bus: crate::bus::CoreEventBus,
    pub(crate) snapshot_generation: u64,
    pub(crate) snapshot: std::sync::Mutex<Option<std::sync::Arc<crate::bus::WorkspaceSnapshot>>>,
    #[cfg(any(test, feature = "test"))]
    pub(crate) holds: BTreeMap<Hold, async_channel::Receiver<()>>,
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
#[derive(Default)]
pub(crate) struct Refresh {
    pub(crate) generation: u64,
    pub(crate) running: bool,
    pub(crate) calls: u64,
    pub(crate) waiters: Vec<(u64, oneshot::Sender<Result<()>>)>,
    #[cfg(any(test, feature = "test"))]
    pub(crate) hold_reached: BTreeMap<Hold, async_channel::Sender<()>>,
}

/// A run's result, and the thread it made. The thread is known once the run has been prepared,
/// so a run that then fails still names the thread it left behind.
pub(crate) type RunOutcome = (Option<kg_domain::ThreadId>, Result<OpResult>);

impl Workspace {
    #[must_use]
    pub fn subscribe_events(&self) -> CoreEventSubscription {
        self.bus.subscribe()
    }

    pub(crate) fn mirror(&self, event: &WorkspaceEvent) {
        if !self.bus.has_subscribers() {
            return;
        }
        match event {
            WorkspaceEvent::Changed => {
                let generation = self.snapshot_generation;
                let _ = self.bus.publish(CoreEvent::WorkspaceChanged { generation });
            }
            WorkspaceEvent::Event { event, project_id } => {
                let _ = self.bus.publish(CoreEvent::ThreadEvent {
                    project_id: project_id.clone(),
                    event: event.clone(),
                });
            }
            WorkspaceEvent::Screen(thread_id, extra) => {
                let _ = self.bus.publish(CoreEvent::ScreenDirty {
                    thread_id: thread_id.clone(),
                    extra: *extra,
                });
            }
            _ => {}
        }
    }
}
