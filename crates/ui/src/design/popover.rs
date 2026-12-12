//! The one card the composer's menus wear: the `+` list, the mode list, the model list, and the
//! `/` and `@` lists.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{SpaceStep, fixed, palette_tokens, space, token_color};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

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
        .when(on, gpui_kit::Styled::justify_end)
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
pub(crate) fn fade(edge: Edge, cx: &App) -> gpui_kit::Div {
    fade_on(edge, cx.theme().popover, cx)
}

// The same fade into a surface of the caller's own, such as a page's background.
pub(crate) fn fade_on(edge: Edge, fill: gpui_kit::Hsla, cx: &App) -> gpui_kit::Div {
    let top = matches!(edge, Edge::Top);
    let bg = fill;
    let (start, end) = if top {
        (bg, bg.opacity(0.))
    } else {
        (bg.opacity(0.), bg)
    };
    div()
        .h(px(space(SpaceStep::Lg, cx)))
        .bg(gpui_kit::linear_gradient(
            180.,
            gpui_kit::linear_color_stop(start, 0.),
            gpui_kit::linear_color_stop(end, 1.),
        ))
}

#[derive(IntoElement)]
pub(crate) struct ScrolledList {
    id: &'static str,
    scroll: ScrollHandle,
    max_h: Pixels,
    min_h: Pixels,
    pad_right: Pixels,
    rows: Vec<AnyElement>,
    fill: Hsla,
    fade_top_id: Option<&'static str>,
    fade_bottom_id: Option<&'static str>,
    facts: Option<Facts>,
}

impl ScrolledList {
    pub(crate) fn min_h(mut self, min_h: Pixels) -> Self {
        self.min_h = min_h;
        self
    }

    pub(crate) fn pad_right(mut self, pad_right: Pixels) -> Self {
        self.pad_right = pad_right;
        self
    }

    pub(crate) fn fade_ids(mut self, top: &'static str, bottom: &'static str) -> Self {
        self.fade_top_id = Some(top);
        self.fade_bottom_id = Some(bottom);
        self
    }

    pub(crate) fn facts(mut self, facts: Facts) -> Self {
        self.facts = Some(facts);
        self
    }
}

pub(crate) fn scrolled_list(
    id: &'static str,
    scroll: &ScrollHandle,
    max_h: Pixels,
    rows: Vec<AnyElement>,
    fill: Hsla,
    _cx: &App,
) -> ScrolledList {
    ScrolledList {
        id,
        scroll: scroll.clone(),
        max_h,
        min_h: px(0.),
        pad_right: px(0.),
        rows,
        fill,
        fade_top_id: None,
        fade_bottom_id: None,
        facts: None,
    }
}

impl RenderOnce for ScrolledList {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let offset = self.scroll.offset().y;
        let above = offset < px(0.);
        let below = offset > -self.scroll.max_offset().y + px(fixed::SCROLL_EDGE);
        let list = v_flex()
            .id(self.id)
            .w_full()
            .max_h(self.max_h)
            .when(self.min_h > px(0.), |list| list.min_h(self.min_h))
            .when(self.pad_right > px(0.), |list| list.pr(self.pad_right))
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .children(self.rows)
            .vertical_scrollbar(&self.scroll);
        let list = if let Some(facts) = self.facts {
            list.ui_report_as(facts).into_any_element()
        } else {
            list.ui_container().into_any_element()
        };
        let edge_fade = |edge: Edge, id: Option<&'static str>| {
            let mut overlay = fade_on(edge, self.fill, cx).absolute().left_0().right_0();
            overlay = match edge {
                Edge::Top => overlay.top_0(),
                Edge::Bottom => overlay.bottom_0(),
            };
            if let Some(id) = id {
                div()
                    .id(id)
                    .ui_container()
                    .absolute()
                    .left_0()
                    .right_0()
                    .when(matches!(edge, Edge::Top), gpui_kit::Styled::top_0)
                    .when(matches!(edge, Edge::Bottom), gpui_kit::Styled::bottom_0)
                    .child(fade_on(edge, self.fill, cx))
                    .into_any_element()
            } else {
                overlay.into_any_element()
            }
        };
        div()
            .relative()
            .child(list)
            .when(above, |wrap| {
                wrap.child(edge_fade(Edge::Top, self.fade_top_id))
            })
            .when(below, |wrap| {
                wrap.child(edge_fade(Edge::Bottom, self.fade_bottom_id))
            })
    }
}
