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

/// Where a saved binding applies. The window is the parent of every surface, so its bindings can
/// fire while a deeper context holds the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum KeyContext {
    Window,
    /// Reserved: the terminal program owns these keys.
    Terminal,
    Review,
    ReviewTree,
    Chat,
    Sidebar,
    Settings,
    Picker,
    Start,
    Pages,
    SavedPrompts,
}

impl From<Link> for kg_domain::Link {
    fn from(value: Link) -> Self {
        match value {
            Link::Terminal => Self::Terminal,
            Link::Acp => Self::Acp,
        }
    }
}

impl From<Visibility> for kg_domain::Visibility {
    fn from(value: Visibility) -> Self {
        match value {
            Visibility::Visible => Self::Visible,
            Visibility::Hidden => Self::Hidden,
        }
    }
}

impl From<NotifyLevel> for kg_domain::NotifyLevel {
    fn from(value: NotifyLevel) -> Self {
        match value {
            NotifyLevel::All => Self::All,
            NotifyLevel::Asks => Self::Asks,
            NotifyLevel::Off => Self::Off,
        }
    }
}

impl From<ThreadNotify> for kg_domain::ThreadNotify {
    fn from(value: ThreadNotify) -> Self {
        match value {
            ThreadNotify::Default => Self::Default,
            ThreadNotify::All => Self::All,
            ThreadNotify::Asks => Self::Asks,
            ThreadNotify::Muted => Self::Muted,
        }
    }
}

impl From<DiffScope> for kg_domain::DiffScope {
    fn from(value: DiffScope) -> Self {
        match value {
            DiffScope::Uncommitted => Self::Uncommitted,
            DiffScope::Branch => Self::Branch,
            DiffScope::Commit => Self::Commit,
        }
    }
}

impl From<DiffSide> for kg_domain::DiffSide {
    fn from(value: DiffSide) -> Self {
        match value {
            DiffSide::Old => Self::Old,
            DiffSide::New => Self::New,
        }
    }
}

impl From<AnnotationKind> for kg_domain::AnnotationKind {
    fn from(value: AnnotationKind) -> Self {
        match value {
            AnnotationKind::Note => Self::Note,
            AnnotationKind::Warn => Self::Warn,
            AnnotationKind::Issue => Self::Issue,
        }
    }
}

impl From<Appearance> for kg_domain::Appearance {
    fn from(value: Appearance) -> Self {
        match value {
            Appearance::Light => Self::Light,
            Appearance::Dark => Self::Dark,
            Appearance::System => Self::System,
        }
    }
}

impl From<GuideChapter> for kg_domain::GuideChapter {
    fn from(value: GuideChapter) -> Self {
        match value {
            GuideChapter::Threads => Self::Threads,
            GuideChapter::Projects => Self::Projects,
            GuideChapter::Environments => Self::Environments,
            GuideChapter::Plugins => Self::Plugins,
            GuideChapter::Skills => Self::Skills,
            GuideChapter::Ui => Self::Ui,
            GuideChapter::Customize => Self::Customize,
            GuideChapter::Json => Self::Json,
        }
    }
}

impl From<SkillTemplate> for kg_domain::SkillTemplate {
    fn from(value: SkillTemplate) -> Self {
        match value {
            SkillTemplate::Blank => Self::Blank,
            SkillTemplate::ReviewPr => Self::ReviewPr,
            SkillTemplate::ReleaseNotes => Self::ReleaseNotes,
            SkillTemplate::DebugTest => Self::DebugTest,
        }
    }
}

impl From<Order> for kg_domain::Order {
    fn from(value: Order) -> Self {
        match value {
            Order::Asc => Self::Asc,
            Order::Desc => Self::Desc,
        }
    }
}

impl From<SelectMode> for kg_domain::SelectMode {
    fn from(value: SelectMode) -> Self {
        match value {
            SelectMode::Simple => Self::Simple,
            SelectMode::Word => Self::Word,
            SelectMode::Line => Self::Line,
            SelectMode::Block => Self::Block,
            SelectMode::Extend => Self::Extend,
        }
    }
}

impl From<DropSide> for kg_domain::DropSide {
    fn from(value: DropSide) -> Self {
        match value {
            DropSide::Top => Self::Top,
            DropSide::Middle => Self::Middle,
            DropSide::Bottom => Self::Bottom,
        }
    }
}

impl From<RailAction> for kg_domain::RailAction {
    fn from(value: RailAction) -> Self {
        match value {
            RailAction::Hide => Self::Hide,
            RailAction::Show => Self::Show,
        }
    }
}

impl From<KeyPlatform> for kg_domain::KeyPlatform {
    fn from(value: KeyPlatform) -> Self {
        match value {
            KeyPlatform::Mac => Self::Mac,
            KeyPlatform::Windows => Self::Windows,
            KeyPlatform::Linux => Self::Linux,
        }
    }
}

impl From<KeyContext> for kg_domain::KeyContext {
    fn from(value: KeyContext) -> Self {
        match value {
            KeyContext::Window => Self::Window,
            KeyContext::Terminal => Self::Terminal,
            KeyContext::Review => Self::Review,
            KeyContext::ReviewTree => Self::ReviewTree,
            KeyContext::Chat => Self::Chat,
            KeyContext::Sidebar => Self::Sidebar,
            KeyContext::Settings => Self::Settings,
            KeyContext::Picker => Self::Picker,
            KeyContext::Start => Self::Start,
            KeyContext::Pages => Self::Pages,
            KeyContext::SavedPrompts => Self::SavedPrompts,
        }
    }
}
