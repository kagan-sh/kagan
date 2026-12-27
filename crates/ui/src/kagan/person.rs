use crate::synthetic;

pub(crate) struct PersonAction(());

impl PersonAction {
    fn new() -> Self {
        Self(())
    }
}

pub(super) fn with_person_action<R>(run: impl FnOnce(&PersonAction) -> R) -> Option<R> {
    if synthetic::is_synthetic() {
        synthetic::mark_person_blocked();
        return None;
    }
    let action = PersonAction::new();
    Some(run(&action))
}

#[cfg(test)]
pub(crate) fn test_person_action() -> PersonAction {
    PersonAction::new()
}
