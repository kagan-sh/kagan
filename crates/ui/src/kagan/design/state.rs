use crate::kagan::Kagan;
use gpui::{Entity, FocusHandle, ScrollHandle, WeakEntity};
use kg_kit::component::input::InputState;

pub(in crate::kagan) struct Page {
    pub(super) stops: Vec<Stop>,
    pub(in crate::kagan) scroll: ScrollHandle,
    pub(in crate::kagan) kagan: WeakEntity<Kagan>,
    pub(super) field: Entity<InputState>,
    pub(super) error_field: Entity<InputState>,
    pub(super) search: Entity<InputState>,
}

pub(super) struct Stop {
    pub(super) focus: FocusHandle,
    // The body control whose bounds design-scroll holds; Close is in the header, so None.
    pub(super) reveal: Option<String>,
}
