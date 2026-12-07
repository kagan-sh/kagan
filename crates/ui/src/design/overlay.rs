//! The one layer shape behind thread search, the command list, the shortcut sheet and saved prompts.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div, px,
};

use super::{SpaceStep, TypeScale as _, scrim, space};
use crate::theme::radius_lg;
use crate::ui_observe::UiObserveExt as _;

/// The card's one width, narrow enough for the centre column to sit under it.
pub(crate) const WIDTH: f32 = 560.;
/// The card's distance from the window's top edge.
pub(crate) const TOP: f32 = 48.;

/// The card's frame: the popover fill, one hairline, and the sheet's radius, at the one width.
pub(crate) fn card(id: &'static str, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id(id)
        .w(px(WIDTH))
        .h_auto()
        .bg(cx.theme().popover)
        .rounded(px(radius_lg(cx)))
        .border_1()
        .border_color(cx.theme().border)
}

/// The window wash and the centred card that make an overlay read as a layer over the window.
pub(crate) fn frame(card: impl IntoElement, cx: &App) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .child(
            div()
                .id("overlay-scrim")
                .absolute()
                .inset_0()
                .bg(scrim(cx))
                .ui_container(),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(TOP))
                .child(card),
        )
        .into_any_element()
}

/// The layer's footer: `Escape closes` at the left, and the view's own controls at the right.
pub(crate) fn footer(trailing: Option<AnyElement>, cx: &App) -> AnyElement {
    let row = div()
        .id("overlay-footer")
        .flex()
        .items_center()
        .justify_between()
        .gap(px(space(SpaceStep::Sm, cx)))
        .p(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .type_small(cx)
                .text_color(cx.theme().muted_foreground)
                .child("Escape closes"),
        );
    row.children(trailing).into_any_element()
}
