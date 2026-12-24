//! The keys a plugin may bind. A plugin save uses the same overlap rule as a built-in save, so a
//! plugin never saves a key the window refuses; `kg keymap check` reads the built-in table only.

use std::rc::Rc;

use gpui::{App, KeyBinding, KeyBindingContextPredicate, is_unbind};
use kg_domain::{KeyPlatform, PluginId};

/// The context the window's keys are bound in. They apply while the window has focus.
pub const WINDOW_CONTEXT: &str = "Kagan";

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(no_json)]
pub struct RunCommand {
    plugin: PluginId,
    command: String,
}

impl RunCommand {
    #[must_use]
    pub fn new(plugin: PluginId, command: String) -> Self {
        Self { plugin, command }
    }

    #[must_use]
    pub fn plugin(&self) -> &PluginId {
        &self.plugin
    }
    #[must_use]
    pub fn command(&self) -> &str {
        &self.command
    }
}

/// A key sequence that is taken, and what takes it, by its `kg keymap` name.
pub type Taken = (Vec<String>, String);

/// The window's own keys: every binding that is not a plugin command or an unbind marker and can
/// fire in the window. A built-in shortcut is named as `kg keymap` names it, such as `NewThread`.
#[must_use]
pub fn window_keys(cx: &App) -> Vec<Taken> {
    cx.key_bindings()
        .borrow()
        .bindings()
        .filter(|binding| !binding.action().as_any().is::<RunCommand>())
        .filter(|binding| !is_unbind(binding.action()))
        .filter(|binding| in_window(binding.predicate()))
        .map(|binding| {
            let action = binding.action().name();
            let name = kg_domain::SHORTCUTS
                .iter()
                .find(|shortcut| shortcut.action == action)
                .map(|shortcut| shortcut.name)
                .or_else(|| {
                    kg_domain::FIXED_KEYS
                        .iter()
                        .find(|key| key.action == action)
                        .map(|key| key.name)
                });
            (sequence(binding), name.unwrap_or(action).to_owned())
        })
        .collect()
}

/// The keys of a key text such as `secondary-n x`, one keystroke each, as `platform` writes them.
/// A key text reads `secondary` and `primary` as a shortcut does.
#[must_use]
pub fn text_sequence(key: &str, platform: KeyPlatform) -> Vec<String> {
    key.split_whitespace()
        .map(|key| {
            kg_core::parse_chord(key, platform)
                .map_or_else(|_| key.to_owned(), |key| key.unparse(kg_core::os(platform)))
        })
        .collect()
}

/// The keys a binding presses, in order, as text.
#[must_use]
pub fn sequence(binding: &KeyBinding) -> Vec<String> {
    let os = match KeyPlatform::host() {
        KeyPlatform::Mac => gpui::OperatingSystem::Mac,
        KeyPlatform::Windows => gpui::OperatingSystem::Windows,
        KeyPlatform::Linux => gpui::OperatingSystem::Linux,
    };
    binding
        .keystrokes()
        .iter()
        .map(|key| key.unparse(os))
        .collect()
}

fn in_window(predicate: Option<Rc<KeyBindingContextPredicate>>) -> bool {
    predicate.is_none_or(|predicate| predicate.to_string().contains(WINDOW_CONTEXT))
}
