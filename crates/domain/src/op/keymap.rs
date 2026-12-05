use std::collections::BTreeMap;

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

/// Saved shortcut overrides. One data directory is one machine, so a chord is not scoped to a platform.
/// An older map that named `mac`, `windows`, or `linux` keeps only its `shared` part.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keymap {
    #[serde(default)]
    pub shared: BTreeMap<String, String>,
}

impl Keymap {
    /// Reads `shared`, or an older flat map of action to chord.
    ///
    /// # Errors
    ///
    /// Returns an error when `value` is JSON this map cannot read.
    pub fn from_setting(value: Option<Value>) -> Result<Self, serde_json::Error> {
        let Some(value) = value else {
            return Ok(Self::default());
        };
        let scoped = value.as_object().is_some_and(|map| {
            map.keys()
                .any(|key| matches!(key.as_str(), "shared" | "mac" | "windows" | "linux"))
        });
        if scoped {
            Ok(Self {
                shared: serde_json::from_value(
                    value
                        .get("shared")
                        .cloned()
                        .unwrap_or_else(|| Value::Object(serde_json::Map::new())),
                )?,
            })
        } else {
            Ok(Self {
                shared: serde_json::from_value(value)?,
            })
        }
    }

    #[must_use]
    pub fn binding(&self, action: &str) -> Option<&str> {
        self.shared.get(action).map(String::as_str)
    }

    pub fn set(&mut self, action: String, key: String) {
        self.shared.insert(action, key);
    }

    /// Leaves a shortcut with no key. An empty chord is the saved mark for that.
    pub fn unbind(&mut self, action: String) {
        self.shared.insert(action, String::new());
    }

    pub fn reset(&mut self, action: &str) {
        self.shared.remove(action);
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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Subcommand)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum KeymapOp {
    /// Saved shortcut overrides, and the key of each enabled plugin's commands
    Get,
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
    },
    /// Leave a shortcut with no key, until it is set or reset
    Remove {
        /// `<plugin-id>:<command>`
        action: String,
    },
}
