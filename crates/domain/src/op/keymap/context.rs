use clap::ValueEnum;
use serde::{Deserialize, Serialize};

/// Which machine the window is on. `secondary` stays the command key on macOS and becomes Ctrl+Shift
/// elsewhere; `primary` becomes Ctrl there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum KeyPlatform {
    Mac,
    Windows,
    Linux,
}

impl KeyPlatform {
    #[must_use]
    pub fn host() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// Where a saved binding applies. The window is the parent of every surface, so its bindings can
/// fire while a deeper context holds the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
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

impl KeyContext {
    /// The contexts a person may bind in, in the order the file lists them.
    pub const EDITABLE: [Self; 10] = [
        Self::Window,
        Self::Review,
        Self::ReviewTree,
        Self::Chat,
        Self::Sidebar,
        Self::Settings,
        Self::Picker,
        Self::Start,
        Self::Pages,
        Self::SavedPrompts,
    ];

    /// Whether both contexts can hold the keyboard at once, so a shared chord has a winner.
    #[must_use]
    pub fn can_overlap(self, other: Self) -> bool {
        self == other
            || self == Self::Window
            || other == Self::Window
            || matches!(
                (self, other),
                (Self::Review, Self::ReviewTree) | (Self::ReviewTree, Self::Review)
            )
    }

    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Window => "Window",
            Self::Terminal => "Terminal",
            Self::Review => "Review",
            Self::ReviewTree => "Review files",
            Self::Chat => "Chat",
            Self::Sidebar => "Sidebar",
            Self::Settings => "Settings",
            Self::Picker => "Picker",
            Self::Start => "New thread",
            Self::Pages => "Pages",
            Self::SavedPrompts => "Saved prompts",
        }
    }
}
