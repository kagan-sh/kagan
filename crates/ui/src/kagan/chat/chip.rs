use gpui::{App, ElementId, FocusHandle, InteractiveElement as _, Stateful, Styled as _};
use kg_kit::component::{ActiveTheme as _, h_flex};

// Permanent 1pt transparent border keeps keyboard focus from shifting layout by 1pt.
pub(super) fn interactive_chip(
    id: impl Into<ElementId>,
    focus: &FocusHandle,
    cx: &App,
) -> Stateful<gpui::Div> {
    let ring = cx.theme().ring;
    h_flex()
        .id(id)
        .cursor_pointer()
        .items_center()
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(move |chip| chip.border_color(ring))
        .track_focus(focus)
}
