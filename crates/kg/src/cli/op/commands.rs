use super::parse::{json, theme_choice, theme_id};
use super::value::{Appearance, KeyContext, KeyPlatform, RailAction, SkillTemplate};
use clap::Subcommand;
use clap::builder::{StringValueParser, TypedValueParser};
use kg_domain::{EnvironmentId, PluginId, ProjectId, SavedPromptId, SectionId, ThreadId};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, PartialEq, Subcommand)]
pub enum ConfigOp {
    /// Read a setting
    Get { key: String },
    /// Change a setting
    Set {
        key: String,
        /// Omit it to type it at a prompt that does not show it, or to pipe it on stdin. Do that for a secret, so it stays out of your shell history
        #[arg(allow_negative_numbers = true, value_parser = StringValueParser::new().map(json))]
        value: Option<Value>,
    },
    /// Forget a secret, or clear a project setting
    Clear { key: String },
}

impl std::fmt::Debug for self::ConfigOp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (name, key, value) = match self {
            Self::Get { key } => ("Get", key, None),
            Self::Set { key, value } => ("Set", key, Some(value)),
            Self::Clear { key } => ("Clear", key, None),
        };
        let mut out = f.debug_struct(name);
        out.field("key", key);
        if let Some(value) = value {
            out.field("value", &value.as_ref().map(|_| "<hidden>"));
        }
        out.finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Subcommand)]
pub enum DiagnosticsOp {
    /// Write a local diagnostics file. Refuses to replace an existing file.
    Export {
        /// File to write. The parent folder must exist. Omit to write under the data directory.
        #[arg(long)]
        path: Option<PathBuf>,
    },
}

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum EnvOp {
    /// Names of the variables every program gets, or of a project's with --project. Values are never shown
    List {
        #[arg(long = "project")]
        project_id: Option<ProjectId>,
    },
    /// Set a variable. The value comes from stdin, or from a prompt that does not show it
    Set {
        name: String,
        #[arg(long = "project")]
        project_id: Option<ProjectId>,
        #[arg(skip)]
        value: Option<String>,
        /// Set by a thread's own environment; a thread may not change variables
        #[arg(long, env = "KG_THREAD_ID", hide = true)]
        thread_id: Option<ThreadId>,
    },
    /// Remove a variable
    Remove {
        name: String,
        #[arg(long = "project")]
        project_id: Option<ProjectId>,
        #[arg(long, env = "KG_THREAD_ID", hide = true)]
        thread_id: Option<ThreadId>,
    },
}

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum EnvironmentOp {
    /// Show an environment
    Get {
        #[arg(env = "KG_ENVIRONMENT_ID")]
        id: EnvironmentId,
    },
    /// Recreate a thread's environment
    Restore {
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Local branches of a project
    Branches {
        #[arg(env = "KG_PROJECT_ID")]
        project_id: ProjectId,
    },
    /// The setup script a worktree from this revision of a project would run
    Setup {
        #[arg(env = "KG_PROJECT_ID")]
        project_id: ProjectId,
        rev: String,
    },
    /// Which branch change counts compare against
    SetBase {
        #[arg(env = "KG_ENVIRONMENT_ID")]
        id: EnvironmentId,
        base: String,
    },
    /// Remove a worktree again after git refused because of files it would keep
    Remove {
        #[arg(env = "KG_ENVIRONMENT_ID")]
        id: EnvironmentId,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Subcommand)]
pub enum InstructionsOp {
    /// Show the agent rules: global, or one project's with --project
    Get {
        /// Project whose rules to show
        #[arg(long)]
        project: Option<ProjectId>,
    },
    /// Replace the agent rules. Give the text, or --file (`-` for stdin)
    Set {
        /// The rules text. Omit it when `--file` is set
        #[arg(required_unless_present = "file", conflicts_with = "file")]
        text: Option<String>,
        /// Read the rules from this path, or `-` for stdin
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
        /// Project whose rules to replace
        #[arg(long)]
        project: Option<ProjectId>,
        /// The text the editor last read. The write is refused when the file holds other text now.
        /// Only the window sets it.
        #[arg(skip)]
        expected: Option<String>,
    },
    /// Remove the agent rules
    Clear {
        /// Project whose rules to remove
        #[arg(long)]
        project: Option<ProjectId>,
        /// The text the editor last read. The removal is refused when the file holds other text now.
        /// Only the window sets it.
        #[arg(skip)]
        expected: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Subcommand)]
pub enum KeymapOp {
    /// Saved shortcut overrides in each context, and the key of each enabled plugin's commands
    Get,
    /// Write the keymap file to this path, or print it
    Export {
        /// File to write; omit to print the keymap
        path: Option<PathBuf>,
    },
    /// Replace every saved shortcut from a keymap file, after showing what changes
    Import {
        /// File to read, or `-` for stdin
        file: Option<PathBuf>,
        /// Save even when the file takes a key another shortcut holds
        #[arg(long)]
        force: bool,
    },
    /// Report every pair of built-in and fixed shortcuts whose keys overlap, and exit non-zero when one does
    Check {
        /// Machine whose keys to check; defaults to this one
        #[arg(long)]
        platform: Option<KeyPlatform>,
    },
    /// Rebind a shortcut, or reset it
    Set {
        /// Action name, such as `ToggleSidebar`, or `<plugin-id>:<command>` for a plugin's command
        action: String,
        /// Chord to record. Empty with `--reset`.
        #[arg(
            required_unless_present = "reset",
            hide_default_value = true,
            default_value = ""
        )]
        key: String,
        /// Drop the saved chord and use the default key
        #[arg(long)]
        reset: bool,
        /// Give the key to this action even when another shortcut holds it
        #[arg(long)]
        replace: bool,
    },
    /// Leave a shortcut with no key, until it is set or reset
    Remove {
        /// `<plugin-id>:<command>`
        action: String,
    },
    /// Drop every saved shortcut, or one context's
    Reset {
        /// Context to clear, such as `review`; omit for every context
        context: Option<KeyContext>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Subcommand)]
pub enum NotifyOp {
    /// Send one test system notification. It is sent even when notifications are off
    Test,
}

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum PluginOp {
    /// Stop the plugin install that is running
    CancelInstall,
    /// Open the ask for a new plugin
    Start,
    /// Run a command a plugin declares under `cli`
    #[command(skip)]
    Cli {
        name: String,
        command: String,
        argv: Vec<String>,
        cwd: PathBuf,
        thread_id: Option<ThreadId>,
        project_id: Option<ProjectId>,
    },
    /// Run one of a plugin's declared commands
    Command {
        id: PluginId,
        command: String,
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: Option<ThreadId>,
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
    },
    /// Scaffold a plugin
    New {
        #[arg(help = "Plugin name; for example: kg plugin new hello")]
        name: String,
        #[arg(long)]
        dir: Option<PathBuf>,
    },
    /// Check a plugin without running it
    Check {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Check a committed, pushed plugin and print its index entry and install line
    Share {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Reload installed code, asking a person about new powers
    Reload {
        id: PluginId,
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: Option<ThreadId>,
    },
    /// Watch an installed local plugin and reload on changes
    Dev {
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: Option<ThreadId>,
    },
    /// Read plugin logs
    Logs {
        id: PluginId,
        #[arg(long)]
        follow: bool,
        #[arg(long, hide = true)]
        after: Option<u64>,
    },
    /// Write declarations for this version
    Types {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Installed plugins
    List,
    /// Remove an installed plugin
    Remove {
        id: PluginId,
        /// The thread where a person approves this removal
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: Option<ThreadId>,
    },
    /// Install from `git:<url>@<ref>` or a local folder
    Install {
        source: String,
        #[arg(long)]
        plugin: Option<String>,
        /// The thread where a person approves the plugin's powers
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: Option<ThreadId>,
    },
    /// Update to the latest commit: one plugin, or every git plugin with --all
    Update {
        #[command(flatten)]
        target: UpdateTarget,
        /// The thread where a person approves new powers
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: Option<ThreadId>,
    },
    /// Git plugins whose pinned ref now names a newer commit
    Outdated,
    /// Enable a plugin
    Enable { id: PluginId },
    /// Disable a plugin
    Disable { id: PluginId },
    /// Hide a plugin's doors from the shelf, or show them again. The plugin keeps working.
    Rail {
        /// The plugin id, then hide or show
        id: PluginId,
        #[arg(value_enum)]
        action: RailAction,
    },
    /// Read or change a plugin setting
    Config {
        id: PluginId,
        #[command(subcommand)]
        op: ConfigOp,
        /// The thread where a person approves a folder setting
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: Option<ThreadId>,
    },
}

/// What an update covers: one plugin, or every git plugin that can move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateTarget {
    One(PluginId),
    All,
}

impl clap::Args for UpdateTarget {
    fn augment_args(cmd: clap::Command) -> clap::Command {
        cmd.arg(
            clap::Arg::new("plugin")
                .help("The plugin to update")
                .value_name("ID")
                .value_parser(clap::value_parser!(PluginId))
                .required_unless_present("all")
                .conflicts_with("all"),
        )
        .arg(
            clap::Arg::new("all")
                .help("Update every git plugin that has a newer commit")
                .long("all")
                .action(clap::ArgAction::SetTrue)
                .conflicts_with("plugin"),
        )
    }

    fn augment_args_for_update(cmd: clap::Command) -> clap::Command {
        Self::augment_args(cmd)
    }
}

impl clap::FromArgMatches for UpdateTarget {
    fn from_arg_matches(matches: &clap::ArgMatches) -> Result<Self, clap::Error> {
        if matches.get_flag("all") {
            return Ok(Self::All);
        }
        matches
            .get_one::<PluginId>("plugin")
            .cloned()
            .map(Self::One)
            .ok_or_else(|| {
                clap::Error::raw(
                    clap::error::ErrorKind::MissingRequiredArgument,
                    "give a plugin id, or --all",
                )
            })
    }

    fn update_from_arg_matches(&mut self, matches: &clap::ArgMatches) -> Result<(), clap::Error> {
        *self = Self::from_arg_matches(matches)?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum PreferenceOp {
    /// Read a preference
    Get { key: String },
    /// Save a preference
    Set {
        key: String,
        #[arg(value_parser = StringValueParser::new().map(json))]
        value: Value,
    },
}

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum ProgramOp {
    #[command(skip)]
    Discover { project_id: Option<ProjectId> },
    #[command(skip)]
    AcpCatalog,
    /// Programs found on the PATH, the shell, and the saved programs. The default is the project's program when it is installed, else the first installed known agent
    List {
        #[arg(long = "project")]
        project_id: Option<ProjectId>,
    },
    /// Save a program line under a name. A name already saved takes the new line, ACP flag, and icon, and keeps its pin
    Save {
        name: String,
        line: String,
        #[arg(
            long,
            help = "Treat this saved program line as a direct ACP stdio command"
        )]
        acp: bool,
        #[arg(long, help = "Local SVG icon file (at most 64 KiB)")]
        icon: Option<PathBuf>,
    },
    /// Give a saved program another name
    Rename { name: String, to: String },
    /// Delete a saved program after the person approves it in kagan. The project and threads that used its line keep the line
    Remove { name: String },
    /// Pin or unpin a saved program. Pinned ones are listed first among the saved programs
    Pin {
        name: String,
        /// true to pin, false to unpin
        #[arg(action = clap::ArgAction::Set)]
        pinned: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum ProjectOp {
    /// List projects
    List,
    /// Show a project
    Get {
        #[arg(env = "KG_PROJECT_ID")]
        id: ProjectId,
    },
    /// Add a project for a folder
    Add { path: PathBuf },
    /// Remove a project and its threads
    Remove {
        /// Project to remove
        id: ProjectId,
    },
    /// Set the program a new thread in a project starts with; omit the program to clear it
    SetProgram {
        id: ProjectId,
        /// The command line, as `kg program list` shows it
        program: Option<String>,
    },
    /// Move a project in the sidebar
    Reorder {
        id: ProjectId,
        /// Place before this project; omit to move to the end, still above Personal
        #[arg(long)]
        before: Option<ProjectId>,
    },
}

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum SavedPromptOp {
    /// Save text the person can send later. Give the text, or --file (`-` for stdin)
    Add {
        title: String,
        /// The text to save. Omit it when `--file` is set
        #[arg(required_unless_present = "file", conflicts_with = "file")]
        body: Option<String>,
        /// Read the text from this path, or `-` for stdin
        #[arg(long, value_name = "PATH")]
        file: Option<PathBuf>,
    },
    /// Change a saved prompt's title and text. Its star stays
    Edit {
        id: SavedPromptId,
        title: String,
        body: String,
    },
    /// Saved prompts whose title or body contains this text. An empty search lists them all
    Search {
        #[arg(default_value = "")]
        text: String,
    },
    /// Star or unstar a saved prompt
    Star {
        id: SavedPromptId,
        #[arg(action = clap::ArgAction::Set)]
        starred: bool,
    },
    /// Delete a saved prompt after the person approves it in kagan
    Delete { id: SavedPromptId },
    /// Send a saved prompt to a thread
    Send {
        id: SavedPromptId,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
}

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum SectionOp {
    /// Create a section, and file a thread under it
    Create {
        name: String,
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: Option<ThreadId>,
    },
    /// Rename a section
    Rename { id: SectionId, name: String },
    /// Remove a section. Threads in it stay, unfiled.
    Delete { id: SectionId },
    /// File a thread under a section. Omit the section to clear it.
    File {
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: ThreadId,
        #[arg(long)]
        section_id: Option<SectionId>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Subcommand)]
pub enum SettingsOp {
    /// Show the settings page, opening the window if it is closed
    Open,
    /// Show the plugin management section
    Plugins,
    /// Show a project's page: its environment variables, default program, and agent rules
    Project { id: ProjectId },
}

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum SkillOp {
    /// Show the skills page, opening the window if it is closed
    Open,
    /// Show the skills page with the New skill box open
    Start,
    /// List skills
    List {
        /// Project whose skills to include
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
    },
    /// Show one skill
    Show {
        /// Skill name
        name: String,
        /// Project whose skills to include
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
    },
    /// List a skill's files
    Files {
        /// Skill name
        name: String,
        /// Project whose skills to include
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
    },
    /// Create a skill
    New {
        /// Skill name, lowercase and hyphenated
        name: String,
        /// Create it in the project folder instead of the user folder
        #[arg(long)]
        project: bool,
        /// What the new SKILL.md starts with
        #[arg(long, value_enum, default_value_t = SkillTemplate::Blank)]
        template: SkillTemplate,
        /// Project whose skills to include
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
    },
    /// Add a skill from a folder
    Add {
        /// Folder to read the skill from
        path: PathBuf,
        /// Add it to the project folder instead of the user folder
        #[arg(long)]
        project: bool,
        /// Project whose skills to include
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
    },
    /// Replace a user or project skill's SKILL.md text
    Update {
        /// Skill name
        name: String,
        /// The whole SKILL.md, frontmatter included
        text: String,
        /// The SKILL.md text the window read; refused when the file has changed since
        #[arg(skip)]
        expected: Option<String>,
        /// Project whose skills to include
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
    },
    /// Remove a skill
    Remove {
        /// Skill name
        name: String,
        /// Project whose skills to include
        #[arg(long, env = "KG_PROJECT_ID")]
        project_id: Option<ProjectId>,
    },
}

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum SurfaceOp {
    /// Declared plugin surfaces, and which are on screen
    List,
    /// Show the threads list in the left sidebar
    Threads,
    /// Show a declared surface. Succeeds only when it is on screen.
    Open { plugin: PluginId, id: String },
    /// Close a left tool, a center page, or a right tab
    Close { plugin: PluginId, id: String },
    /// Controls and text on a web panel's page, each control with a ref for the next command
    Snapshot { plugin: PluginId, id: String },
    /// Click the control with this ref
    Click {
        plugin: PluginId,
        id: String,
        #[arg(value_name = "ref")]
        ref_id: u32,
    },
    /// Set a control's text
    Fill {
        plugin: PluginId,
        id: String,
        #[arg(value_name = "ref")]
        ref_id: u32,
        text: String,
    },
    /// Insert text into the focused control
    Type {
        plugin: PluginId,
        id: String,
        text: String,
    },
    /// Press enter, escape, tab, a letter, or an arrow
    Press {
        plugin: PluginId,
        id: String,
        key: String,
    },
    /// Choose a <select> option by value or label
    Select {
        plugin: PluginId,
        id: String,
        #[arg(value_name = "ref")]
        ref_id: u32,
        option: String,
    },
    /// Scroll the page by dy pixels
    Scroll {
        plugin: PluginId,
        id: String,
        #[arg(allow_hyphen_values = true)]
        dy: f32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Subcommand)]
pub enum TerminalOp {
    /// Open another terminal in the thread's folder, running the login shell
    New {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// The thread's extra terminals
    List {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// Close an extra terminal and end its shell
    Close {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
        number: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Subcommand)]
pub enum ThemeOp {
    /// Selected theme and mode
    Get,
    /// Select a theme and mode
    Set {
        #[arg(value_parser = theme_choice)]
        theme: String,
        #[arg(value_enum)]
        mode: Appearance,
    },
    /// Copy a theme to `<dataDir>/themes/<id>.json` and print its path
    New {
        /// The new file's id: lowercase letters, digits and dashes
        #[arg(value_parser = theme_id)]
        id: String,
        /// The theme to copy; the one in use when left out
        #[arg(long, value_parser = theme_choice)]
        from: Option<String>,
    },
    /// Print the folder of your own theme files, making it when missing
    Folder,
}

/// A turn boundary that an agent's hook reports. `start` runs when the person sends a prompt; `end`
/// runs when the agent finishes its reply.
#[derive(Clone, Debug, PartialEq, Eq, Subcommand)]
pub enum TurnOp {
    /// The person sent a prompt
    Start {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
    /// The agent finished its reply
    End {
        #[arg(env = "KG_THREAD_ID")]
        id: ThreadId,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Subcommand)]
pub enum UpdateOp {
    /// Look for a newer kagan on the GitHub releases page now
    Check,
    /// The running version, how this copy was installed, and what the last check found. Only a
    /// person installs an update, from the window
    Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Subcommand)]
pub enum WindowOp {
    /// Show the application name and version
    About,
    /// Hide kagan
    Hide,
    /// Hide the other applications
    HideOthers,
    /// Show the applications hidden by Hide Others
    ShowAll,
    /// Quit. Programs still running end
    Quit,
    /// Minimize the window
    Minimize,
    /// Zoom the window
    Zoom,
    /// Close the window. Programs keep running
    Close,
    /// Open the next visible thread and focus its terminal
    NextThread,
    /// Open the previous visible thread and focus its terminal
    PreviousThread,
    /// Open the Nth visible thread and focus its terminal
    Thread {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=9))]
        index: u8,
    },
    /// Open the next thread needing you and focus its terminal
    NextThreadNeedingYou,
    /// Open the previous thread needing you and focus its terminal
    PreviousThreadNeedingYou,
    /// Focus the shown thread's terminal
    FocusTerminal,
    /// Toggle wrapping in the open diff review
    ToggleReviewWrap,
    /// Toggle side by side in the open diff review
    ToggleReviewSplit,
    /// Show or hide the activity log above the list's foot
    ToggleActivityLog,
    /// Open the command list
    CommandList,
    /// Show every shortcut with its key, read-only
    ShortcutSheet,
    /// Open the command list on thread search
    SearchThreads,
    /// Open the command list on saved prompts
    SavedPrompts,
    /// Move the keyboard to the shown thread's next terminal
    NextTerminal,
    /// Move the keyboard to the shown thread's previous terminal
    PreviousTerminal,
    /// Open the newest local link the shown thread printed, such as `localhost:3000`, in the system browser
    OpenLocalLink,
    /// Move the keyboard to the next section: the sidebar, the center, then the right panels
    FocusNextSection,
    /// Move the keyboard to the previous section
    FocusPreviousSection,
}

impl From<ConfigOp> for kg_domain::ConfigOp {
    fn from(value: ConfigOp) -> Self {
        match value {
            ConfigOp::Get { key } => Self::Get { key },
            ConfigOp::Set { key, value } => Self::Set { key, value },
            ConfigOp::Clear { key } => Self::Clear { key },
        }
    }
}

impl From<DiagnosticsOp> for kg_domain::DiagnosticsOp {
    fn from(value: DiagnosticsOp) -> Self {
        match value {
            DiagnosticsOp::Export { path } => Self::Export { path },
        }
    }
}

impl From<EnvOp> for kg_domain::EnvOp {
    fn from(value: EnvOp) -> Self {
        match value {
            EnvOp::List { project_id } => Self::List { project_id },
            EnvOp::Set {
                name,
                project_id,
                value,
                thread_id,
            } => Self::Set {
                name,
                project_id,
                value,
                thread_id,
            },
            EnvOp::Remove {
                name,
                project_id,
                thread_id,
            } => Self::Remove {
                name,
                project_id,
                thread_id,
            },
        }
    }
}

impl From<EnvironmentOp> for kg_domain::EnvironmentOp {
    fn from(value: EnvironmentOp) -> Self {
        match value {
            EnvironmentOp::Get { id } => Self::Get { id },
            EnvironmentOp::Restore { thread_id } => Self::Restore { thread_id },
            EnvironmentOp::Branches { project_id } => Self::Branches { project_id },
            EnvironmentOp::Setup { project_id, rev } => Self::Setup { project_id, rev },
            EnvironmentOp::SetBase { id, base } => Self::SetBase { id, base },
            EnvironmentOp::Remove { id } => Self::Remove { id },
        }
    }
}

impl From<InstructionsOp> for kg_domain::InstructionsOp {
    fn from(value: InstructionsOp) -> Self {
        match value {
            InstructionsOp::Get { project } => Self::Get { project },
            InstructionsOp::Set {
                text,
                file,
                project,
                expected,
            } => Self::Set {
                text,
                file,
                project,
                expected,
            },
            InstructionsOp::Clear { project, expected } => Self::Clear { project, expected },
        }
    }
}

impl From<KeymapOp> for kg_domain::KeymapOp {
    fn from(value: KeymapOp) -> Self {
        match value {
            KeymapOp::Get => Self::Get,
            KeymapOp::Export { path } => Self::Export { path },
            KeymapOp::Import { file, force } => Self::Import { file, force },
            KeymapOp::Check { platform } => Self::Check {
                platform: platform.map(Into::into),
            },
            KeymapOp::Set {
                action,
                key,
                reset,
                replace,
            } => Self::Set {
                action,
                key,
                reset,
                replace,
            },
            KeymapOp::Remove { action } => Self::Remove { action },
            KeymapOp::Reset { context } => Self::Reset {
                context: context.map(Into::into),
            },
        }
    }
}

impl From<NotifyOp> for kg_domain::NotifyOp {
    fn from(value: NotifyOp) -> Self {
        match value {
            NotifyOp::Test => Self::Test,
        }
    }
}

impl From<PluginOp> for kg_domain::PluginOp {
    fn from(value: PluginOp) -> Self {
        match value {
            PluginOp::CancelInstall => Self::CancelInstall,
            PluginOp::Start => Self::Start,
            PluginOp::Cli {
                name,
                command,
                argv,
                cwd,
                thread_id,
                project_id,
            } => Self::Cli {
                name,
                command,
                argv,
                cwd,
                thread_id,
                project_id,
            },
            PluginOp::Command {
                id,
                command,
                thread_id,
                project_id,
            } => Self::Command {
                id,
                command,
                thread_id,
                project_id,
            },
            PluginOp::New { name, dir } => Self::New { name, dir },
            PluginOp::Check { path } => Self::Check { path },
            PluginOp::Share { path } => Self::Share { path },
            PluginOp::Reload { id, thread_id } => Self::Reload { id, thread_id },
            PluginOp::Dev { path, thread_id } => Self::Dev { path, thread_id },
            PluginOp::Logs { id, follow, after } => Self::Logs { id, follow, after },
            PluginOp::Types { path } => Self::Types { path },
            PluginOp::List => Self::List,
            PluginOp::Remove { id, thread_id } => Self::Remove { id, thread_id },
            PluginOp::Install {
                source,
                plugin,
                thread_id,
            } => Self::Install {
                source,
                plugin,
                thread_id,
            },
            PluginOp::Update { target, thread_id } => Self::Update {
                target: target.into(),
                thread_id,
            },
            PluginOp::Outdated => Self::Outdated,
            PluginOp::Enable { id } => Self::Enable { id },
            PluginOp::Disable { id } => Self::Disable { id },
            PluginOp::Rail { id, action } => Self::Rail {
                id,
                action: action.into(),
            },
            PluginOp::Config { id, op, thread_id } => Self::Config {
                id,
                op: op.into(),
                thread_id,
            },
        }
    }
}

impl From<UpdateTarget> for kg_domain::UpdateTarget {
    fn from(value: UpdateTarget) -> Self {
        match value {
            UpdateTarget::One(v) => Self::One(v),
            UpdateTarget::All => Self::All,
        }
    }
}

impl From<PreferenceOp> for kg_domain::PreferenceOp {
    fn from(value: PreferenceOp) -> Self {
        match value {
            PreferenceOp::Get { key } => Self::Get { key },
            PreferenceOp::Set { key, value } => Self::Set { key, value },
        }
    }
}

impl From<ProgramOp> for kg_domain::ProgramOp {
    fn from(value: ProgramOp) -> Self {
        match value {
            ProgramOp::Discover { project_id } => Self::Discover { project_id },
            ProgramOp::AcpCatalog => Self::AcpCatalog,
            ProgramOp::List { project_id } => Self::List { project_id },
            ProgramOp::Save {
                name,
                line,
                acp,
                icon,
            } => Self::Save {
                name,
                line,
                acp,
                icon,
            },
            ProgramOp::Rename { name, to } => Self::Rename { name, to },
            ProgramOp::Remove { name } => Self::Remove { name },
            ProgramOp::Pin { name, pinned } => Self::Pin { name, pinned },
        }
    }
}

impl From<ProjectOp> for kg_domain::ProjectOp {
    fn from(value: ProjectOp) -> Self {
        match value {
            ProjectOp::List => Self::List,
            ProjectOp::Get { id } => Self::Get { id },
            ProjectOp::Add { path } => Self::Add { path },
            ProjectOp::Remove { id } => Self::Remove { id },
            ProjectOp::SetProgram { id, program } => Self::SetProgram { id, program },
            ProjectOp::Reorder { id, before } => Self::Reorder { id, before },
        }
    }
}

impl From<SavedPromptOp> for kg_domain::SavedPromptOp {
    fn from(value: SavedPromptOp) -> Self {
        match value {
            SavedPromptOp::Add { title, body, file } => Self::Add { title, body, file },
            SavedPromptOp::Edit { id, title, body } => Self::Edit { id, title, body },
            SavedPromptOp::Search { text } => Self::Search { text },
            SavedPromptOp::Star { id, starred } => Self::Star { id, starred },
            SavedPromptOp::Delete { id } => Self::Delete { id },
            SavedPromptOp::Send { id, thread_id } => Self::Send { id, thread_id },
        }
    }
}

impl From<SectionOp> for kg_domain::SectionOp {
    fn from(value: SectionOp) -> Self {
        match value {
            SectionOp::Create { name, thread_id } => Self::Create { name, thread_id },
            SectionOp::Rename { id, name } => Self::Rename { id, name },
            SectionOp::Delete { id } => Self::Delete { id },
            SectionOp::File {
                thread_id,
                section_id,
            } => Self::File {
                thread_id,
                section_id,
            },
        }
    }
}

impl From<SettingsOp> for kg_domain::SettingsOp {
    fn from(value: SettingsOp) -> Self {
        match value {
            SettingsOp::Open => Self::Open,
            SettingsOp::Plugins => Self::Plugins,
            SettingsOp::Project { id } => Self::Project { id },
        }
    }
}

impl From<SkillOp> for kg_domain::SkillOp {
    fn from(value: SkillOp) -> Self {
        match value {
            SkillOp::Open => Self::Open,
            SkillOp::Start => Self::Start,
            SkillOp::List { project_id } => Self::List { project_id },
            SkillOp::Show { name, project_id } => Self::Show { name, project_id },
            SkillOp::Files { name, project_id } => Self::Files { name, project_id },
            SkillOp::New {
                name,
                project,
                template,
                project_id,
            } => Self::New {
                name,
                project,
                template: template.into(),
                project_id,
            },
            SkillOp::Add {
                path,
                project,
                project_id,
            } => Self::Add {
                path,
                project,
                project_id,
            },
            SkillOp::Update {
                name,
                text,
                expected,
                project_id,
            } => Self::Update {
                name,
                text,
                expected,
                project_id,
            },
            SkillOp::Remove { name, project_id } => Self::Remove { name, project_id },
        }
    }
}

impl From<SurfaceOp> for kg_domain::SurfaceOp {
    fn from(value: SurfaceOp) -> Self {
        match value {
            SurfaceOp::List => Self::List,
            SurfaceOp::Threads => Self::Threads,
            SurfaceOp::Open { plugin, id } => Self::Open { plugin, id },
            SurfaceOp::Close { plugin, id } => Self::Close { plugin, id },
            SurfaceOp::Snapshot { plugin, id } => Self::Snapshot { plugin, id },
            SurfaceOp::Click { plugin, id, ref_id } => Self::Click { plugin, id, ref_id },
            SurfaceOp::Fill {
                plugin,
                id,
                ref_id,
                text,
            } => Self::Fill {
                plugin,
                id,
                ref_id,
                text,
            },
            SurfaceOp::Type { plugin, id, text } => Self::Type { plugin, id, text },
            SurfaceOp::Press { plugin, id, key } => Self::Press { plugin, id, key },
            SurfaceOp::Select {
                plugin,
                id,
                ref_id,
                option,
            } => Self::Select {
                plugin,
                id,
                ref_id,
                option,
            },
            SurfaceOp::Scroll { plugin, id, dy } => Self::Scroll { plugin, id, dy },
        }
    }
}

impl From<TerminalOp> for kg_domain::TerminalOp {
    fn from(value: TerminalOp) -> Self {
        match value {
            TerminalOp::New { id } => Self::New { id },
            TerminalOp::List { id } => Self::List { id },
            TerminalOp::Close { id, number } => Self::Close { id, number },
        }
    }
}

impl From<ThemeOp> for kg_domain::ThemeOp {
    fn from(value: ThemeOp) -> Self {
        match value {
            ThemeOp::Get => Self::Get,
            ThemeOp::Set { theme, mode } => Self::Set {
                theme,
                mode: mode.into(),
            },
            ThemeOp::New { id, from } => Self::New { id, from },
            ThemeOp::Folder => Self::Folder,
        }
    }
}

impl From<TurnOp> for kg_domain::TurnOp {
    fn from(value: TurnOp) -> Self {
        match value {
            TurnOp::Start { id } => Self::Start { id },
            TurnOp::End { id } => Self::End { id },
        }
    }
}

impl From<UpdateOp> for kg_domain::UpdateOp {
    fn from(value: UpdateOp) -> Self {
        match value {
            UpdateOp::Check => Self::Check,
            UpdateOp::Status => Self::Status,
        }
    }
}

impl From<WindowOp> for kg_domain::WindowOp {
    fn from(value: WindowOp) -> Self {
        match value {
            WindowOp::About => Self::About,
            WindowOp::Hide => Self::Hide,
            WindowOp::HideOthers => Self::HideOthers,
            WindowOp::ShowAll => Self::ShowAll,
            WindowOp::Quit => Self::Quit,
            WindowOp::Minimize => Self::Minimize,
            WindowOp::Zoom => Self::Zoom,
            WindowOp::Close => Self::Close,
            WindowOp::NextThread => Self::NextThread,
            WindowOp::PreviousThread => Self::PreviousThread,
            WindowOp::Thread { index } => Self::Thread { index },
            WindowOp::NextThreadNeedingYou => Self::NextThreadNeedingYou,
            WindowOp::PreviousThreadNeedingYou => Self::PreviousThreadNeedingYou,
            WindowOp::FocusTerminal => Self::FocusTerminal,
            WindowOp::ToggleReviewWrap => Self::ToggleReviewWrap,
            WindowOp::ToggleReviewSplit => Self::ToggleReviewSplit,
            WindowOp::ToggleActivityLog => Self::ToggleActivityLog,
            WindowOp::CommandList => Self::CommandList,
            WindowOp::ShortcutSheet => Self::ShortcutSheet,
            WindowOp::SearchThreads => Self::SearchThreads,
            WindowOp::SavedPrompts => Self::SavedPrompts,
            WindowOp::NextTerminal => Self::NextTerminal,
            WindowOp::PreviousTerminal => Self::PreviousTerminal,
            WindowOp::OpenLocalLink => Self::OpenLocalLink,
            WindowOp::FocusNextSection => Self::FocusNextSection,
            WindowOp::FocusPreviousSection => Self::FocusPreviousSection,
        }
    }
}
