use super::{for_window, is_known_key, parse_key};

#[test]
fn a_key_is_one_character_or_a_named_key() {
    for key in ["escape", "enter", "pagedown", "f12", ",", "a", "/"] {
        assert!(is_known_key(key), "{key} should be a key");
    }
    for key in ["notakey", "", "f99", "escap", "ab"] {
        assert!(!is_known_key(key), "{key} should not be a key");
    }
}

#[test]
fn the_window_takes_only_the_bare_control_keys_a_terminal_ignores() {
    for key in [
        "ctrl-tab",
        "ctrl-`",
        "ctrl-1",
        "ctrl-9",
        "ctrl-,",
        "ctrl-.",
        "ctrl-pageup",
        "ctrl-pagedown",
    ] {
        assert!(
            for_window(&parse_key(key).expect(key)),
            "{key} should be a window key"
        );
    }
    for key in ["ctrl-j", "ctrl-c", "ctrl-l", "j", "ctrl-m", "ctrl-u"] {
        assert!(
            !for_window(&parse_key(key).expect(key)),
            "{key} belongs to the program"
        );
    }
}

#[test]
fn every_named_key_parses_back_to_its_own_name() {
    for name in super::NAMED_KEYS {
        assert!(is_known_key(name), "{name} should be a key");
        assert_eq!(super::parse_key(name).unwrap().key, name);
    }
}

#[test]
fn every_modifier_word_a_person_types_is_a_key_name_gpui_reports() {
    for typed in ["ctrl", "alt", "cmd", "fn", "shift", "secondary"] {
        let key = super::parse_key(typed).unwrap_or_else(|error| panic!("{typed}: {error}"));
        assert!(is_known_key(&key.key), "{typed} parses to {}", key.key);
    }
}
