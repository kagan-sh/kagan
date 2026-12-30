use kg_domain::{KeyContext, KeyPlatform, OpError, PluginId};

/// Where a shortcut is bound. Sending a review also works inside its inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutScope {
    Window,
    /// Inside a chat, where Escape means the agent's reply and nothing else.
    Chat,
    Review,
    ReviewSend,
    /// The new-thread form.
    Start,
    /// The saved prompts list.
    SavedPrompts,
}

impl ShortcutScope {
    /// The context this scope saves and checks bindings in.
    #[must_use]
    pub fn context(self) -> KeyContext {
        match self {
            Self::Window => KeyContext::Window,
            Self::Chat => KeyContext::Chat,
            Self::Review | Self::ReviewSend => KeyContext::Review,
            Self::Start => KeyContext::Start,
            Self::SavedPrompts => KeyContext::SavedPrompts,
        }
    }
}

/// What must be open to run a shortcut from the command list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutWhen {
    Always,
    Thread,
    /// A chat thread, where a terminal has no prompt box.
    Chat,
    NewThread,
    Review,
    /// The saved prompts list.
    SavedPrompts,
}

/// The heading under which a built-in appears in the command list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandGroup {
    Threads,
    NewThread,
    Review,
    Window,
    Settings,
}

impl CommandGroup {
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Threads => "Threads",
            Self::NewThread => "New thread",
            Self::Review => "Review",
            Self::Window => "Window",
            Self::Settings => "Settings",
        }
    }
}

/// The Keyboard heading, independent of the command-list heading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutGroup {
    Window,
    Thread,
    NewThread,
    Review,
    SavedPrompts,
}

/// One shortcut: the saved name, the GPUI action it binds, the default chord, and the label.
#[derive(Debug, PartialEq, Eq)]
pub struct Shortcut {
    pub name: &'static str,
    pub action: &'static str,
    /// The default chord, or empty when the action has no key until the person binds one.
    pub chord: &'static str,
    /// The macOS default when it differs from `chord`, or empty when it does not.
    pub mac: &'static str,
    pub label: &'static str,
    pub scope: ShortcutScope,
    pub when: ShortcutWhen,
    pub command_group: CommandGroup,
    pub settings_group: ShortcutGroup,
}

const fn bind(
    name: &'static str,
    action: &'static str,
    chord: &'static str,
    label: &'static str,
    place: (ShortcutScope, ShortcutWhen, CommandGroup, ShortcutGroup),
) -> Shortcut {
    with_mac(name, action, chord, "", label, place)
}

const fn bind_mac(
    name: &'static str,
    action: &'static str,
    chord: &'static str,
    mac: &'static str,
    label: &'static str,
    place: (ShortcutScope, ShortcutWhen, CommandGroup, ShortcutGroup),
) -> Shortcut {
    with_mac(name, action, chord, mac, label, place)
}

const fn with_mac(
    name: &'static str,
    action: &'static str,
    chord: &'static str,
    mac: &'static str,
    label: &'static str,
    place: (ShortcutScope, ShortcutWhen, CommandGroup, ShortcutGroup),
) -> Shortcut {
    let (scope, when, command_group, settings_group) = place;
    Shortcut {
        name,
        action,
        chord,
        mac,
        label,
        scope,
        when,
        command_group,
        settings_group,
    }
}

#[rustfmt::skip]
pub const SHORTCUTS: &[Shortcut] = &[
    bind_mac("Bigger", "kagan::Bigger", "ctrl-shift-up", "secondary-=", "Bigger terminal text", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind_mac("Smaller", "kagan::Smaller", "ctrl-shift-down", "secondary--", "Smaller terminal text", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind("ActualSize", "kagan::ActualSize", "secondary-0", "Actual terminal text size", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind("NewThread", "kagan::NewThread", "secondary-n", "New thread", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("StopThread", "kagan::StopThread", "primary-.", "Stop thread", (ShortcutScope::Window, ShortcutWhen::Thread, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("CancelTurn", "kagan::CancelTurn", "escape", "Cancel the agent's reply", (ShortcutScope::Chat, ShortcutWhen::Chat, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("SendChat", "kagan::SendChat", "primary-enter", "Send chat", (ShortcutScope::Chat, ShortcutWhen::Chat, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("FindInChat", "kagan::FindInChat", "primary-f", "Find in thread", (ShortcutScope::Chat, ShortcutWhen::Chat, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("NextChatMatch", "kagan::NextChatMatch", "primary-g", "Next match in thread", (ShortcutScope::Chat, ShortcutWhen::Chat, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("PrevChatMatch", "kagan::PrevChatMatch", "secondary-shift-g", "Previous match in thread", (ShortcutScope::Chat, ShortcutWhen::Chat, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("NextPrompt", "kagan::NextPrompt", "alt-down", "Next prompt in thread", (ShortcutScope::Chat, ShortcutWhen::Chat, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("PrevPrompt", "kagan::PrevPrompt", "alt-up", "Previous prompt in thread", (ShortcutScope::Chat, ShortcutWhen::Chat, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("ArchiveThread", "kagan::ArchiveThread", "secondary-shift-backspace", "Archive thread", (ShortcutScope::Window, ShortcutWhen::Thread, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("TogglePinned", "kagan::TogglePinned", "secondary-shift-d", "Pin or unpin thread", (ShortcutScope::Window, ShortcutWhen::Thread, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("NextThread", "kagan::NextThread", "ctrl-tab", "Next thread", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("PreviousThread", "kagan::PreviousThread", "ctrl-shift-tab", "Previous thread", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("NextThreadNeedingYou", "kagan::NextThreadNeedingYou", "secondary-shift-j", "Next thread needing you", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind_mac("PreviousThreadNeedingYou", "kagan::PreviousThreadNeedingYou", "ctrl-shift-h", "secondary-shift-k", "Previous thread needing you", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("Thread1", "kagan::Thread1", "primary-1", "Thread 1", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("Thread2", "kagan::Thread2", "primary-2", "Thread 2", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("Thread3", "kagan::Thread3", "primary-3", "Thread 3", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("Thread4", "kagan::Thread4", "primary-4", "Thread 4", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("Thread5", "kagan::Thread5", "primary-5", "Thread 5", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("Thread6", "kagan::Thread6", "primary-6", "Thread 6", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("Thread7", "kagan::Thread7", "primary-7", "Thread 7", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("Thread8", "kagan::Thread8", "primary-8", "Thread 8", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("Thread9", "kagan::Thread9", "primary-9", "Thread 9", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("OpenSettings", "kagan::OpenSettings", "primary-,", "Settings", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Settings, ShortcutGroup::Window)),
    bind_mac("OpenSkills", "kagan::OpenSkills", "ctrl-shift-k k", "secondary-alt-k", "Skills", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind_mac("OpenAutomations", "kagan::OpenAutomations", "ctrl-shift-k a", "secondary-alt-a", "Automations", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind_mac("UseProjectFolder", "kagan::UseProjectFolder", "ctrl-shift-k p", "secondary-alt-p", "Project folder", (ShortcutScope::Start, ShortcutWhen::NewThread, CommandGroup::NewThread, ShortcutGroup::NewThread)),
    bind_mac("UseWorktreeFolder", "kagan::UseWorktreeFolder", "ctrl-shift-k w", "secondary-alt-w", "New worktree", (ShortcutScope::Start, ShortcutWhen::NewThread, CommandGroup::NewThread, ShortcutGroup::NewThread)),
    bind_mac("RetryBranches", "kagan::RetryBranches", "ctrl-shift-k r", "secondary-alt-r", "Retry branches", (ShortcutScope::Start, ShortcutWhen::NewThread, CommandGroup::NewThread, ShortcutGroup::NewThread)),
    bind_mac("RetryPrograms", "kagan::RetryPrograms", "ctrl-shift-k l", "secondary-alt-l", "Retry programs", (ShortcutScope::Start, ShortcutWhen::NewThread, CommandGroup::NewThread, ShortcutGroup::NewThread)),
    bind_mac("ToggleCustomCommand", "kagan::ToggleCustomCommand", "ctrl-shift-k c", "secondary-alt-c", "Custom command", (ShortcutScope::Start, ShortcutWhen::NewThread, CommandGroup::NewThread, ShortcutGroup::NewThread)),
    bind_mac("PinSavedProgram", "kagan::PinSavedProgram", "ctrl-shift-k d", "secondary-d", "Pin saved program", (ShortcutScope::Start, ShortcutWhen::NewThread, CommandGroup::NewThread, ShortcutGroup::NewThread)),
    bind_mac("RenameSavedProgram", "kagan::RenameSavedProgram", "ctrl-shift-k e", "secondary-alt-e", "Rename saved program", (ShortcutScope::Start, ShortcutWhen::NewThread, CommandGroup::NewThread, ShortcutGroup::NewThread)),
    bind_mac("DeleteSavedProgram", "kagan::DeleteSavedProgram", "ctrl-shift-k backspace", "secondary-alt-backspace", "Delete saved program", (ShortcutScope::Start, ShortcutWhen::NewThread, CommandGroup::NewThread, ShortcutGroup::NewThread)),
    bind_mac("SaveSavedProgram", "kagan::SaveSavedProgram", "ctrl-shift-k s", "secondary-alt-s", "Save program", (ShortcutScope::Start, ShortcutWhen::NewThread, CommandGroup::NewThread, ShortcutGroup::NewThread)),
    bind("ThreadActions", "kagan::ThreadActions", "secondary-shift-m", "Thread actions", (ShortcutScope::Window, ShortcutWhen::Thread, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("ToggleSidebar", "kagan::ToggleSidebar", "secondary-b", "Show or hide left sidebar", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind_mac("ToggleRightSidebar", "kagan::ToggleRightSidebar", "ctrl-shift-k b", "secondary-alt-b", "Show or hide the panels", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind("ToggleActivityLog", "kagan::ToggleActivityLog", "secondary-shift-y", "Show or hide activity log", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind("AddProject", "kagan::AddProject", "secondary-shift-a", "Add project", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind("SendReview", "review::SendReview", "primary-enter", "Send review", (ShortcutScope::ReviewSend, ShortcutWhen::Review, CommandGroup::Review, ShortcutGroup::Review)),
    bind_mac("NextHunk", "review::NextChange", "f8", "alt-]", "Next change", (ShortcutScope::Review, ShortcutWhen::Review, CommandGroup::Review, ShortcutGroup::Review)),
    bind_mac("PrevHunk", "review::PrevChange", "shift-f8", "alt-[", "Previous change", (ShortcutScope::Review, ShortcutWhen::Review, CommandGroup::Review, ShortcutGroup::Review)),
    bind("FindInDiff", "review::FindInDiff", "primary-f", "Find in diff", (ShortcutScope::Review, ShortcutWhen::Review, CommandGroup::Review, ShortcutGroup::Review)),
    bind("ToggleWrap", "review::ToggleWrap", "alt-z", "Wrap lines", (ShortcutScope::Review, ShortcutWhen::Review, CommandGroup::Review, ShortcutGroup::Review)),
    bind("ToggleSplit", "review::ToggleSplit", "alt-s", "Side by side", (ShortcutScope::Review, ShortcutWhen::Review, CommandGroup::Review, ShortcutGroup::Review)),
    bind("NextMatch", "review::NextMatch", "primary-g", "Next match", (ShortcutScope::Review, ShortcutWhen::Review, CommandGroup::Review, ShortcutGroup::Review)),
    bind("PrevMatch", "review::PrevMatch", "secondary-shift-g", "Previous match", (ShortcutScope::Review, ShortcutWhen::Review, CommandGroup::Review, ShortcutGroup::Review)),
    bind("StartAgain", "kagan::StartAgain", "secondary-shift-s", "Start again", (ShortcutScope::Window, ShortcutWhen::Thread, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind_mac("EditMessage", "kagan::EditMessage", "ctrl-shift-k m", "secondary-alt-m", "Edit and rerun message…", (ShortcutScope::Chat, ShortcutWhen::Chat, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind_mac("ContinueInNewThread", "kagan::ContinueInNewThread", "ctrl-shift-k t", "secondary-alt-t", "Continue in a new thread", (ShortcutScope::Chat, ShortcutWhen::Chat, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("FocusSidebar", "kagan::FocusSidebar", "secondary-shift-l", "Focus or cycle sections", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind("FocusNextSection", "kagan::FocusNextSection", "f6", "Focus next section", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind("FocusPreviousSection", "kagan::FocusPreviousSection", "shift-f6", "Focus previous section", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind("FocusTerminal", "kagan::FocusTerminal", "ctrl-`", "Focus terminal", (ShortcutScope::Window, ShortcutWhen::Thread, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("RestoreThread", "kagan::RestoreThread", "secondary-shift-r", "Restore thread", (ShortcutScope::Window, ShortcutWhen::Thread, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("OpenCommandList", "kagan::OpenCommandList", "secondary-shift-p", "Command list", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("ShortcutSheet", "kagan::ShortcutSheet", "secondary-/", "Shortcut sheet", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("SearchThreads", "kagan::SearchThreads", "secondary-shift-f", "Search threads…", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("OpenSavedPrompts", "kagan::OpenSavedPrompts", "secondary-shift-i", "Saved prompts", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("NewTerminal", "kagan::NewTerminal", "secondary-t", "New terminal", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("CloseTerminal", "kagan::CloseTerminal", "secondary-shift-w", "Close terminal", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind_mac("NextTerminal", "kagan::NextTerminal", "ctrl-pagedown", "secondary-shift-]", "Next terminal", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind_mac("PreviousTerminal", "kagan::PreviousTerminal", "ctrl-pageup", "secondary-shift-[", "Previous terminal", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind_mac("OpenLocalLink", "kagan::OpenLocalLink", "ctrl-shift-k o", "secondary-alt-o", "Open local link", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Threads, ShortcutGroup::Window)),
    bind("RenameThread", "kagan::RenameThread", "f2", "Rename thread…", (ShortcutScope::Window, ShortcutWhen::Thread, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("MoveThread", "kagan::MoveThread", "secondary-shift-e", "Move thread to project…", (ShortcutScope::Window, ShortcutWhen::Thread, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind_mac("StarSavedPrompt", "kagan::StarSavedPrompt", "ctrl-shift-k d", "secondary-d", "Star saved prompt", (ShortcutScope::SavedPrompts, ShortcutWhen::SavedPrompts, CommandGroup::Threads, ShortcutGroup::SavedPrompts)),
    bind_mac("NewSavedPrompt", "kagan::NewSavedPrompt", "ctrl-shift-k n", "secondary-alt-n", "New saved prompt", (ShortcutScope::SavedPrompts, ShortcutWhen::SavedPrompts, CommandGroup::Threads, ShortcutGroup::SavedPrompts)),
    bind_mac("DeleteSavedPrompt", "kagan::DeleteSavedPrompt", "ctrl-shift-k backspace", "secondary-alt-backspace", "Delete saved prompt", (ShortcutScope::SavedPrompts, ShortcutWhen::SavedPrompts, CommandGroup::Threads, ShortcutGroup::SavedPrompts)),
    bind_mac("EditSavedPrompt", "kagan::EditSavedPrompt", "ctrl-shift-k e", "secondary-e", "Edit saved prompt", (ShortcutScope::SavedPrompts, ShortcutWhen::SavedPrompts, CommandGroup::Threads, ShortcutGroup::SavedPrompts)),
    bind_mac("SaveSavedPrompt", "kagan::SaveSavedPrompt", "ctrl-shift-k s", "secondary-alt-s", "Save saved prompt draft", (ShortcutScope::SavedPrompts, ShortcutWhen::SavedPrompts, CommandGroup::Threads, ShortcutGroup::SavedPrompts)),
    bind("SaveDiagnostics", "kagan::SaveDiagnostics", "", "Save diagnostics", (ShortcutScope::Window, ShortcutWhen::Thread, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("CopyThreadId", "kagan::CopyThreadId", "secondary-shift-c", "Copy thread ID", (ShortcutScope::Window, ShortcutWhen::Thread, CommandGroup::Threads, ShortcutGroup::Thread)),
    bind("About", "kagan::About", "", "About kagan", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind("ShowAll", "kagan::ShowAll", "", "Show all", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Window, ShortcutGroup::Window)),
    bind("CheckForUpdates", "kagan::CheckForUpdates", "", "Check for updates", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Settings, ShortcutGroup::Window)),
    bind("NewTheme", "kagan::NewTheme", "", "Copy theme…", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Settings, ShortcutGroup::Window)),
    bind("OpenThemes", "kagan::OpenThemes", "", "Open themes folder", (ShortcutScope::Window, ShortcutWhen::Always, CommandGroup::Settings, ShortcutGroup::Window)),
];

/// A key the window binds that is not a `SHORTCUTS` row: the OS menu's chords and the context-menu
/// key the kit binds. Settings lists none of the menu chords. An empty chord means that platform
/// binds none: the application menu owns those actions on macOS only.
#[derive(Debug, PartialEq, Eq)]
pub struct FixedKey {
    pub action: &'static str,
    pub name: &'static str,
    pub mac: &'static str,
    pub other: &'static str,
}

impl FixedKey {
    #[must_use]
    pub fn chord(&self, platform: KeyPlatform) -> &'static str {
        if platform == KeyPlatform::Mac {
            self.mac
        } else {
            self.other
        }
    }
}

#[rustfmt::skip]
pub const FIXED_KEYS: &[FixedKey] = &[
    FixedKey { action: "kagan::Quit", name: "Quit kagan", mac: "cmd-q", other: "ctrl-shift-q" },
    FixedKey { action: "kagan::Hide", name: "Hide kagan", mac: "cmd-h", other: "" },
    FixedKey { action: "kagan::HideOthers", name: "Hide others", mac: "cmd-alt-h", other: "" },
    FixedKey { action: "kagan::Minimize", name: "Minimize", mac: "cmd-m", other: "" },
    FixedKey { action: "kagan::Close", name: "Close window", mac: "cmd-w", other: "" },
    FixedKey { action: "menu::ShowContextMenu", name: "Show context menu", mac: "shift-f10", other: "shift-f10" },
];

/// A shortcut as `kg keymap` names it: a built-in by its name, or a plugin's command as
/// `<plugin-id>:<command>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeymapAction {
    BuiltIn(&'static Shortcut),
    Plugin { plugin: PluginId, command: String },
}

impl KeymapAction {
    /// # Errors
    ///
    /// Returns `Invalid` for a name that is neither a built-in shortcut nor `<plugin-id>:<command>`.
    pub fn parse(action: &str) -> Result<Self, OpError> {
        if let Some((plugin, command)) = action.split_once(':') {
            if plugin.is_empty() || command.is_empty() {
                return Err(OpError::Invalid(format!(
                    "{action} is not <plugin-id>:<command>"
                )));
            }
            return Ok(Self::Plugin {
                plugin: PluginId(plugin.to_owned()),
                command: command.to_owned(),
            });
        }
        SHORTCUTS
            .iter()
            .find(|shortcut| shortcut.name == action)
            .map(Self::BuiltIn)
            .ok_or_else(|| OpError::Invalid(format!("unknown shortcut {action}")))
    }
}

impl std::fmt::Display for KeymapAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BuiltIn(shortcut) => f.write_str(shortcut.name),
            Self::Plugin { plugin, command } => write!(f, "{plugin}:{command}"),
        }
    }
}

/// Whether two key sequences can both press: one starts with the other, so pressing the shorter one
/// would take the first key of the longer one.
#[must_use]
pub fn overlaps(left: &[String], right: &[String]) -> bool {
    left.starts_with(right) || right.starts_with(left)
}

/// What the first taken sequence that `keys` overlaps is taken by, if any.
#[must_use]
pub fn conflict(taken: &[(Vec<String>, String)], keys: &[String]) -> Option<String> {
    taken
        .iter()
        .find(|(taken, _)| overlaps(taken, keys))
        .map(|(_, by)| by.clone())
}

/// The chord an action answers to when the person has not saved one. Off macOS, `secondary` is
/// Ctrl+Shift, because a bare Ctrl chord belongs to the program, and `primary` is Ctrl, which is
/// safe on the odd key a terminal reads as nothing. A row may name a macOS chord of its own,
/// because the two platforms disagree on a few keys.
#[must_use]
pub fn default_chord(name: &str, platform: KeyPlatform) -> Option<String> {
    SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.name == name)
        .map(|shortcut| {
            let chord = if platform == KeyPlatform::Mac && !shortcut.mac.is_empty() {
                shortcut.mac
            } else {
                shortcut.chord
            };
            expand_secondary(chord, platform)
        })
}

/// `primary(x)` is the platform key on macOS and Ctrl elsewhere; `secondary` is the platform key on
/// macOS and Ctrl+Shift elsewhere, because a bare Ctrl chord belongs to the program. A following
/// `shift-` is already in Ctrl+Shift.
#[must_use]
pub fn expand_secondary(chord: &str, platform: KeyPlatform) -> String {
    chord
        .split_whitespace()
        .map(|key| expand_key(key, platform))
        .collect::<Vec<_>>()
        .join(" ")
}

fn expand_key(chord: &str, platform: KeyPlatform) -> String {
    if let Some(rest) = chord.strip_prefix("primary-") {
        return match platform {
            KeyPlatform::Mac => format!("secondary-{rest}"),
            KeyPlatform::Windows | KeyPlatform::Linux => format!("ctrl-{rest}"),
        };
    }
    if platform == KeyPlatform::Mac {
        return chord.to_owned();
    }
    match chord.strip_prefix("secondary-") {
        Some(rest) => format!("ctrl-shift-{}", rest.trim_start_matches("shift-")),
        None => chord.to_owned(),
    }
}
