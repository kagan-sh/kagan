use kg_domain::{KeyPlatform, expand_secondary};

pub(crate) fn function_key(name: &str) -> bool {
    name.strip_prefix('f').is_some_and(|number| {
        !number.starts_with('0')
            && number.bytes().all(|byte| byte.is_ascii_digit())
            && matches!(number.parse::<u8>(), Ok(1..=35))
    })
}

/// This host's input conventions, as GPUI names them.
#[must_use]
pub fn host_os() -> gpui::OperatingSystem {
    os(KeyPlatform::host())
}

/// A machine's input conventions, as GPUI names them.
#[must_use]
pub fn os(platform: KeyPlatform) -> gpui::OperatingSystem {
    match platform {
        KeyPlatform::Mac => gpui::OperatingSystem::Mac,
        KeyPlatform::Windows => gpui::OperatingSystem::Windows,
        KeyPlatform::Linux => gpui::OperatingSystem::Linux,
    }
}

/// Parses one keystroke as this host spells it: `secondary` is Cmd on macOS and Ctrl elsewhere.
///
/// # Errors
/// When `key` is not a keystroke.
pub fn parse_key(key: &str) -> Result<gpui::Keystroke, gpui::InvalidKeystrokeError> {
    parse_for(key, KeyPlatform::host())
}

/// Parses one keystroke as `platform` spells it.
///
/// # Errors
/// When `key` is not a keystroke.
pub(crate) fn parse_for(
    key: &str,
    platform: KeyPlatform,
) -> Result<gpui::Keystroke, gpui::InvalidKeystrokeError> {
    gpui::Keystroke::parse_with_os(key, os(platform))
}

/// Parses one key of a chord kagan writes, such as a keymap file, `kg keymap set` or a plugin's
/// manifest: `secondary` becomes Ctrl+Shift off macOS and `primary` becomes Ctrl there, as a
/// default chord does.
///
/// # Errors
/// When `key` is not a keystroke.
pub fn parse_chord(
    key: &str,
    platform: KeyPlatform,
) -> Result<gpui::Keystroke, gpui::InvalidKeystrokeError> {
    parse_for(&expand_secondary(key, platform), platform)
}

/// The message a plain key or a bare Ctrl chord gets, which the terminal program needs instead.
pub(crate) const PROGRAM_KEY: &str = if cfg!(target_os = "macos") {
    "That key belongs to the program. Use ⌘, ⌥, ⌃⇧ or an F key."
} else {
    "That key belongs to the program. Use Ctrl+Shift, Alt or an F key."
};

/// Plain keys and bare Ctrl keys reach the program in the terminal, so a shortcut never takes them.
/// The window takes the bare Control keys a terminal reads as nothing and every tabbed editor or
/// terminal uses: Tab, the backtick, the number row, the comma, the full stop and Page Up/Page Down.
#[must_use]
pub(crate) fn for_window(key: &gpui::Keystroke) -> bool {
    let modifiers = &key.modifiers;
    function_key(&key.key)
        || modifiers.platform
        || modifiers.alt
        || (modifiers.control && modifiers.shift)
        || (modifiers.control
            && !modifiers.alt
            && !modifiers.platform
            && matches!(
                key.key.as_str(),
                "tab"
                    | "`"
                    | "1"
                    | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | ","
                    | "."
                    | "pageup"
                    | "pagedown"
            ))
}

// The named keys GPUI spells, as `parse_key` reads them. A modifier typed alone is a key too
// (GPUI's fallback: `ctrl` alone is `control`, `cmd` alone is `platform`), so those are listed.
// A single character is always a key.
const NAMED_KEYS: [&str; 23] = [
    "backspace",
    "delete",
    "left",
    "right",
    "up",
    "down",
    "pageup",
    "pagedown",
    "insert",
    "home",
    "end",
    "back",
    "forward",
    "escape",
    "enter",
    "tab",
    "space",
    "capslock",
    "shift",
    "control",
    "alt",
    "platform",
    "function",
];

/// Whether `key` names a key that can be pressed: one character, a named key such as `escape`,
/// or a function key from `f1` to `f35`.
#[must_use]
pub fn is_known_key(key: &str) -> bool {
    let mut chars = key.chars();
    let one_character = chars.next().is_some() && chars.next().is_none();
    let function_key = key
        .strip_prefix('f')
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=35).contains(&number));
    one_character || NAMED_KEYS.contains(&key) || function_key
}

#[cfg(test)]
#[path = "keys_test.rs"]
mod tests;
