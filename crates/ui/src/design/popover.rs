//! The one card the composer's menus wear: the `+` list, the mode list, the model list, and the
//! `/` and `@` lists.

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    div, px,
};

use super::{SpaceStep, palette_tokens, space, token_color};

/// One line's row.
pub(crate) const ROW_ONE_LINE: f32 = 28.;
/// A row that holds a name over its description.
pub(crate) const ROW_TWO_LINE: f32 = 44.;

/// The two small menus, `+` and the mode list.
pub(crate) const NARROW: f32 = 320.;
/// The model list, which needs room for a name and its description.
pub(crate) const MODEL: f32 = 480.;

/// How wide a menu opens: its own width, or the composer's column.
#[derive(Clone, Copy)]
pub(crate) enum Width {
    At(f32),
    Column,
}

/// The card a menu under the box wears: the popover fill, one hairline, the box's radius, and its
/// 8-point inset.
pub(crate) fn card(id: &'static str, width: Width, cx: &App) -> gpui_kit::Stateful<gpui_kit::Div> {
    let card = div()
        .id(id)
        .bg(cx.theme().popover)
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .p(px(space(SpaceStep::Sm, cx)));
    match width {
        Width::At(width) => card.w(px(width)),
        Width::Column => card.w_full(),
    }
}

/// The fill a chosen row takes.
pub(crate) fn chosen(cx: &App) -> Hsla {
    cx.theme().secondary
}

/// The check at a chosen row's right end.
pub(crate) fn check(cx: &App) -> AnyElement {
    div()
        .w(px(16.))
        .flex()
        .flex_shrink_0()
        .justify_end()
        .child(
            Icon::new(IconName::Check)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .into_any_element()
}

/// The commit fill, which a switch that is on takes.
pub(crate) fn action(cx: &App) -> Hsla {
    let palette = palette_tokens(cx);
    token_color(palette.action.unwrap_or(palette.ink))
}

/// An on/off switch: `action` track with a `bg` knob when on, `line` track with a `muted` knob off.
pub(crate) fn switch(on: bool, cx: &App) -> AnyElement {
    let (track, knob) = if on {
        (action(cx), cx.theme().background)
    } else {
        (cx.theme().border, cx.theme().muted_foreground)
    };
    div()
        .w(px(28.))
        .h(px(16.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .p(px(2.))
        .rounded(px(999.))
        .bg(track)
        .when(on, gpui_kit::Styled::justify_end)
        .child(div().size(px(12.)).rounded(px(999.)).bg(knob))
        .into_any_element()
}
