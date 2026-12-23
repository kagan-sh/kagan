use gpui::{DismissEvent, Entity, EventEmitter, FocusHandle, ScrollHandle};
use kg_kit::component::input::InputState;

pub(in crate::kagan) struct Page {
    pub(super) stops: Vec<Stop>,
    pub(in crate::kagan) scroll: ScrollHandle,
    pub(super) field: Entity<InputState>,
    pub(super) error_field: Entity<InputState>,
    pub(super) search: Entity<InputState>,
}

impl EventEmitter<DismissEvent> for Page {}

pub(super) struct Stop {
    pub(super) focus: FocusHandle,
    // The body control whose bounds design-scroll holds; Close is in the header, so None.
    pub(super) reveal: Option<String>,
}
