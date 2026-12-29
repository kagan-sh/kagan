use super::SoftKey;

#[test]
fn every_soft_key_names_itself_and_maps_to_terminal_bytes() {
    assert_eq!(SoftKey::Esc.label(), "Esc");
    assert_eq!(SoftKey::Tab.label(), "Tab");
    assert_eq!(SoftKey::Ctrl.label(), "Ctrl");
    assert_eq!(SoftKey::Up.label(), "↑");
    assert_eq!(SoftKey::Down.label(), "↓");
    assert_eq!(SoftKey::Left.label(), "←");
    assert_eq!(SoftKey::Right.label(), "→");
    assert_eq!(SoftKey::Esc.bytes(false, false).as_deref(), Some("\x1b"));
    assert_eq!(SoftKey::Tab.bytes(false, false).as_deref(), Some("\t"));
    assert_eq!(SoftKey::Ctrl.bytes(false, false), None);
    assert_eq!(SoftKey::Up.bytes(false, false).as_deref(), Some("\x1b[A"));
    assert_eq!(SoftKey::Up.bytes(false, true).as_deref(), Some("\x1bOA"));
    assert_eq!(
        SoftKey::Left.bytes(true, false).as_deref(),
        Some("\x1b[1;5D")
    );
    assert_eq!(
        SoftKey::Down.bytes(true, true).as_deref(),
        Some("\x1b[1;5B")
    );
    assert_eq!(SoftKey::Right.bytes(false, true).as_deref(), Some("\x1bOC"));
}
