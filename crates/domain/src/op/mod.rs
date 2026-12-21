mod automation;
mod browser;
mod check;
mod config;
mod diagnostics;
mod diff;
mod env;
mod environment;
mod frontmatter;
mod guide;
mod index;
mod instructions;
mod keymap;
mod notify;
mod plugin;
mod preference;
mod program;
mod project;
mod saved_prompt;
mod section;
mod settings;
mod skill;
#[cfg(test)]
mod skill_test;
mod surface;
mod terminal;
mod theme;
mod thread;
mod turn;
mod ui;
mod window;

use std::path::PathBuf;

use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    AgentTool, Environment, EnvironmentId, Event, IndexEntry, Listing, PendingInteraction, Plugin,
    PluginCommand, PluginId, PluginLog, PreviewOp, ProgramList, Project, ProjectId,
    ProviderCatalog, SavedPrompt, Sidebar, Thread, ThreadId,
};

pub use automation::{
    Automation, AutomationOp, AutomationRun, AutomationTime, Clock, FAILED_RUNS_LIMIT,
    INTERVAL_MAX, LinkError, RunKind, link_valid,
};
pub use browser::{
    BrowserConsoleEntry, BrowserControl, BrowserOp, BrowserSnapshot, BrowserTabView, BrowserView,
    PageAction,
};
pub use check::{CheckError, check};
pub use config::ConfigOp;
pub use diagnostics::DiagnosticsOp;
pub use diff::{DiffOp, DiffQuery, DiffScope};
pub use env::{EnvOp, refused_env_name};
pub use environment::{
    BranchList, EnvironmentOp, EnvironmentSpec, FOLDER_IN_USE, PinnedSetup, ProjectBranch,
    SetupConsent, SetupFile,
};
pub use guide::GuideChapter;
pub use index::IndexOp;
pub use instructions::{INSTRUCTIONS_MAX, InstructionsOp};
pub use keymap::{
    CommandGroup, FIXED_KEYS, FixedKey, KEYMAP_VERSION, KeyContext, KeyPlatform, Keymap,
    KeymapAction, KeymapOp, PluginKeymap, SHORTCUTS, Shortcut, ShortcutGroup, ShortcutScope,
    ShortcutWhen, conflict, default_chord, expand_secondary, overlaps,
};
pub use notify::NotifyOp;
#[cfg(unix)]
pub use plugin::SOCKET_PATH_MAX;
pub use plugin::{
    OutdatedPlugin, PluginOp, PluginPreview, PluginPreviewOp, RailAction, UpdateTarget,
};
pub use preference::PreferenceOp;
pub use program::ProgramOp;
pub use project::ProjectOp;
pub use saved_prompt::SavedPromptOp;
pub use section::SectionOp;
pub use settings::SettingsOp;
pub use skill::{Skill, SkillOp, SkillSource, SkillTemplate};
pub use surface::{
    Slot, SlotChoice, SlotChoiceError, SurfaceAct, SurfaceItem, SurfaceOp, SurfacePlacement,
};
pub use terminal::{
    ExtraTerminal, SCREEN_MAX_BYTES, SelectMode, TERMINAL_COLS, TERMINAL_ROWS, TerminalOp,
};
pub use theme::{
    Appearance, DEFAULT_THEME, ThemeOp, ThemeSettings, valid_theme_choice, valid_theme_id,
};
pub use thread::{
    EVENTS_PAGE, EVENTS_PAGE_MAX, MAX_THREAD_HIERARCHY_DEPTH, Metadata, OWN_THREAD, OptionChoice,
    Order, Run, SEARCH_DEFAULT, SEARCH_LIMIT, SEARCH_TEXT_MAX, TEXT_MAX, ThreadOp, WaitOutcome,
    branch_slug, valid_branch, with_parent_clear, with_self,
};
pub use turn::TurnOp;
pub use ui::{
    DropSide, UI_PERSON_ONLY, UI_RESIZE_VISIBLE, UI_SCREENSHOT_UNAVAILABLE, UI_UNAVAILABLE,
    UiBounds, UiElement, UiOp, UiSnapshot,
};
pub use window::WindowOp;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Subcommand)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Op {
    /// Current thread context and plugin warnings
    Status {
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: Option<ThreadId>,
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
        #[arg(long, env = "KG_ENVIRONMENT_ID")]
        environment_id: Option<EnvironmentId>,
    },
    /// Concepts and command chapters
    Guide { chapter: Option<GuideChapter> },
    /// Find, read and create skills
    #[command(subcommand)]
    Skill(SkillOp),
    /// Open a window
    Open,
    /// Threads
    #[command(subcommand)]
    Thread(ThreadOp),
    /// A named text, a program line, and a time, that starts a thread in a chosen folder
    #[command(subcommand)]
    Automation(AutomationOp),
    /// Projects
    #[command(subcommand)]
    Project(ProjectOp),
    /// Programs a new thread can run, as the new-thread picker lists them
    #[command(subcommand)]
    Program(ProgramOp),
    /// Environments
    #[command(subcommand)]
    Environment(EnvironmentOp),
    /// Environment variables every program kagan starts gets, global or per project
    #[command(subcommand)]
    Env(EnvOp),
    /// Plugins
    #[command(subcommand)]
    Plugin(PluginOp),
    /// Projects, sections and threads as the sidebar shows them
    Sidebar,
    /// Named groups threads are filed under
    #[command(subcommand)]
    Section(SectionOp),
    /// Saved prompts: stored text the person can send
    #[command(subcommand)]
    SavedPrompt(SavedPromptOp),
    /// Read or change appearance
    #[command(subcommand)]
    Theme(ThemeOp),
    /// The settings page in the window
    #[command(subcommand)]
    Settings(SettingsOp),
    /// The application menu and the window
    #[command(subcommand)]
    Window(WindowOp),
    /// Plugin surfaces in the window
    #[command(subcommand)]
    Surface(SurfaceOp),
    /// Keyboard shortcuts: built-in ones and plugin commands
    #[command(subcommand)]
    Keymap(KeymapOp),
    /// Read or save a preference: confirm-archive, agent-integration, allow-native-subagents, default-acp-mode, notify, plugin-status, plugin-safe-mode, update-check, usage-limits, branch-prefix, font-ui, font-terminal, terminal-copy-on-select, terminal-links-browser, chat-links-browser, density, setup-guide, sidebar-order, sidebar-hide-empty-projects, sidebar-unread-first, sidebar-compact-rows, drawer-default-open, activity-strip-visible, delete-archived, delete-archived-days, terminal-font-size, review-viewed, rail-hidden, slot.threads, slot.review and slot.chat (set from the window or with kg plugin use), or one window's `<window>.left-sidebar`, `<window>.left-width`, `<window>.right-width`, `<window>.review-wrap` and `<window>.review-split`, where `<window>` is a window id such as main
    #[command(subcommand)]
    Preference(PreferenceOp),
    /// Agent rules: the global rules, or one project's, that a thread's program is told
    #[command(subcommand)]
    Instructions(InstructionsOp),
    /// Native window for QA and agents
    #[command(subcommand)]
    Ui(UiOp),
    /// System notifications
    #[command(subcommand)]
    Notify(NotifyOp),
    /// The Browser tab's page, driven by this thread
    #[command(subcommand)]
    Browser(BrowserOp),
    /// A thread environment's diff. Reads git and never writes the worktree.
    #[command(subcommand)]
    Diff(DiffOp),
    /// One file in the Preview tab, read-only
    #[command(subcommand)]
    Preview(PreviewOp),
    /// Write a local diagnostics file
    #[command(subcommand)]
    Diagnostics(DiagnosticsOp),
    /// Check for a newer kagan
    #[command(subcommand)]
    Update(crate::UpdateOp),
    /// Provider usage limits, read live from each signed-in provider when the `usage-limits` preference is on
    #[command(subcommand)]
    Usage(crate::UsageOp),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum OpResult {
    Text(String),
    /// A question's answer: the chosen option id, and the words it stands for (the label, or the
    /// text typed under Other). `cancel` is a question the person dismissed.
    Answered {
        option: String,
        text: String,
    },
    /// Serialized as `text` so `kg thread wait --json` keeps the key it printed before.
    #[serde(rename(serialize = "text", deserialize = "wait"))]
    Wait(WaitOutcome),
    Diagnostics {
        path: PathBuf,
    },
    /// A saved screenshot. `current` is false when the window had not drawn a new frame, so the
    /// image may show an earlier state.
    Capture {
        path: String,
        current: bool,
    },
    Warnings(Vec<String>),
    Skills {
        skills: Vec<Skill>,
        errors: Vec<String>,
    },
    Skill {
        skill: Skill,
        body: String,
        files: Vec<PathBuf>,
    },
    Files(Vec<PathBuf>),
    Plugins(Vec<Plugin>),
    PluginPreview(PluginPreview),
    PluginPreviews(Vec<PluginPreview>),
    /// The git plugins behind their ref, and one line for each plugin that could not be checked
    Outdated {
        plugins: Vec<OutdatedPlugin>,
        failed: Vec<String>,
    },
    /// The plugins `update --all` moved to a newer commit, and one line for each that failed
    Updated {
        updated: Vec<PluginId>,
        failed: Vec<String>,
        needs_approval: Vec<PluginId>,
    },
    PluginLogs(Vec<PluginLog>),
    PluginCommands(Vec<PluginCommand>),
    Indexes(Vec<String>),
    /// An index entry for a shared plugin, and the line a teammate runs
    Shared {
        entry: IndexEntry,
        install: String,
    },
    /// Index entries, and one line for each index that could not be read
    Listings {
        listings: Vec<Listing>,
        warnings: Vec<String>,
    },
    Logs {
        text: String,
        after: u64,
        reset: bool,
    },
    Status {
        thread_id: Option<ThreadId>,
        project_id: Option<ProjectId>,
        environment_id: Option<EnvironmentId>,
        cli: PathBuf,
        data_dir: PathBuf,
        warnings: Vec<String>,
    },
    Done,
    Cli {
        exit_code: i32,
        stdout: String,
        stderr: String,
    },
    Thread(Thread),
    Threads(Vec<Thread>),
    Queued(Vec<crate::QueuedMessage>),
    Automation(Automation),
    Automations(Vec<Automation>),
    Found(Vec<crate::Found>),
    Output(Option<String>),
    Screen(String),
    Metadata(Value),
    Events(Vec<Event>),
    Event(Option<Event>),
    Sidebar(Sidebar),
    SavedPrompt(SavedPrompt),
    SavedPrompts(Vec<SavedPrompt>),
    Project(Project),
    Projects(Vec<Project>),
    Programs(ProgramList),
    AcpCatalog(Vec<ProviderCatalog>),
    /// Names of environment variables; values are never returned
    Variables(Vec<String>),
    Environment(Environment),
    Branches(BranchList),
    Setup(Option<PinnedSetup>),
    Setting(Value),
    Tools {
        instructions: Option<String>,
        tools: Vec<AgentTool>,
    },
    ToolReply {
        text: String,
        is_error: bool,
    },
    Interactions(Vec<PendingInteraction>),
    Theme(ThemeSettings),
    Ui(UiSnapshot),
    Browser(BrowserView),
    BrowserTabs(Vec<BrowserTabView>),
    BrowserSnapshot(BrowserSnapshot),
    BrowserConsole(Vec<BrowserConsoleEntry>),
    BrowserEval(Value),
    /// The controls and text a web panel's page showed a surface snapshot.
    SurfaceSnapshot(BrowserSnapshot),
    Diff(crate::DiffList),
    DiffFile(crate::DiffFileView),
    DiffAnnotation(crate::DiffAnnotation),
    DiffAnnotations(Vec<crate::DiffAnnotation>),
    Preview(crate::PreviewFile),
    Commits(Vec<crate::DiffCommit>),
    Surfaces(Vec<SurfaceItem>),
    Terminals(Vec<ExtraTerminal>),
    Details(crate::ThreadDetails),
    Links(Vec<String>),
    Update(crate::UpdateStatus),
    Usage(crate::UsageView),
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OpError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Failed(String),
    #[error("{0}")]
    SetupChanged(String),
    #[error("{0}")]
    Changed(String),
    #[error("{0}")]
    Full(String),
    /// A keymap chord is already bound to the named action.
    #[error("the chord is already bound to {0}")]
    Conflict(String),
}

impl From<std::io::Error> for OpError {
    fn from(error: std::io::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

impl From<serde_json::Error> for OpError {
    fn from(error: serde_json::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum ErrorKind {
    NotFound,
    Invalid,
    Failed,
    SetupChanged,
    Changed,
    Full,
    Conflict,
}

#[derive(Serialize, Deserialize)]
struct ErrorBody<M> {
    kind: ErrorKind,
    message: M,
}

#[derive(Serialize, Deserialize)]
struct Wire<M> {
    error: ErrorBody<M>,
}

impl Serialize for OpError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (kind, message) = match self {
            Self::NotFound(message) => (ErrorKind::NotFound, message.as_str()),
            Self::Invalid(message) => (ErrorKind::Invalid, message.as_str()),
            Self::Failed(message) => (ErrorKind::Failed, message.as_str()),
            Self::SetupChanged(message) => (ErrorKind::SetupChanged, message.as_str()),
            Self::Changed(message) => (ErrorKind::Changed, message.as_str()),
            Self::Full(message) => (ErrorKind::Full, message.as_str()),
            Self::Conflict(message) => (ErrorKind::Conflict, message.as_str()),
        };
        Wire {
            error: ErrorBody { kind, message },
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for OpError {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Wire {
            error: ErrorBody { kind, message },
        } = Wire::<String>::deserialize(deserializer)?;
        Ok(match kind {
            ErrorKind::NotFound => Self::NotFound(message),
            ErrorKind::Invalid => Self::Invalid(message),
            ErrorKind::Failed => Self::Failed(message),
            ErrorKind::SetupChanged => Self::SetupChanged(message),
            ErrorKind::Changed => Self::Changed(message),
            ErrorKind::Full => Self::Full(message),
            ErrorKind::Conflict => Self::Conflict(message),
        })
    }
}

#[derive(Serialize)]
struct InvalidWire<'a> {
    error: InvalidBody<'a>,
}

#[derive(Serialize)]
struct InvalidBody<'a> {
    kind: &'static str,
    message: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'a str>,
}

#[must_use]
pub fn invalid_json(message: &str, hint: &str) -> String {
    let hint = (!hint.is_empty()).then_some(hint);
    serde_json::to_string(&InvalidWire {
        error: InvalidBody {
            kind: "invalid",
            message,
            hint,
        },
    })
    .unwrap_or_else(|_| {
        "{\"error\":{\"kind\":\"invalid\",\"message\":\"could not format the error\"}}".to_owned()
    })
}

fn json(text: String) -> Value {
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}
