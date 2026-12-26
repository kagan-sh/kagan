use std::ops::Range;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, BoxShadow, Div, ElementId, HighlightStyle, Hsla,
    IntoElement, ParentElement as _, SharedString, Styled as _, StyledText, div, px,
};
use kg_kit::component::ActiveTheme as _;

use crate::design::geometry::chat as geo;
use crate::theme::{Tone, ambient, row_height};

const EMBER_SWEEP: Duration = Duration::from_millis(1900);
const SHEEN_BAND: f32 = 0.38;
const SETTLE_LIFT: f32 = 3.;
const RAIL_QUIET: f32 = 0.32;
const RAIL_PEAK: f32 = 0.55;
const RAIL_STILL: f32 = 0.45;
const CORE_QUIET: f32 = 0.42;
const CORE_PEAK: f32 = 0.95;
const NODE_GLOW_QUIET: f32 = 0.18;
const NODE_GLOW_PEAK: f32 = 0.5;
const NODE_GLOW_STILL: f32 = 0.32;
pub(crate) const SETTLE: Duration = Duration::from_millis(150);

pub(crate) fn busy_label(
    id: ElementId,
    label: impl Into<SharedString>,
    base: Hsla,
    ink: Hsla,
    cx: &App,
) -> AnyElement {
    let label: SharedString = label.into();
    if cx.reduce_motion() {
        return label.into_any_element();
    }
    StyledText::new(label.clone())
        .with_animation(id, ambient(EMBER_SWEEP), move |_, delta| {
            StyledText::new(label.clone())
                .with_highlights(sheen_highlights(&label, base, ink, delta))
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
    let sweep = delta.clamp(0., 1.) * (1. + 2. * SHEEN_BAND) - SHEEN_BAND;
    let reach = (1. - (pos - sweep).abs() / SHEEN_BAND).clamp(0., 1.);
    0.5 - 0.5 * (reach * std::f32::consts::PI).cos()
}

fn sheen_highlights(
    label: &str,
    base: Hsla,
    ink: Hsla,
    delta: f32,
) -> Vec<(Range<usize>, HighlightStyle)> {
    const BUCKETS: f32 = 3.;
    let count = label.chars().count();
    let mut runs: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for (index, (start, ch)) in label.char_indices().enumerate() {
        let weight = sheen_weight(index, count, delta);
        let step = (weight * BUCKETS).round() / BUCKETS;
        let color = base
            .opacity(0.55 + 0.45 * step)
            .blend(ink.opacity(step * 0.72));
        let end = start + ch.len_utf8();
        match runs.last_mut() {
            Some((range, style)) if style.color == Some(color) => range.end = end,
            _ => runs.push((
                start..end,
                HighlightStyle {
                    color: Some(color),
                    ..HighlightStyle::default()
                },
            )),
        }
    }
    runs
}

#[cfg(test)]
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
                    color: Some(
                        base.opacity(0.55 + 0.45 * weight)
                            .blend(ink.opacity(weight * 0.72)),
                    ),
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

pub(crate) fn seal_core_alpha(delta: f32) -> f32 {
    let breath = 0.5 - 0.5 * (delta * std::f32::consts::TAU).cos();
    CORE_QUIET + (CORE_PEAK - CORE_QUIET) * breath
}

pub(crate) fn node_glow_alpha(delta: f32) -> f32 {
    let breath = 0.5 - 0.5 * (delta * std::f32::consts::TAU).cos();
    NODE_GLOW_QUIET + (NODE_GLOW_PEAK - NODE_GLOW_QUIET) * breath
}

pub(crate) fn node_glow(id: ElementId, node: Div, color: Hsla, cx: &App) -> AnyElement {
    let glow = move |alpha: f32| {
        vec![BoxShadow::new(px(0.), px(0.), color.opacity(alpha)).blur_radius(px(4.))]
    };
    if cx.reduce_motion() {
        return node.shadow(glow(NODE_GLOW_STILL)).into_any_element();
    }
    node.with_animation(id, ambient(SEAL_TURN), move |node, delta| {
        node.shadow(glow(node_glow_alpha(delta)))
    })
    .into_any_element()
}

pub(crate) fn meridian_node(id: ElementId, tone: Tone, cx: &App) -> AnyElement {
    let dot = match tone {
        Tone::Failed => div()
            .size(px(7.))
            .rounded_full()
            .bg(tone.color(cx))
            .into_any_element(),
        Tone::Busy => node_glow(
            id,
            div().size(px(7.)).rounded_full().bg(tone.color(cx)),
            tone.color(cx),
            cx,
        ),
        _ => div()
            .size(px(7.))
            .rounded_full()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().muted_foreground.opacity(0.5))
            .into_any_element(),
    };
    div()
        .absolute()
        .left(px(-(geo::RAIL_PAD + 4.)))
        .top_0()
        .w(px(7.))
        .h(px(row_height(cx)))
        .flex()
        .items_center()
        .justify_center()
        .child(dot)
        .into_any_element()
}

pub(crate) fn rail_bar(id: ElementId, color: Hsla, cx: &App) -> AnyElement {
    let bar = div().absolute().left_0().top_0().bottom_0().w(px(1.));
    if cx.reduce_motion() {
        return bar.bg(color.opacity(RAIL_STILL)).into_any_element();
    }
    bar.with_animation(id, ambient(SEAL_TURN), move |bar, delta| {
        bar.bg(color.opacity(rail_alpha(delta)))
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

pub(crate) const SEAL_TURN: Duration = Duration::from_secs(3);

#[cfg(test)]
mod tests {
    use super::sheen_highlights;
    use gpui::Hsla;

    #[test]
    fn sheen_highlights_coalesce_and_cover_the_label() {
        let base = Hsla {
            h: 0.08,
            s: 0.75,
            l: 0.5,
            a: 1.,
        };
        let ink = Hsla {
            h: 0.08,
            s: 0.75,
            l: 0.9,
            a: 1.,
        };
        let text = "Thinking about it…";
        for delta in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let runs = sheen_highlights(text, base, ink, delta);
            assert!(runs.len() <= 7, "runs stay bounded: {}", runs.len());
            let mut covered = 0;
            for (range, style) in runs {
                assert_eq!(range.start, covered);
                assert!(text.is_char_boundary(range.end));
                assert!(style.color.is_some());
                covered = range.end;
            }
            assert_eq!(covered, text.len());
        }
    }
}
