use self::automation::AutomationOp;
use self::browser::BrowserOp;
use self::commands::{
    DiagnosticsOp, EnvOp, EnvironmentOp, InstructionsOp, KeymapOp, NotifyOp, PluginOp,
    PreferenceOp, ProgramOp, ProjectOp, SavedPromptOp, SectionOp, SettingsOp, SkillOp, SurfaceOp,
    ThemeOp, UpdateOp, WindowOp,
};
use self::diff::{DiffOp, PreviewOp};
use self::thread::ThreadOp;
use self::ui::UiOp;
use self::value::GuideChapter;
use clap::Subcommand;
use kg_domain::{EnvironmentId, ProjectId, ThreadId};

mod automation;
mod browser;
mod commands;
mod diff;
mod parse;
mod thread;
mod ui;
mod value;

pub(crate) use thread::{OWN_THREAD, with_parent_clear, with_self};
#[derive(Clone, Debug, PartialEq, Subcommand)]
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
    /// Read or save a preference: confirm-archive, agent-integration, allow-native-subagents, default-acp-mode, notify, plugin-status, plugin-safe-mode, update-check, branch-prefix, font-ui, font-terminal, terminal-copy-on-select, terminal-links-browser, chat-links-browser, density, setup-guide, sidebar-order, sidebar-hide-empty-projects, sidebar-unread-first, sidebar-compact-rows, drawer-default-open, activity-strip-visible, delete-archived, delete-archived-days, terminal-font-size, review-viewed, rail-hidden, or one window's `<window>.left-sidebar`, `<window>.left-width`, `<window>.right-width`, `<window>.review-wrap` and `<window>.review-split`, where `<window>` is a window id such as main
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
    Update(UpdateOp),
}

impl From<Op> for kg_domain::Op {
    fn from(value: Op) -> Self {
        match value {
            Op::Status {
                thread_id,
                project_id,
                environment_id,
            } => Self::Status {
                thread_id,
                project_id,
                environment_id,
            },
            Op::Guide { chapter } => Self::Guide {
                chapter: chapter.map(Into::into),
            },
            Op::Skill(v) => Self::Skill(v.into()),
            Op::Open => Self::Open,
            Op::Thread(v) => Self::Thread(v.into()),
            Op::Automation(v) => Self::Automation(v.into()),
            Op::Project(v) => Self::Project(v.into()),
            Op::Program(v) => Self::Program(v.into()),
            Op::Environment(v) => Self::Environment(v.into()),
            Op::Env(v) => Self::Env(v.into()),
            Op::Plugin(v) => Self::Plugin(v.into()),
            Op::Sidebar => Self::Sidebar,
            Op::Section(v) => Self::Section(v.into()),
            Op::SavedPrompt(v) => Self::SavedPrompt(v.into()),
            Op::Theme(v) => Self::Theme(v.into()),
            Op::Settings(v) => Self::Settings(v.into()),
            Op::Window(v) => Self::Window(v.into()),
            Op::Surface(v) => Self::Surface(v.into()),
            Op::Keymap(v) => Self::Keymap(v.into()),
            Op::Preference(v) => Self::Preference(v.into()),
            Op::Instructions(v) => Self::Instructions(v.into()),
            Op::Ui(v) => Self::Ui(v.into()),
            Op::Notify(v) => Self::Notify(v.into()),
            Op::Browser(v) => Self::Browser(v.into()),
            Op::Diff(v) => Self::Diff(v.into()),
            Op::Preview(v) => Self::Preview(v.into()),
            Op::Diagnostics(v) => Self::Diagnostics(v.into()),
            Op::Update(v) => Self::Update(v.into()),
        }
    }
}
