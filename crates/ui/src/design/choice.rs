//! The quiet selection: a `raised` fill, one hairline, and a 16-point ink check. The ember is
//! the next step alone, so nothing chosen is drawn in it.

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Styled,
    div, px,
};

use crate::ui_observe::UiObserveExt as _;

/// The check's slot, in points.
const CHECK: f32 = 16.;

/// The fill and the one `line` hairline a chosen row, card, tile or segment wears. Call it on the
/// element that fills, never on a wrapper whose padding would carry the fill outward.
pub(crate) trait ChoiceExt: Styled + Sized {
    fn chosen(self, cx: &App) -> Self {
        self.bg(cx.theme().secondary)
            .border_1()
            .border_color(cx.theme().border)
    }
}

impl<E: Styled> ChoiceExt for E {}

/// The slot a check sits in, drawn whether or not the item is chosen, so choosing never moves
/// the item's neighbours.
pub(crate) fn slot(mark: Option<AnyElement>) -> AnyElement {
    div()
        .w(px(CHECK))
        .h(px(CHECK))
        .flex()
        .flex_shrink_0()
        .children(mark)
        .into_any_element()
}

/// The 16-point check that ends a chosen item, in the body ink.
pub(crate) fn check(id: String, cx: &App) -> AnyElement {
    div()
        .id(ElementId::Name(id.into()))
        .ui_container()
        .size(px(CHECK))
        .flex()
        .flex_shrink_0()
        .child(
            Icon::new(IconName::Check)
                .xsmall()
                .text_color(cx.theme().foreground),
        )
        .into_any_element()
}
