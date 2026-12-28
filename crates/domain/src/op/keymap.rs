use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

mod context;

pub use context::{KeyContext, KeyPlatform};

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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum KeymapOp {
    Get,
    Export {
        #[serde(default)]
        path: Option<PathBuf>,
    },
    Import {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<PathBuf>,
        #[serde(default)]
        force: bool,
    },
    Check {
        #[serde(default)]
        platform: Option<KeyPlatform>,
    },
    Set {
        action: String,
        key: String,
        #[serde(default)]
        reset: bool,
        #[serde(default)]
        replace: bool,
    },
    Remove {
        action: String,
    },
    Reset {
        #[serde(default)]
        context: Option<KeyContext>,
    },
}
