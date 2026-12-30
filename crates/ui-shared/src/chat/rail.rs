use crate::chat::part::model::{Row, RowKind};
use crate::design::geometry::{chat as geo, composer};
use crate::design::{Diamond, SpaceStep, fixed, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::Role;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::tooltip::Tooltip;
use std::rc::Rc;

const SNIPPET_CHARS: usize = 80;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MessageMark {
    pub key: u64,
    pub index: usize,
    pub label: SharedString,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Previous,
    Next,
}

#[derive(Debug)]
pub struct Plot<'a> {
    pub first: &'a MessageMark,
    pub count: usize,
    pub top: f32,
}

#[must_use]
pub fn user_marks(rows: &[Rc<Row>]) -> Vec<MessageMark> {
    rows.iter()
        .enumerate()
        .filter_map(|(index, row)| match &row.kind {
            RowKind::Message {
                role: Role::User,
                text,
                ..
            } => Some(MessageMark {
                key: row.id,
                index,
                label: snippet(text),
            }),
            _ => None,
        })
        .collect()
}

fn snippet(text: &str) -> SharedString {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("Message");
    let mut chars = line.chars();
    let head: String = chars.by_ref().take(SNIPPET_CHARS).collect();
    if chars.next().is_some() {
        format!("{head}…").into()
    } else {
        head.into()
    }
}

#[must_use]
pub fn active_mark(marks: &[MessageMark], top_index: usize) -> Option<u64> {
    marks
        .iter()
        .rfind(|mark| mark.index <= top_index)
        .or_else(|| marks.first())
        .map(|mark| mark.key)
}

#[must_use]
pub fn step_mark(marks: &[MessageMark], top_index: usize, step: Step) -> Option<usize> {
    match step {
        Step::Next => marks
            .iter()
            .find(|mark| mark.index > top_index)
            .map(|mark| mark.index),
        Step::Previous => marks
            .iter()
            .rfind(|mark| mark.index < top_index)
            .map(|mark| mark.index),
    }
}

#[must_use]
pub fn fits_width(row_width: Option<f32>) -> bool {
    let Some(width) = row_width else {
        return false;
    };
    let total = width + 2. * geo::TRANSCRIPT_ROW_INSET;
    let margin = (total - composer::COLUMN) / 2.;
    margin >= geo::RAIL_AIM + geo::RAIL_BAND
}

#[must_use]
pub fn plot<'a>(marks: &'a [MessageMark], rows: usize, span: f32) -> Vec<Plot<'a>> {
    let mut plots: Vec<Plot<'a>> = Vec::new();
    for mark in marks {
        let top = (span * share(mark.index, rows)).min((span - geo::RAIL_TICK).max(0.));
        match plots.last_mut() {
            Some(plot) if top - plot.top < geo::RAIL_GAP => plot.count += 1,
            _ => plots.push(Plot {
                first: mark,
                count: 1,
                top,
            }),
        }
    }
    plots
}

#[must_use]
pub fn share(index: usize, rows: usize) -> f32 {
    let total = rows.max(1);
    let scaled = index.min(total).saturating_mul(usize::from(u16::MAX)) / total;
    f32::from(u16::try_from(scaled).unwrap_or(u16::MAX)) / f32::from(u16::MAX)
}

#[must_use]
pub fn render(
    marks: &[MessageMark],
    rows: usize,
    active: Option<u64>,
    track_height: f32,
    on_jump: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let inset = space(SpaceStep::Sm, cx);
    let span = track_height - 2. * inset;
    if marks.is_empty() || span <= geo::RAIL_TICK {
        return None;
    }
    let plots = plot(marks, rows, span);
    let mut band = div()
        .id("chat-rail")
        .ui_observe_as(Facts {
            value: Some(SharedString::from(format!("{} marks", plots.len()))),
            ..Facts::button("Messages in this thread")
        })
        .absolute()
        .top_0()
        .bottom_0()
        .right(px(geo::RAIL_AIM))
        .w(px(geo::RAIL_BAND))
        .child(
            div()
                .id("chat-rail-line")
                .ui_container()
                .absolute()
                .top(px(inset))
                .bottom(px(inset))
                .right(px(geo::RAIL_INSET - geo::RAIL_AIM))
                .w(px(fixed::HAIRLINE))
                .bg(cx.theme().border),
        );
    for entry in &plots {
        band = band.child(tick(entry, inset, active, on_jump.clone(), cx));
    }
    Some(
        band.child(bar(marks, rows, active, inset, span, cx))
            .into_any_element(),
    )
}

fn tick(
    plot: &Plot<'_>,
    inset: f32,
    active: Option<u64>,
    on_jump: impl Fn(usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let count = plot.count;
    let label: SharedString = if count == 1 {
        plot.first.label.clone()
    } else {
        format!("{count} messages").into()
    };
    let key = plot.first.key;
    let index = plot.first.index;
    let top = inset + plot.top - (geo::RAIL_GAP - geo::RAIL_TICK) / 2.;
    let picked = active == Some(key);
    let tooltip = label.clone();
    div()
        .id(ElementId::Name(format!("chat-rail-tick-band-{key}").into()))
        .ui_container()
        .absolute()
        .top(px(top))
        .left_0()
        .w(px(geo::RAIL_BAND))
        .h(px(geo::RAIL_GAP))
        .cursor_pointer()
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .on_click(move |_, window, cx| on_jump(index, window, cx))
        .child(
            div()
                .id(ElementId::Name(format!("chat-rail-tick-{key}").into()))
                .ui_observe_as(Facts {
                    selected: Some(picked),
                    ..Facts::button(label)
                })
                .absolute()
                .top(px((geo::RAIL_GAP - geo::RAIL_TICK) / 2.))
                .right(px(geo::RAIL_INSET - geo::RAIL_AIM - geo::RAIL_TICK / 2.))
                .child(Diamond::Ran.mark(geo::RAIL_TICK, cx)),
        )
        .into_any_element()
}

fn bar(
    marks: &[MessageMark],
    rows: usize,
    active: Option<u64>,
    inset: f32,
    span: f32,
    cx: &App,
) -> AnyElement {
    let index = active
        .and_then(|key| marks.iter().find(|mark| mark.key == key))
        .map_or(0, |mark| mark.index);
    let top = inset + (span * share(index, rows)).min((span - geo::RAIL_GAP).max(0.));
    div()
        .id("chat-rail-in-view")
        .ui_observe_as(Facts::label("Message in view", "in view"))
        .absolute()
        .top(px(top))
        .right(px(geo::RAIL_INSET
            - geo::RAIL_AIM
            - (geo::RAIL_BAR - fixed::HAIRLINE) / 2.))
        .h(px(fixed::GAP_TIGHT))
        .w(px(geo::RAIL_BAR))
        .rounded(px(fixed::GAP_TIGHT / 2.))
        .bg(cx.theme().foreground)
        .into_any_element()
}
