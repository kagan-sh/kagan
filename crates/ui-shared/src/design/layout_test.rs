use super::{COMPACT_MAX_WIDTH, KeyboardInset, LayoutClass, REGULAR_MIN_WIDTH, SafeArea};

#[test]
fn layout_classes_split_at_the_breakpoint() {
    assert_eq!(
        LayoutClass::from_width(COMPACT_MAX_WIDTH),
        LayoutClass::Compact
    );
    assert_eq!(
        LayoutClass::from_width(REGULAR_MIN_WIDTH),
        LayoutClass::Regular
    );
    assert_eq!(LayoutClass::default(), LayoutClass::Regular);
}

#[test]
fn safe_area_and_keyboard_defaults_are_clear() {
    assert_eq!(SafeArea::default(), SafeArea::ZERO);
    let hidden = KeyboardInset::default();
    assert_eq!(hidden, KeyboardInset::HIDDEN);
    assert!(!hidden.visible);
    assert!(KeyboardInset::new(42.).visible);
}
