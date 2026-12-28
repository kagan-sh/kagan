use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Styled,
    div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::{Icon, Sizable as _};
use kg_kit::icons::IconName;

use crate::ui_observe::UiObserveExt as _;

const CHECK: f32 = 16.;

/// The fill and the one `line` hairline a chosen row, card, tile or segment wears. Call it on the
/// element that fills, never on a wrapper whose padding would carry the fill outward.
pub trait ChoiceExt: Styled + Sized {
    fn chosen(self, cx: &App) -> Self {
        let (fill, edge) = colors(cx);
        self.bg(fill).border_1().border_color(edge)
    }
}

pub fn colors(cx: &App) -> (gpui::Hsla, gpui::Hsla) {
    let theme = cx.theme();
    if theme.mode.is_dark() {
        (theme.secondary, theme.border)
    } else {
        (theme.background, theme.muted_foreground)
    }
}

impl<E: Styled> ChoiceExt for E {}

/// The slot a check sits in, drawn whether or not the item is chosen, so choosing never moves
/// the item's neighbours.
#[must_use]
pub fn slot(mark: Option<AnyElement>) -> AnyElement {
    div()
        .w(px(CHECK))
        .h(px(CHECK))
        .flex()
        .flex_shrink_0()
        .children(mark)
        .into_any_element()
}

/// The 16-point check that ends a chosen item, in the body ink.
pub fn check(id: String, cx: &App) -> AnyElement {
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
