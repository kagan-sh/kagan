//! The one card the composer's menus wear: the `+` list, the mode list, the model list, and the
//! `/` and `@` lists.
#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: theme converts core colors until W2/W5 replaces the palette"
)]

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, BoxShadow, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, ScrollHandle, StatefulInteractiveElement as _, Styled as _, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::scroll::ScrollableElement as _;
use kg_kit::component::v_flex;

use super::{SpaceStep, fixed, palette_tokens, space, token_color};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(crate) struct PopoverTrigger<E>(pub(crate) E);

impl<E> kg_kit::component::Selectable for PopoverTrigger<E> {
    fn selected(self, _: bool) -> Self {
        self
    }

    fn is_selected(&self) -> bool {
        false
    }
}

impl<E: IntoElement + 'static> IntoElement for PopoverTrigger<E> {
    type Element = E::Element;

    fn into_element(self) -> Self::Element {
        self.0.into_element()
    }
}

/// The two small menus, `+` and the mode list.
pub(crate) const NARROW: f32 = 320.;
/// The model list, which needs room for a name and its description.
pub(crate) const MODEL: f32 = 480.;
/// The activity log: a mark, a thread title, what happened, and how long ago.
pub(crate) const LOG: f32 = 360.;

/// How wide a menu opens: its own width, or the composer's column.
#[derive(Clone, Copy)]
pub(crate) enum Width {
    At(f32),
    Column,
}

pub(crate) fn elevation(_cx: &App) -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(6.), gpui::hsla(0., 0., 0., 0.28))
            .blur_radius(px(8.))
            .spread_radius(px(-2.)),
        BoxShadow::new(px(0.), px(2.), gpui::hsla(0., 0., 0., 0.24))
            .blur_radius(px(3.))
            .spread_radius(px(-1.)),
    ]
}

/// The card a menu under the box wears: the popover fill, one hairline, the box's radius, and its
/// 8-point inset.
pub(crate) fn card(id: &'static str, width: Width, cx: &App) -> gpui::Stateful<gpui::Div> {
    let card = div()
        .id(id)
        .bg(cx.theme().popover)
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .shadow(elevation(cx))
        .p(px(space(SpaceStep::Sm, cx)));
    match width {
        Width::At(width) => card.w(px(width)),
        Width::Column => card.w_full(),
    }
}

/// The commit fill, which a switch that is on takes.
pub(crate) fn action(cx: &App) -> Hsla {
    let palette = palette_tokens(cx);
    token_color(palette.action.unwrap_or(palette.ink))
}

/// A switch's two states.
#[derive(Clone, Copy)]
pub(crate) enum Switch {
    Off,
    On,
}

/// An on/off switch: `action` track with a `bg` knob when on, `line` track with a `muted` knob off.
pub(crate) fn switch(state: Switch, cx: &App) -> AnyElement {
    let on = matches!(state, Switch::On);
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
        .when(on, gpui::Styled::justify_end)
        .child(div().size(px(12.)).rounded(px(999.)).bg(knob))
        .into_any_element()
}

/// Which edge of a list a fade sits on.
#[derive(Clone, Copy)]
pub(crate) enum Edge {
    Top,
    Bottom,
}

// The 16-point fade a cut edge takes, into the card's own fill. The caller positions it.
pub(crate) fn fade(edge: Edge, cx: &App) -> gpui::Div {
    fade_on(edge, cx.theme().popover, cx)
}

// The same fade into a surface of the caller's own, such as a page's background.
pub(crate) fn fade_on(edge: Edge, fill: gpui::Hsla, cx: &App) -> gpui::Div {
    let top = matches!(edge, Edge::Top);
    let bg = fill;
    let (start, end) = if top {
        (bg, bg.opacity(0.))
    } else {
        (bg.opacity(0.), bg)
    };
    div()
        .h(px(space(SpaceStep::Lg, cx)))
        .bg(gpui::linear_gradient(
            180.,
            gpui::linear_color_stop(start, 0.),
            gpui::linear_color_stop(end, 1.),
        ))
}

pub(crate) fn empty_row(id: &'static str, name: &str, text: String, cx: &App) -> AnyElement {
    div()
        .id(id)
        .ui_observe_as(Facts::label(name.to_owned(), text.clone()))
        .px(px(space(SpaceStep::Sm, cx)))
        .py(px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

#[derive(Default)]
pub(crate) struct ListOptions {
    pub(crate) min_h: Option<Pixels>,
    pub(crate) pad_right: Option<Pixels>,
    pub(crate) fade_ids: Option<(&'static str, &'static str)>,
    pub(crate) facts: Option<Facts>,
}

pub(crate) fn scrolled_list(
    id: &'static str,
    scroll: &ScrollHandle,
    max_h: Pixels,
    rows: Vec<AnyElement>,
    fill: Hsla,
    cx: &App,
) -> gpui::Div {
    scrolled_list_with(id, scroll, max_h, rows, fill, ListOptions::default(), cx)
}

pub(crate) fn scrolled_list_with(
    id: &'static str,
    scroll: &ScrollHandle,
    max_h: Pixels,
    rows: Vec<AnyElement>,
    fill: Hsla,
    options: ListOptions,
    cx: &App,
) -> gpui::Div {
    let ListOptions {
        min_h,
        pad_right,
        fade_ids,
        facts,
    } = options;
    let (above, below) = cut_edges(scroll.offset().y, scroll.max_offset().y);
    let list = v_flex().id(id).w_full().max_h(max_h);
    let list = if let Some(min_h) = min_h {
        list.min_h(min_h)
    } else {
        list
    };
    let list = if let Some(pad_right) = pad_right {
        list.pr(pad_right)
    } else {
        list
    };
    let list = list
        .track_scroll(scroll)
        .overflow_y_scroll()
        .children(rows)
        .vertical_scrollbar(scroll);
    let list = match facts {
        Some(facts) => list.ui_report_as(facts).into_any_element(),
        None => list.ui_container().into_any_element(),
    };
    let (top_id, bottom_id) = fade_ids.unzip();
    let edge_fade = |edge: Edge, id: Option<&'static str>| {
        let fade = fade_on(edge, fill, cx);
        let pos = |d: gpui::Div| {
            let d = d.absolute().left_0().right_0();
            if matches!(edge, Edge::Top) {
                d.top_0()
            } else {
                d.bottom_0()
            }
        };
        match id {
            Some(id) => pos(div())
                .id(id)
                .ui_container()
                .child(fade)
                .into_any_element(),
            None => pos(fade).into_any_element(),
        }
    };
    div()
        .relative()
        .child(list)
        .when(above, |w| w.child(edge_fade(Edge::Top, top_id)))
        .when(below, |w| w.child(edge_fade(Edge::Bottom, bottom_id)))
}

fn cut_edges(offset: Pixels, max: Pixels) -> (bool, bool) {
    let slack = px(fixed::SCROLL_EDGE);
    (offset < -slack, offset > -max + slack)
}

#[cfg(test)]
mod tests {
    use super::cut_edges;
    use gpui::px;

    #[test]
    fn a_fractional_nudge_at_either_edge_draws_no_fade() {
        assert_eq!(cut_edges(px(0.), px(0.)), (false, false));
        assert_eq!(cut_edges(px(-0.5), px(0.)), (false, false));
        assert_eq!(cut_edges(px(-120.), px(120.)), (true, false));
        assert_eq!(cut_edges(px(-119.5), px(120.)), (true, false));
        assert_eq!(cut_edges(px(-118.), px(120.)), (true, true));
    }
}
