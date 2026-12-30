pub mod body;
pub mod composer;
pub mod host;
pub mod kind;
pub mod message;
pub mod part;
pub mod rail;
pub mod search;
pub mod work;
pub mod ids {
    const PARTS: u32 = 1 << 20;
    #[must_use]
    pub fn order(row: u64, place: u32, part: u32) -> u64 {
        (row.saturating_mul(2).saturating_add(u64::from(place)))
            .saturating_mul(u64::from(PARTS))
            .saturating_add(u64::from(part.min(PARTS - 1)))
    }
    #[must_use]
    pub fn named(part: &'static str, id: impl std::fmt::Display) -> gpui::ElementId {
        gpui::ElementId::Name(format!("chat-{part}-{id}").into())
    }
}
pub mod chip {
    use gpui::{App, ElementId, FocusHandle, InteractiveElement as _, Stateful, Styled as _};
    use kg_kit::component::{ActiveTheme as _, h_flex};
    #[must_use]
    pub fn interactive_chip(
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
}
#[cfg(test)]
#[path = "chat_test.rs"]
mod tests;
