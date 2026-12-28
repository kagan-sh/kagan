//! The keys a plugin may bind. A plugin save uses the same overlap rule as a built-in save, so a
//! plugin never saves a key the window refuses; `kg keymap check` reads the built-in table only.

use kg_domain::KeyPlatform;

/// The context the window's keys are bound in. They apply while the window has focus.
pub const WINDOW_CONTEXT: &str = "Kagan";

/// A key sequence that is taken, and what takes it, by its `kg keymap` name.
pub type Taken = (Vec<String>, String);

/// The keys of a key text such as `secondary-n x`, one keystroke each, as `platform` writes them.
/// A key text reads `secondary` and `primary` as a shortcut does.
#[must_use]
pub fn text_sequence(key: &str, platform: KeyPlatform) -> Vec<String> {
    key.split_whitespace()
        .map(|key| {
            kg_domain::parse_chord(key, platform).map_or_else(
                |_| key.to_owned(),
                |key| key.unparse(kg_domain::os(platform)),
            )
        })
        .collect()
}
