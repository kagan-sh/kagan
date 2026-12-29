use gpui::{Action, ClickEvent, KeyDownEvent};
use kg_kit::component::input::InputEvent;

use crate::synthetic;

pub(crate) struct PersonAction(());

impl PersonAction {
    fn allowed() -> Option<Self> {
        if synthetic::is_synthetic() {
            synthetic::mark_person_blocked();
            return None;
        }
        Some(Self(()))
    }

    pub(in crate::kagan) fn from_click(_: &ClickEvent) -> Option<Self> {
        Self::allowed()
    }

    pub(in crate::kagan) fn from_key(_: &KeyDownEvent) -> Option<Self> {
        Self::allowed()
    }

    pub(in crate::kagan) fn from_action<A: Action>(_: &A) -> Option<Self> {
        Self::allowed()
    }

    pub(in crate::kagan) fn from_input_event(_: &InputEvent) -> Option<Self> {
        Self::allowed()
    }

    pub(in crate::kagan) fn from_picker_start(_: &crate::kagan::picker::Start) -> Option<Self> {
        Self::allowed()
    }

    pub(in crate::kagan) fn from_picker_close(_: &crate::kagan::picker::Close) -> Option<Self> {
        Self::allowed()
    }
}

#[cfg(any(test, feature = "test"))]
pub(crate) fn test_person_action() -> PersonAction {
    PersonAction(())
}
