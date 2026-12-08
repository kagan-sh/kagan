//! One limit row: its words, its meter, and how long a reading or a reset takes.

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::{
    AnyElement, App, Bounds, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, canvas, div, fill, point, px,
    relative, size,
};

use super::view::mono;
use crate::theme::{SpaceStep, Tone, TypeScale as _, fixed, space};
use crate::ui_observe::UiObserveExt as _;
use fixed::{USAGE_LABEL, USAGE_LEFT, USAGE_METER as METER, USAGE_PERCENT, USAGE_ROW as LIMIT_ROW};
use kg_domain::{UsageProvider, UsageWindow, resets_in};

pub(super) fn limit_row(
    provider: UsageProvider,
    index: usize,
    window: &UsageWindow,
    now: i64,
    cx: &mut App,
) -> AnyElement {
    let slug = provider.label().to_lowercase();
    let hot = window.percent >= 80.;
    let tone = if hot {
        Tone::Needs.color(cx)
    } else {
        cx.theme().foreground
    };
    let muted = cx.theme().muted_foreground;
    let line_color = cx.theme().border;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a percentage is exact in f32"
    )]
    let fraction = (window.percent / 100.0) as f32;
    let reset = window.resets_at.map_or_else(
        || "The provider gave no reset time".to_owned(),
        |at| format!("Resets {}", absolute_reset(at)),
    );
    let left = window.resets_at.map_or_else(
        || "no reset time".to_owned(),
        |at| format!("{} left", resets_in(at, now)),
    );
    let words = limit_words(&window.label);
    let said = format!("{words} {:.0}%, {left}", window.percent);
    h_flex()
        .id(ElementId::Name(
            format!("usage-limit-{slug}-{index}").into(),
        ))
        .ui_container()
        .aria_label(said)
        .h(px(LIMIT_ROW))
        .flex_shrink_0()
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .tooltip(move |window, cx| Tooltip::new(reset.clone()).build(window, cx))
        .child(
            div()
                .w(px(USAGE_LABEL))
                .flex_shrink_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .type_body(cx)
                .text_color(muted)
                .child(words),
        )
        .child(meter(fraction, tone, line_color))
        .child(
            div()
                .w(px(USAGE_PERCENT))
                .flex_shrink_0()
                .text_right()
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("usage-percent-text-{slug}-{index}").into(),
                        ))
                        .ui_container()
                        .child(mono(format!("{:.0}%", window.percent), tone, cx)),
                ),
        )
        .child(
            div()
                .w(px(USAGE_LEFT))
                .flex_shrink_0()
                .text_right()
                .whitespace_nowrap()
                .child(
                    div()
                        .id(ElementId::Name(
                            format!("usage-left-text-{slug}-{index}").into(),
                        ))
                        .ui_container()
                        .child(mono(left, muted, cx)),
                ),
        )
        .into_any_element()
}

// The limit's meter: a dotted hairline for the whole window, a 2-point line for what is used, and
// the C37 diamond where that line ends. The dots are painted, because a hairline of 2-on, 2-off is
// not a border; the line and its diamond are elements, so the diamond is the one shape C37 draws.
fn meter(fraction: f32, tone: Hsla, line: Hsla) -> AnyElement {
    let dotted = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let middle = bounds.origin.y + px(METER / 2.);
            let end = bounds.origin.x + bounds.size.width;
            let mut at = bounds.origin.x;
            while at < end {
                let width = px(2.).min(end - at);
                window.paint_quad(fill(
                    Bounds {
                        origin: point(at, middle),
                        size: size(width, px(1.)),
                    },
                    line,
                ));
                at += px(4.);
            }
        },
    )
    .absolute()
    .inset_0();
    div()
        .relative()
        .flex_1()
        .h(px(METER))
        .child(dotted)
        .child(
            h_flex()
                .absolute()
                .top(px(fixed::USAGE_LINE_TOP))
                .left_0()
                .right_0()
                .items_center()
                .child(
                    div()
                        .h(px(fixed::USAGE_LINE))
                        .w(relative(fraction))
                        .bg(tone),
                )
                .child(crate::design::Diamond::filled(fixed::USAGE_DIAMOND, tone)),
        )
        .into_any_element()
}

/// How long ago a reading was taken, as the header says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Elapsed {
    JustNow,
    Minutes(i64),
    Hours(i64),
}

impl Elapsed {
    pub(super) fn ago(self) -> String {
        match self {
            Self::JustNow => "just now".to_owned(),
            Self::Minutes(minutes) => format!("{minutes} min ago"),
            Self::Hours(hours) => format!("{hours} h ago"),
        }
    }

    // A failed read keeps showing an older reading, so it says how old that reading is.
    pub(super) fn old(self) -> String {
        match self {
            Self::JustNow => "under a minute old".to_owned(),
            Self::Minutes(minutes) => format!("{minutes} min old"),
            Self::Hours(hours) => format!("{hours} h old"),
        }
    }
}

/// A reading's age in seconds, read in words: `just now`, `N min ago`, `N h ago`.
pub(super) fn elapsed(seconds: i64) -> Elapsed {
    match seconds {
        ..60 => Elapsed::JustNow,
        seconds if seconds < 3_600 => Elapsed::Minutes(seconds / 60),
        seconds => Elapsed::Hours(seconds / 3_600),
    }
}

/// A limit's length in words: `5h` is `5 hours`, `7d` is `Week`, `7d · Fable` is
/// `Week · Fable`. A limit kagan cannot read stays as the provider wrote it.
pub(super) fn limit_words(label: &str) -> String {
    let (base, scope) = label
        .split_once(" · ")
        .map_or((label, None), |(base, scope)| (base, Some(scope)));
    let words = match base {
        "1d" | "24h" => "Day".to_owned(),
        "7d" | "168h" => "Week".to_owned(),
        "30d" | "720h" => "Month".to_owned(),
        other => hours(other).unwrap_or_else(|| other.to_owned()),
    };
    match scope {
        Some(scope) => format!("{words} · {scope}"),
        None => words,
    }
}

fn hours(label: &str) -> Option<String> {
    let hours: u32 = label.strip_suffix('h')?.parse().ok()?;
    Some(match hours {
        1 => "1 hour".to_owned(),
        hours => format!("{hours} hours"),
    })
}

fn absolute_reset(at: i64) -> String {
    reset_text(at, jiff::tz::TimeZone::system())
}

pub(super) fn reset_text(at: i64, zone: jiff::tz::TimeZone) -> String {
    jiff::Timestamp::from_second(at).map_or_else(
        |_| "at an unknown time".to_owned(),
        |time| {
            time.to_zoned_datetime(zone)
                .strftime("%b %-d, %-I:%M %p")
                .to_string()
        },
    )
}
