use clap::ValueEnum;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Link {
    /// A pty: the program draws its own screen.
    #[default]
    Terminal,
    /// The agent protocol on the program's stdin and stdout; the center shows the transcript.
    Acp,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Visibility {
    #[default]
    Visible,
    Hidden,
}

/// What a person has asked for, for every thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum NotifyLevel {
    /// A turn ended, a question or approval waits, or a program failed or exited
    #[default]
    All,
    /// Only a question or approval that waits for the person
    Asks,
    Off,
}

/// One thread's own level. `Default` follows the global level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum ThreadNotify {
    #[default]
    Default,
    All,
    Asks,
    Muted,
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum DiffScope {
    Uncommitted,
    Branch,
    Commit,
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum DiffSide {
    Old,
    #[default]
    New,
}

/// How an agent annotation is styled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum AnnotationKind {
    #[default]
    Note,
    Warn,
    Issue,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Appearance {
    Light,
    Dark,
    /// Follow the operating system's light or dark mode
    #[default]
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum GuideChapter {
    Threads,
    Projects,
    Environments,
    Plugins,
    Skills,
    Ui,
    Customize,
    Json,
}

/// The starting text of a new skill.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum SkillTemplate {
    /// A placeholder to fill in
    #[default]
    Blank,
    /// Review a pull request
    ReviewPr,
    /// Write release notes
    ReleaseNotes,
    /// Debug a failing test
    DebugTest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Order {
    Asc,
    Desc,
}

/// How a terminal selection starts. `Extend` moves the end of the selection already there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum SelectMode {
    Simple,
    Word,
    Line,
    Block,
    Extend,
}

/// Where on a drop target `kg ui drag` lets go, as a plugin's drop handler reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum DropSide {
    Top,
    #[default]
    Middle,
    Bottom,
}

/// Whether a plugin's rail icons are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum RailAction {
    Hide,
    Show,
}

/// Which machine the window is on. `secondary` stays the command key on macOS and becomes Ctrl+Shift
/// elsewhere; `primary` becomes Ctrl there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum KeyPlatform {
    Mac,
    Windows,
    Linux,
}

clap_enum! {
    /// Where a saved binding applies. The window is the parent of every surface, so its bindings can
    /// fire while a deeper context holds the keyboard.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
    pub enum KeyContext => kg_domain::KeyContext {
        Window;
        /// Reserved: the terminal program owns these keys.
        Terminal;
        Review;
        ReviewTree;
        Chat;
        Sidebar;
        Settings;
        Picker;
        Start;
        Pages;
        SavedPrompts;
    }
}

forward_units! {
    Link => kg_domain::Link { Terminal, Acp }
    Visibility => kg_domain::Visibility { Visible, Hidden }
    NotifyLevel => kg_domain::NotifyLevel { All, Asks, Off }
    ThreadNotify => kg_domain::ThreadNotify { Default, All, Asks, Muted }
    DiffScope => kg_domain::DiffScope { Uncommitted, Branch, Commit }
    DiffSide => kg_domain::DiffSide { Old, New }
    AnnotationKind => kg_domain::AnnotationKind { Note, Warn, Issue }
    Appearance => kg_domain::Appearance { Light, Dark, System }
    GuideChapter => kg_domain::GuideChapter {
        Threads, Projects, Environments, Plugins, Skills, Ui, Customize, Json
    }
    SkillTemplate => kg_domain::SkillTemplate { Blank, ReviewPr, ReleaseNotes, DebugTest }
    Order => kg_domain::Order { Asc, Desc }
    SelectMode => kg_domain::SelectMode { Simple, Word, Line, Block, Extend }
    DropSide => kg_domain::DropSide { Top, Middle, Bottom }
    RailAction => kg_domain::RailAction { Hide, Show }
    KeyPlatform => kg_domain::KeyPlatform { Mac, Windows, Linux }
}
