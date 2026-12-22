use crate::kagan::search::SearchCard;
use crate::{
    design::{self, SpaceStep, geometry::composer as geo, space},
    theme::TypeScale as _,
    ui_observe::UiObserveExt as _,
    ui_registry::Facts,
};
use gpui::IntoElement as _;
use gpui::{
    AnyElement, App, Bounds, InteractiveElement as _, ParentElement as _, Pixels, Styled as _,
    Window, div, point, px, size,
};
use kg_domain::{ThreadOption, ThreadOptionValue};
use kg_kit::component::ActiveTheme as _;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan::chat) struct ProviderTab {
    pub(in crate::kagan::chat) command: String,
    pub(in crate::kagan::chat) label: String,
    pub(in crate::kagan::chat) current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan::chat) struct ModelEntry {
    pub(in crate::kagan::chat) provider: String,
    pub(in crate::kagan::chat) provider_label: String,
    pub(in crate::kagan::chat) current_provider: bool,
    pub(in crate::kagan::chat) value: Option<ThreadOptionValue>,
}

pub(in crate::kagan::chat) struct Menu {
    // The model group the field filters, when the agent offers one.
    pub(super) model: Option<ThreadOption>,
    pub(super) card: SearchCard<ModelEntry>,
    pub(super) stem: String,
    pub(super) label: String,
    pub(super) providers: Vec<ProviderTab>,
    pub(super) active_provider: String,
}

pub(super) const SEARCH: &str = "Search models";

// Clamped to the composer's column so a narrow pane never puts the card over the right sidebar.
pub(in crate::kagan::chat) fn place(window: &Window) -> Bounds<Pixels> {
    let whole = Bounds::new(point(px(0.), px(0.)), window.viewport_size());
    let Some(column) = crate::ui_registry::bounds(window, "chat-column") else {
        return whole;
    };
    Bounds::new(
        point(column.origin.x, whole.origin.y),
        size(column.size.width, whole.size.height),
    )
}

pub(in crate::kagan::chat) fn overlay(
    id: &'static str,
    cx: &App,
    children: Vec<AnyElement>,
) -> AnyElement {
    design::popover::card(id, design::popover::Width::Column, cx)
        .flex()
        .flex_col()
        .max_h(px(geo::OPTION_HEIGHT))
        .children(children)
        .ui_container()
        .into_any_element()
}

pub(in crate::kagan::chat) fn count_line(
    id: impl Into<gpui::ElementId>,
    name: &str,
    text: String,
    cx: &App,
) -> AnyElement {
    div()
        .id(id)
        .ui_observe_as(Facts::label(name.to_owned(), text.clone()))
        .px(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}
