use std::ops::Range;
use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Div, ElementId, HighlightStyle, Hsla,
    IntoElement, Styled as _, StyledText, px,
};

use super::seal::SEAL_TURN;

const EMBER_SWEEP: Duration = Duration::from_millis(2200);
const EMBER_MIX: f32 = 0.18;
const SHEEN_BAND: f32 = 0.35;
const SETTLE_LIFT: f32 = 3.;
const RAIL_QUIET: f32 = 0.32;
const RAIL_PEAK: f32 = 0.55;
const RAIL_STILL: f32 = 0.45;
pub(crate) const SETTLE: Duration = Duration::from_millis(150);

pub(crate) fn busy_label(label: String, base: Hsla, ink: Hsla, cx: &App) -> AnyElement {
    if cx.reduce_motion() {
        return label.into_any_element();
    }
    let sweep = Animation::new(EMBER_SWEEP).repeat_synced();
    StyledText::new(label.clone())
        .with_animation("ember-sheen", sweep, move |_, delta| {
            StyledText::new(label.clone())
                .with_highlights(ember_highlights(&label, base, ink, delta))
        })
        .into_any_element()
}

pub(crate) fn sheen_weight(index: usize, count: usize, delta: f32) -> f32 {
    if count == 0 {
        return 0.;
    }
    let count = u16::try_from(count).unwrap_or(u16::MAX);
    let index = u16::try_from(index)
        .unwrap_or(u16::MAX)
        .min(count.saturating_sub(1));
    let pos = (f32::from(index) + 0.5) / f32::from(count);
    let sweep = delta.clamp(0., 1.) * 1.7 - SHEEN_BAND;
    ((SHEEN_BAND - (pos - sweep).abs()) / SHEEN_BAND).clamp(0., 1.)
}

pub(crate) fn ember_highlights(
    label: &str,
    base: Hsla,
    ink: Hsla,
    delta: f32,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let count = label.chars().count();
    label
        .char_indices()
        .enumerate()
        .map(|(index, (start, ch))| {
            let weight = sheen_weight(index, count, delta);
            (
                start..start + ch.len_utf8(),
                HighlightStyle {
                    color: Some(base.blend(ink.opacity(weight * EMBER_MIX))),
                    ..HighlightStyle::default()
                },
            )
        })
        .collect()
}

pub(crate) fn rail_alpha(delta: f32) -> f32 {
    let breath = 0.5 - 0.5 * (delta * std::f32::consts::TAU).cos();
    RAIL_QUIET + (RAIL_PEAK - RAIL_QUIET) * breath
}

pub(crate) fn rail_body(id: ElementId, body: Div, color: Hsla, cx: &App) -> AnyElement {
    let body = body.border_l_1();
    if cx.reduce_motion() {
        return body
            .border_color(color.opacity(RAIL_STILL))
            .into_any_element();
    }
    let breathe = Animation::new(SEAL_TURN).repeat_synced();
    body.with_animation(id, breathe, move |body, delta| {
        body.border_color(color.opacity(rail_alpha(delta)))
    })
    .into_any_element()
}

pub(crate) fn settle_row(id: ElementId, row: Div, cx: &App) -> AnyElement {
    if cx.reduce_motion() {
        return row.into_any_element();
    }
    row.with_animation(
        id,
        Animation::new(SETTLE).with_easing(|delta| 1. - (1. - delta).powi(3)),
        |row, delta| {
            row.relative()
                .top(px(SETTLE_LIFT * (1. - delta)))
                .opacity(delta)
        },
    )
    .into_any_element()
}
