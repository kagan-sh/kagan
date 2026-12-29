use crate::synthetic;

pub(crate) struct PersonAction(());

impl PersonAction {
    fn new() -> Self {
        Self(())
    }
}

pub(super) fn with_person_action<R>(run: impl FnOnce(&PersonAction) -> R) -> Option<R> {
    let action = person_action()?;
    Some(run(&action))
}

pub(super) fn person_action() -> Option<PersonAction> {
    if synthetic::is_synthetic() {
        synthetic::mark_person_blocked();
        return None;
    }
    Some(PersonAction::new())
}

#[cfg(any(test, feature = "test"))]
pub(crate) fn test_person_action() -> PersonAction {
    PersonAction::new()
}
