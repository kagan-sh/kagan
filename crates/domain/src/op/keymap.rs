use std::collections::BTreeMap;
use std::path::PathBuf;

use clap::{Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::PluginId;

use super::OpError;

mod shortcuts;

pub use shortcuts::{
    CommandGroup, FIXED_KEYS, FixedKey, SHORTCUTS, Shortcut, ShortcutGroup, ShortcutScope,
    ShortcutWhen,
};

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

pub const KEYMAP_VERSION: u32 = 1;

fn version() -> u32 {
    KEYMAP_VERSION
}

/// Saved shortcut overrides, one map per context. One data directory is one machine, so a chord is
/// not scoped to a platform. An older settings value that named `shared`, or a flat map of action
/// to chord, becomes the window context once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keymap {
    #[serde(default = "version")]
    pub version: u32,
    #[serde(default)]
    pub bindings: BTreeMap<KeyContext, BTreeMap<String, String>>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self {
            version: KEYMAP_VERSION,
            bindings: BTreeMap::new(),
        }
    }
}

impl Keymap {
    /// Reads this file, or the older settings value the file replaces.
    ///
    /// # Errors
    ///
    /// Returns an error when `value` is JSON this map cannot read.
    pub fn from_setting(value: Option<Value>) -> Result<Self, serde_json::Error> {
        let Some(value) = value else {
            return Ok(Self::default());
        };
        if value.get("bindings").is_some() || value.get("version").is_some() {
            return serde_json::from_value(value);
        }
        let scoped = value.as_object().is_some_and(|map| {
            map.keys()
                .any(|key| matches!(key.as_str(), "shared" | "mac" | "windows" | "linux"))
        });
        let shared = if scoped {
            value
                .get("shared")
                .cloned()
                .unwrap_or_else(|| Value::Object(serde_json::Map::new()))
        } else {
            value
        };
        Ok(Self::from_shared(serde_json::from_value(shared)?))
    }

    /// The old flat map, each action kept in its own context.
    #[must_use]
    pub fn from_shared(shared: BTreeMap<String, String>) -> Self {
        let mut keymap = Self::default();
        for (action, key) in shared {
            let context = SHORTCUTS
                .iter()
                .find(|shortcut| shortcut.name == action)
                .map_or(KeyContext::Window, |shortcut| shortcut.scope.context());
            keymap
                .bindings
                .entry(context)
                .or_default()
                .insert(action, key);
        }
        keymap
    }

    /// The saved chord for `action`, whichever context holds it. An empty string means the person
    /// took the key off.
    #[must_use]
    pub fn binding(&self, action: &str) -> Option<&str> {
        self.bindings
            .values()
            .find_map(|context| context.get(action))
            .map(String::as_str)
    }

    #[must_use]
    pub fn context_of(&self, action: &str) -> Option<KeyContext> {
        self.bindings
            .iter()
            .find(|(_, context)| context.contains_key(action))
            .map(|(context, _)| *context)
    }

    /// Saves `action` in one context, moving it there from any other.
    pub fn set(&mut self, action: String, context: KeyContext, key: String) {
        self.remove(&action);
        self.bindings
            .entry(context)
            .or_default()
            .insert(action, key);
    }

    /// Leaves a shortcut with no key. An empty chord is the saved mark for that.
    pub fn unbind(&mut self, action: String, context: KeyContext) {
        self.set(action, context, String::new());
    }

    pub fn reset(&mut self, action: &str) {
        for context in self.bindings.values_mut() {
            context.remove(action);
        }
    }

    /// Drops every saved binding in `context`.
    pub fn reset_context(&mut self, context: KeyContext) {
        self.bindings.remove(&context);
    }

    /// Drops every saved binding.
    pub fn clear(&mut self) {
        self.bindings.clear();
    }

    fn remove(&mut self, action: &str) {
        for context in self.bindings.values_mut() {
            context.remove(action);
        }
    }
}

/// The `kg keymap` half a plugin serves: its own commands' keys. `Check` reads the built-in table,
/// so it never reaches a plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginKeymap {
    Get,
    Set {
        action: String,
        key: String,
        reset: bool,
    },
    Remove {
        action: String,
    },
    /// Name the plugin command whose key overlaps `keys`, or an empty string when none does.
    Conflict {
        keys: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Subcommand)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum KeymapOp {
    /// Saved shortcut overrides in each context, and the key of each enabled plugin's commands
    Get,
    /// Write the keymap file to this path, or print it
    Export {
        /// File to write; omit to print the keymap
        #[serde(default)]
        path: Option<PathBuf>,
    },
    /// Replace every saved shortcut from a keymap file, after showing what changes
    Import {
        /// File to read, or `-` for stdin
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<PathBuf>,
        /// Save even when the file takes a key another shortcut holds
        #[arg(long)]
        #[serde(default)]
        force: bool,
    },
    /// Report every pair of built-in and fixed shortcuts whose keys overlap, and exit non-zero when one does
    Check {
        /// Machine whose keys to check; defaults to this one
        #[arg(long)]
        #[serde(default)]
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
        #[serde(default)]
        reset: bool,
        /// Give the key to this action even when another shortcut holds it
        #[arg(long)]
        #[serde(default)]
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
        #[serde(default)]
        context: Option<KeyContext>,
    },
}
