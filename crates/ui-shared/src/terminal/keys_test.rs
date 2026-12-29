use gpui::{Keystroke, Modifiers};
use kg_domain::KeyPlatform;

use super::bytes_on;

fn stroke(key: &str, modifiers: Modifiers) -> Keystroke {
    Keystroke {
        modifiers,
        key: key.into(),
        key_char: None,
    }
}

fn plain() -> Modifiers {
    Modifiers::default()
}

fn ctrl() -> Modifiers {
    Modifiers {
        control: true,
        ..Modifiers::default()
    }
}

#[test]
fn arrows_honor_application_cursor_mode_and_modifiers() {
    assert_eq!(
        bytes_on(&stroke("up", plain()), false, KeyPlatform::Mac).as_deref(),
        Some("\x1b[A")
    );
    assert_eq!(
        bytes_on(&stroke("up", plain()), true, KeyPlatform::Mac).as_deref(),
        Some("\x1bOA")
    );
    assert_eq!(
        bytes_on(&stroke("left", ctrl()), false, KeyPlatform::Linux).as_deref(),
        Some("\x1b[1;5D")
    );
}

#[test]
fn control_letters_and_named_keys_map_to_their_bytes() {
    let mut modifiers = ctrl();
    let mut key = stroke("a", modifiers);
    key.key_char = Some("a".into());
    assert_eq!(
        bytes_on(&key, false, KeyPlatform::Mac).as_deref(),
        Some("\x01")
    );
    modifiers = ctrl();
    assert_eq!(
        bytes_on(&stroke("c", modifiers), false, KeyPlatform::Mac).as_deref(),
        Some("\x03")
    );
    assert_eq!(
        bytes_on(&stroke("enter", plain()), false, KeyPlatform::Mac).as_deref(),
        Some("\r")
    );
    assert_eq!(
        bytes_on(&stroke("backspace", plain()), false, KeyPlatform::Mac).as_deref(),
        Some("\x7f")
    );
    assert_eq!(
        bytes_on(&stroke("escape", plain()), false, KeyPlatform::Mac).as_deref(),
        Some("\x1b")
    );
}

#[test]
fn platform_and_window_chords_are_left_to_the_window() {
    assert_eq!(
        bytes_on(
            &stroke(
                "c",
                Modifiers {
                    platform: true,
                    ..Modifiers::default()
                }
            ),
            false,
            KeyPlatform::Mac
        ),
        None
    );
    assert_eq!(
        bytes_on(
            &stroke(
                "c",
                Modifiers {
                    control: true,
                    shift: true,
                    ..Modifiers::default()
                }
            ),
            false,
            KeyPlatform::Linux
        ),
        None
    );
    assert_eq!(
        bytes_on(&stroke("c", ctrl()), false, KeyPlatform::Mac).as_deref(),
        Some("\x03")
    );
    assert_eq!(
        bytes_on(
            &stroke(
                "pageup",
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                }
            ),
            false,
            KeyPlatform::Mac
        ),
        None
    );
}
