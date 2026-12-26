//! The one layer shape behind thread search, the command list, the shortcut sheet and saved prompts.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div, px,
};
use kg_kit::component::ActiveTheme as _;

use super::{SpaceStep, TypeScale as _, scrim, space};
use crate::theme::radius;
use crate::ui_observe::UiObserveExt as _;

/// The card's one width, narrow enough for the centre column to sit under it.
pub(crate) const WIDTH: f32 = 560.;
/// The card's distance from the window's top edge.
pub(crate) const TOP: f32 = 48.;
pub(crate) const GROUP_HEADER: f32 = 24.;

pub(crate) fn list_fade(groups: usize, rows: impl IntoIterator<Item = f32>) -> Fade {
    let height = GROUP_HEADER * f32::from(u16::try_from(groups).unwrap_or(u16::MAX))
        + rows.into_iter().sum::<f32>();
    if height > super::geometry::pages::COMMAND_HEIGHT {
        Fade::Cut
    } else {
        Fade::None
    }
}

/// The card's frame: the popover fill, one hairline, and the sheet's radius, at the one width.
pub(crate) fn card(id: &'static str, cx: &App) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w(px(WIDTH))
        .h_auto()
        .bg(cx.theme().popover)
        .rounded(px(radius(cx)))
        .border_1()
        .border_color(cx.theme().border)
        .shadow(super::popover::elevation(cx))
}

/// The window wash and the centred card that make an overlay read as a layer over the window.
/// `top` is where the card's 48-point inset starts: the window body's top, below the title bar.
pub(crate) fn frame(card: impl IntoElement, top: gpui::Pixels, cx: &App) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .child(
            div()
                .id("overlay-scrim")
                .absolute()
                .inset_0()
                .occlude()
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
                .pt(top + px(TOP))
                .child(card),
        )
        .into_any_element()
}

/// Whether a list runs past its cap, so its footer shows the cut-row fade.
#[derive(Clone, Copy)]
pub(crate) enum Fade {
    Cut,
    None,
}

/// The layer's footer: `Escape closes` at the left, the view's own controls at the right, and,
/// while more rows follow, the popover's 16-point fade over the row it cuts.
pub(crate) fn footer(trailing: Option<AnyElement>, fade: Fade, cx: &App) -> AnyElement {
    let fade = matches!(fade, Fade::Cut);
    let row = div()
        .id("overlay-footer")
        .ui_container()
        .relative()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(space(SpaceStep::Sm, cx)))
        .p(px(space(SpaceStep::Sm, cx)))
        .when(fade, |row| {
            row.child(
                div()
                    .id("overlay-fade")
                    .ui_container()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(-space(SpaceStep::Lg, cx)))
                    .child(super::popover::fade(super::popover::Edge::Bottom, cx)),
            )
        })
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child("↑↓ navigate · ↵ open · Esc closes"),
        );
    row.children(trailing).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Fade, GROUP_HEADER, list_fade};
    use crate::design::ROW_ONE_LINE;
    use crate::design::geometry::pages::COMMAND_HEIGHT;

    #[test]
    fn list_fade_cuts_only_when_rows_overflow() {
        let mut rows = 0;
        let mut used = 0.;
        while used + ROW_ONE_LINE <= COMMAND_HEIGHT - GROUP_HEADER {
            used += ROW_ONE_LINE;
            rows += 1;
        }
        assert!(matches!(
            list_fade(1, std::iter::repeat_n(ROW_ONE_LINE, rows)),
            Fade::None
        ));
        assert!(matches!(
            list_fade(1, std::iter::repeat_n(ROW_ONE_LINE, rows + 1)),
            Fade::Cut
        ));
    }
}
