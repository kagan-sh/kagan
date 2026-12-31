mod automation;
mod browser;
mod config;
mod diagnostics;
mod diff;
mod env;
mod environment;
mod error;
mod guide;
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
mod surface;
mod terminal;
mod text;
mod theme;
mod thread;
mod turn;
mod ui;
mod window;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    AgentTool, Environment, EnvironmentId, Event, IndexEntry, PendingInteraction, Plugin,
    PluginCommand, PluginId, PluginLog, PreviewImageFormat, PreviewOp, ProgramList, Project,
    ProjectId, ProviderCatalog, SavedPrompt, Sidebar, Thread, ThreadId,
};

pub use automation::{
    Automation, AutomationOp, AutomationRun, AutomationTime, Clock, FAILED_RUNS_LIMIT,
    INTERVAL_MAX, RunKind, TimeFlags,
};
pub use browser::{
    BrowserConsoleEntry, BrowserControl, BrowserOp, BrowserSnapshot, BrowserTabView, BrowserView,
    PageAction,
};
pub use config::ConfigOp;
pub use diagnostics::DiagnosticsOp;
pub use diff::{DiffOp, DiffQuery};
pub use env::EnvOp;
pub use environment::{
    BranchList, EnvironmentOp, EnvironmentSpec, FOLDER_IN_USE, PinnedSetup, ProjectBranch,
    SetupConsent, SetupFile,
};
pub use error::{OpError, invalid_json};
pub use guide::GuideChapter;
pub use instructions::{INSTRUCTIONS_MAX, InstructionsOp};
pub use keymap::{KEYMAP_VERSION, KeyContext, KeyPlatform, Keymap, KeymapOp, PluginKeymap};
pub use notify::NotifyOp;
#[cfg(unix)]
pub use plugin::SOCKET_PATH_MAX;
pub use plugin::{OutdatedPlugin, PluginOp, RailAction, UpdateTarget};
pub use preference::PreferenceOp;
pub use program::ProgramOp;
pub use project::ProjectOp;
pub use saved_prompt::SavedPromptOp;
pub use section::SectionOp;
pub use settings::SettingsOp;
pub use skill::{Skill, SkillOp, SkillSource, SkillTemplate};
pub use surface::{SurfaceAct, SurfaceItem, SurfaceOp, SurfacePlacement};
pub use terminal::{
    ExtraTerminal, SCREEN_MAX_BYTES, SelectMode, TERMINAL_COLS, TERMINAL_ROWS, TerminalOp,
};
pub use text::TEXT_MAX;
pub use theme::{
    Appearance, DEFAULT_THEME, ThemeOp, ThemeSettings, valid_theme_choice, valid_theme_id,
};
pub use thread::{
    EVENTS_PAGE, EVENTS_PAGE_MAX, MAX_THREAD_HIERARCHY_DEPTH, Metadata, OptionChoice, Order, Run,
    SEARCH_DEFAULT, SEARCH_LIMIT, SEARCH_TEXT_MAX, ThreadOp, WaitOutcome, branch_slug,
    valid_branch,
};
pub use turn::TurnOp;
pub use ui::{
    DropSide, UI_PERSON_ONLY, UI_RESIZE_VISIBLE, UI_SCREENSHOT_UNAVAILABLE, UI_UNAVAILABLE,
    UiBounds, UiElement, UiOp, UiSnapshot,
};
pub use window::WindowOp;

mod encoded_bytes {
    use serde::Deserialize as _;
    use serde::Deserializer;
    use serde::Serializer;

    pub(super) fn serialize<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&crate::base64::encode(bytes))
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        crate::base64::decode(&text).map_err(serde::de::Error::custom)
    }
}

impl Op {
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        match self {
            Op::Thread(op) => matches!(
                op,
                ThreadOp::Get { .. }
                    | ThreadOp::List { .. }
                    | ThreadOp::Screen { .. }
                    | ThreadOp::Details { .. }
                    | ThreadOp::Links { .. }
                    | ThreadOp::Queue { .. }
                    | ThreadOp::Events { .. }
                    | ThreadOp::Tools { .. }
                    | ThreadOp::Files { .. }
                    | ThreadOp::Interactions { .. }
                    | ThreadOp::Search { .. }
                    | ThreadOp::Terminal(TerminalOp::List { .. })
            ),
            Op::Status { .. }
            | Op::Guide { .. }
            | Op::Sidebar
            | Op::Project(ProjectOp::List | ProjectOp::Get { .. })
            | Op::Program(
                ProgramOp::Discover { .. } | ProgramOp::AcpCatalog | ProgramOp::List { .. },
            )
            | Op::Environment(EnvironmentOp::Get { .. } | EnvironmentOp::Branches { .. })
            | Op::Env(EnvOp::List { .. })
            | Op::Automation(AutomationOp::List { .. })
            | Op::Plugin(PluginOp::Logs { .. } | PluginOp::List | PluginOp::Outdated)
            | Op::Theme(ThemeOp::Get)
            | Op::Preference(PreferenceOp::Get { .. })
            | Op::Instructions(InstructionsOp::Get { .. })
            | Op::Keymap(
                KeymapOp::Get | KeymapOp::Export { path: None } | KeymapOp::Check { .. },
            )
            | Op::Surface(SurfaceOp::List | SurfaceOp::Snapshot { .. })
            | Op::Skill(SkillOp::List { .. } | SkillOp::Show { .. } | SkillOp::Files { .. })
            | Op::Browser(
                BrowserOp::Status { .. }
                | BrowserOp::Snapshot { .. }
                | BrowserOp::Console { clear: false, .. }
                | BrowserOp::Tabs { .. },
            )
            | Op::Diff(
                DiffOp::List { .. }
                | DiffOp::Show { .. }
                | DiffOp::Commits { .. }
                | DiffOp::Annotations { .. },
            )
            | Op::Preview(crate::PreviewOp::Show { .. } | crate::PreviewOp::Image { .. }) => true,
            Op::Open
            | Op::Skill(_)
            | Op::Automation(_)
            | Op::Project(_)
            | Op::Program(_)
            | Op::Environment(_)
            | Op::Env(_)
            | Op::Plugin(_)
            | Op::Section(_)
            | Op::SavedPrompt(_)
            | Op::Theme(_)
            | Op::Settings(_)
            | Op::Window(_)
            | Op::Surface(_)
            | Op::Keymap(_)
            | Op::Preference(_)
            | Op::Instructions(_)
            | Op::Ui(_)
            | Op::Notify(_)
            | Op::Browser(_)
            | Op::Diff(_)
            | Op::Diagnostics(_)
            | Op::Update(_) => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Op {
    Status {
        thread_id: Option<ThreadId>,
        project_id: Option<ProjectId>,
        environment_id: Option<EnvironmentId>,
    },
    Guide {
        chapter: Option<GuideChapter>,
    },
    Skill(SkillOp),
    Open,
    Thread(ThreadOp),
    Automation(AutomationOp),
    Project(ProjectOp),
    Program(ProgramOp),
    Environment(EnvironmentOp),
    Env(EnvOp),
    Plugin(PluginOp),
    Sidebar,
    Section(SectionOp),
    SavedPrompt(SavedPromptOp),
    Theme(ThemeOp),
    Settings(SettingsOp),
    Window(WindowOp),
    Surface(SurfaceOp),
    Keymap(KeymapOp),
    Preference(PreferenceOp),
    Instructions(InstructionsOp),
    Ui(UiOp),
    Notify(NotifyOp),
    Browser(BrowserOp),
    Diff(DiffOp),
    Preview(PreviewOp),
    Diagnostics(DiagnosticsOp),
    Update(crate::UpdateOp),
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
    Wait(WaitOutcome),
    SendIfIdle {
        sent: bool,
        queued: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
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
        text: String,
    },
    Files(Vec<PathBuf>),
    Plugins(Vec<Plugin>),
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
    /// An index entry for a shared plugin, and the line a teammate runs
    Shared {
        entry: IndexEntry,
        install: String,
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
    PreviewImage {
        format: PreviewImageFormat,
        #[serde(with = "encoded_bytes")]
        bytes: Vec<u8>,
    },
    Commits(Vec<crate::DiffCommit>),
    Surfaces(Vec<SurfaceItem>),
    Terminals(Vec<ExtraTerminal>),
    Details(crate::ThreadDetails),
    Links(Vec<String>),
    Update(crate::UpdateStatus),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread_id() -> ThreadId {
        ThreadId("thr_1".into())
    }

    #[test]
    fn is_read_only_rejects_writes_hidden_behind_reads() {
        assert!(
            !Op::Plugin(PluginOp::Types {
                path: PathBuf::from("kagan.d.ts")
            })
            .is_read_only()
        );
        assert!(!Op::Surface(SurfaceOp::Threads).is_read_only());
        assert!(
            !Op::Browser(BrowserOp::Console {
                clear: true,
                tab: None,
                thread_id: thread_id(),
            })
            .is_read_only()
        );
        assert!(!Op::Theme(ThemeOp::Folder).is_read_only());
    }

    #[test]
    fn is_read_only_accepts_read_only_browser_console() {
        assert!(
            Op::Browser(BrowserOp::Console {
                clear: false,
                tab: None,
                thread_id: thread_id(),
            })
            .is_read_only()
        );
    }
}
