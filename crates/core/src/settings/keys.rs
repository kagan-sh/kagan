use std::fmt;

use kg_domain::{KeyPlatform, expand_secondary};

#[expect(
    clippy::struct_excessive_bools,
    reason = "keyboard modifier flags are independent booleans exchanged with GPUI"
)]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Modifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
    pub function: bool,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Keystroke {
    pub modifiers: Modifiers,
    pub key: String,
    pub key_char: Option<String>,
}

#[derive(Debug)]
pub struct InvalidKeystrokeError {
    pub keystroke: String,
}

impl fmt::Display for InvalidKeystrokeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Invalid keystroke \"{}\". Expected a sequence of modifiers \
             (`ctrl`, `alt`, `shift`, `fn`, `cmd`, `super`, or `win`) \
             followed by a key, separated by `-`.",
            self.keystroke
        )
    }
}

impl std::error::Error for InvalidKeystrokeError {}

pub(crate) fn function_key(name: &str) -> bool {
    name.strip_prefix('f').is_some_and(|number| {
        !number.starts_with('0')
            && number.bytes().all(|byte| byte.is_ascii_digit())
            && matches!(number.parse::<u8>(), Ok(1..=35))
    })
}

/// This host's input conventions.
#[must_use]
pub fn host_os() -> KeyPlatform {
    KeyPlatform::host()
}

/// A machine's input conventions.
#[must_use]
pub fn os(platform: KeyPlatform) -> KeyPlatform {
    platform
}

/// Parses one keystroke as this host spells it: `secondary` is Cmd on macOS and Ctrl elsewhere.
///
/// # Errors
/// When `key` is not a keystroke.
pub fn parse_key(key: &str) -> Result<Keystroke, InvalidKeystrokeError> {
    parse_for(key, KeyPlatform::host())
}

/// Parses one keystroke as `platform` spells it.
///
/// # Errors
/// When `key` is not a keystroke.
pub(crate) fn parse_for(
    key: &str,
    platform: KeyPlatform,
) -> Result<Keystroke, InvalidKeystrokeError> {
    parse_internal(key, Some(platform))
}

/// Parses one key of a chord kagan writes, such as a keymap file, `kg keymap set` or a plugin's
/// manifest: `secondary` becomes Ctrl+Shift off macOS and `primary` becomes Ctrl there, as a
/// default chord does.
///
/// # Errors
/// When `key` is not a keystroke.
pub fn parse_chord(key: &str, platform: KeyPlatform) -> Result<Keystroke, InvalidKeystrokeError> {
    parse_for(&expand_secondary(key, platform), platform)
}

impl Keystroke {
    #[must_use]
    pub fn unparse(&self, platform: KeyPlatform) -> String {
        let mut result = String::new();
        if self.modifiers.function {
            result.push_str("fn-");
        }
        if self.modifiers.control {
            result.push_str("ctrl-");
        }
        if self.modifiers.alt {
            result.push_str("alt-");
        }
        if self.modifiers.platform {
            result.push_str(match platform {
                KeyPlatform::Windows => "win-",
                KeyPlatform::Linux => "super-",
                KeyPlatform::Mac => "cmd-",
            });
        }
        if self.modifiers.shift {
            result.push_str("shift-");
        }
        result.push_str(&self.key);
        result
    }
}

fn parse_internal(
    source: &str,
    platform: Option<KeyPlatform>,
) -> Result<Keystroke, InvalidKeystrokeError> {
    let mut modifiers = Modifiers::default();
    let mut key = None;
    let mut key_char = None;

    let mut components = source.split('-').peekable();
    while let Some(component) = components.next() {
        if component.eq_ignore_ascii_case("ctrl") {
            modifiers.control = true;
            continue;
        }
        if component.eq_ignore_ascii_case("alt") {
            modifiers.alt = true;
            continue;
        }
        if component.eq_ignore_ascii_case("shift") {
            modifiers.shift = true;
            continue;
        }
        if component.eq_ignore_ascii_case("fn") {
            modifiers.function = true;
            continue;
        }
        if component.eq_ignore_ascii_case("secondary") {
            let platform = platform.ok_or_else(|| InvalidKeystrokeError {
                keystroke: source.to_owned(),
            })?;
            if platform == KeyPlatform::Mac {
                modifiers.platform = true;
            } else {
                modifiers.control = true;
            }
            continue;
        }
        if component.eq_ignore_ascii_case("cmd")
            || component.eq_ignore_ascii_case("super")
            || component.eq_ignore_ascii_case("win")
        {
            modifiers.platform = true;
            continue;
        }

        let mut key_str = component.to_string();
        if let Some(next) = components.peek() {
            if next.is_empty() && source.ends_with('-') {
                key = Some("-".to_owned());
                break;
            }
            if next.len() > 1 && next.starts_with('>') {
                key = Some(key_str);
                key_char = Some(next[1..].to_owned());
                components.next();
            } else {
                return Err(InvalidKeystrokeError {
                    keystroke: source.to_owned(),
                });
            }
            continue;
        }

        if component.len() == 1 && component.as_bytes()[0].is_ascii_uppercase() {
            modifiers.shift = true;
        }
        key_str.make_ascii_lowercase();
        key = Some(key_str);
    }

    key = key.or_else(|| {
        if std::mem::take(&mut modifiers.shift) {
            Some("shift".to_owned())
        } else if std::mem::take(&mut modifiers.control) {
            Some("control".to_owned())
        } else if std::mem::take(&mut modifiers.alt) {
            Some("alt".to_owned())
        } else if std::mem::take(&mut modifiers.platform) {
            Some("platform".to_owned())
        } else if std::mem::take(&mut modifiers.function) {
            Some("function".to_owned())
        } else {
            None
        }
    });

    let key = key.ok_or_else(|| InvalidKeystrokeError {
        keystroke: source.to_owned(),
    })?;
    Ok(Keystroke {
        modifiers,
        key,
        key_char,
    })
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
pub(crate) fn for_window(key: &Keystroke) -> bool {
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
