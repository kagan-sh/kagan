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

#[macro_use]
mod convert;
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

forward_enum! {
    Op => kg_domain::Op {
        Status { thread_id, project_id, environment_id };
        Guide { chapter: map };
        Skill(v: into);
        Open;
        Thread(v: into);
        Automation(v: into);
        Project(v: into);
        Program(v: into);
        Environment(v: into);
        Env(v: into);
        Plugin(v: into);
        Sidebar;
        Section(v: into);
        SavedPrompt(v: into);
        Theme(v: into);
        Settings(v: into);
        Window(v: into);
        Surface(v: into);
        Keymap(v: into);
        Preference(v: into);
        Instructions(v: into);
        Ui(v: into);
        Notify(v: into);
        Browser(v: into);
        Diff(v: into);
        Preview(v: into);
        Diagnostics(v: into);
        Update(v: into);
    }
}
