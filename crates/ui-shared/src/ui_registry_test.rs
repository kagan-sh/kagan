use super::*;

#[test]
fn button_facts_start_enabled_and_unselected() {
    let facts = Facts::button("Save");
    assert_eq!(facts.role, gpui::Role::Button);
    assert_eq!(facts.name, "Save");
    assert!(facts.value.is_none());
    assert!(!facts.disabled);
    assert!(facts.selected.is_none());
    assert!(facts.focus.is_none());
    assert!(facts.hint.is_none());
}

#[test]
fn label_facts_keep_their_value_and_role() {
    let facts = Facts::label("Status", "Ready");
    assert_eq!(facts.role, gpui::Role::Label);
    assert_eq!(facts.name, "Status");
    assert_eq!(facts.value.as_deref(), Some("Ready"));
}
