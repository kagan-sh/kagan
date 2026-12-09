// The marks on the scroll bar's track: one per message sent, at its share of the transcript. At
// rest only the turn being read is marked; hovering the track or scrolling fades the rest in.

use std::time::Duration;

use gpui_kit::base::motion::{ReducedMotion, Transition, transition};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, Bounds, Context, ElementId, InteractiveElement as _, IntoElement,
    MouseExitEvent, MouseMoveEvent, ParentElement as _, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, canvas, div, px,
};

use super::ChatView;
use super::part::Tick;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The kit's track is 16 points at the panel's edge and its thumb keeps the 4..12 nearest the edge,
// 8 wide under the pointer, so a mark is a 4-point dash toward the words: nothing paints over the
// thumb. Its band is the strip's 12 points, short of the panel's resize handle, so the person aims
// at the strip; while the kit's bar is up it owns a press on its track (a drag on the thumb, a page
// elsewhere), so the band's press is the strip's own once the bar has gone.
const TRACK: f32 = 16.;
const BAND: f32 = 12.;
const MARK: f32 = 4.;
const IDLE: f32 = 2.;
const ACTIVE: f32 = 5.;
// A mark's hit box is taller than its dash, and marks closer than this merge into one, so the
// strip can never draw a ladder taller than its track.
const GAP: f32 = 8.;
const IDLE_INK: f32 = 0.5;
// How long the marks stay up after the list stops moving.
pub(super) const REVEAL: Duration = Duration::from_millis(700);
const FADE: Duration = Duration::from_millis(140);

struct Plot<'a> {
    first: &'a Tick,
    last: usize,
    count: usize,
    top: f32,
}

// The transcript's cached ticks, mapped onto the track. The tail's tick is the turn being read;
// away from the tail it is the last turn whose message sits at or above the top of the viewport.
pub(super) fn strip(
    view: &mut ChatView,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    let (top, following, count) = {
        let state = view.scroller.read(cx);
        (
            state.logical_scroll_top(),
            state.is_following_tail(),
            state.item_count(),
        )
    };
    if top.item_ix == 0 && top.offset_in_item <= px(0.) && following {
        return None;
    }
    let height = view.track_height.filter(|height| *height > 0.)?;
    if count == 0 || view.transcript.ticks.is_empty() {
        return None;
    }
    let at = (top.item_ix, top.offset_in_item.as_f32());
    if view.ticks.at.is_some_and(|tick_at| tick_at != at) {
        view.ticks.until = Some(cx.background_executor().now() + REVEAL);
        view.ticks.clear = Some(cx.spawn(async |this, cx| {
            cx.background_executor().timer(REVEAL).await;
            _ = this.update(cx, |this, cx| {
                this.ticks.until = None;
                cx.notify();
            });
        }));
    }
    view.ticks.at = Some(at);
    let active = if following {
        view.transcript.ticks.last().map(|tick| tick.index)
    } else {
        view.transcript
            .ticks
            .iter()
            .rev()
            .find(|tick| tick.index <= top.item_ix)
            .map(|tick| tick.index)
    };
    let revealed = view.ticks.hovered || view.ticks.until.is_some();
    let reveal = transition(
        (ElementId::Name("chat-ticks".into()), "marks"),
        if revealed { 1. } else { 0. },
        Transition::new(FADE).reduced_motion(ReducedMotion::Continue),
        window,
        cx,
    );
    let plots = plot(&view.transcript.ticks, count, height);
    let bands = plots.iter().filter_map(|plot| {
        let on = active.is_some_and(|index| plot.first.index <= index && index <= plot.last);
        (revealed || on).then(|| element(plot, on, reveal, weak, cx))
    });
    Some(
        div()
            .id("chat-ticks")
            .ui_container()
            .absolute()
            .top_0()
            .bottom_0()
            // The page's edge and the drawer's edge meet 8 points apart; the map keeps one more
            // margin of its own so the three never stack.
            .right(px(TRACK))
            .w(px(TRACK))
            .overflow_hidden()
            .children(bands)
            .child(hover(weak))
            .into_any_element(),
    )
}

// Hover over the strip is read from the pointer, not from a hit box: a hit box over the thumb
// would take the drag the kit still owns.
fn hover(weak: &WeakEntity<ChatView>) -> AnyElement {
    let pointer = weak.clone();
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _cx| {
            let moved = pointer.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase.bubble() {
                    over(&moved, bounds.contains(&event.position), cx);
                }
            });
            let left = pointer;
            window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                if phase.bubble() {
                    over(&left, false, cx);
                }
            });
        },
    )
    .absolute()
    .top_0()
    .bottom_0()
    .left_0()
    .w(px(BAND))
    .into_any_element()
}

fn over(weak: &WeakEntity<ChatView>, on: bool, cx: &mut App) {
    _ = weak.update(cx, |this, cx| {
        if this.ticks.hovered != on {
            this.ticks.hovered = on;
            cx.notify();
        }
    });
}

// A tick's place in the transcript is its row's share of the list: the kit reports the row count
// and no per-row extent, so an unmeasured row weighs the same as any other. Merging caps the marks
// at the track's height over `GAP`, not at the transcript's length.
fn plot(marks: &[Tick], count: usize, height: f32) -> Vec<Plot<'_>> {
    let mut plots: Vec<Plot<'_>> = Vec::new();
    for tick in marks {
        let top = (height * share(tick.index, count)).min((height - ACTIVE).max(0.));
        match plots.last_mut() {
            Some(plot) if top - plot.top < GAP => {
                plot.count += 1;
                plot.last = tick.index;
            }
            _ => plots.push(Plot {
                first: tick,
                last: tick.index,
                count: 1,
                top,
            }),
        }
    }
    plots
}

// A row's share of the list. A count past `f32`'s exact range is past every mark this can draw.
#[expect(
    clippy::cast_precision_loss,
    reason = "a list longer than f32 counts exactly draws fewer marks than the track holds"
)]
fn share(index: usize, count: usize) -> f32 {
    index as f32 / count as f32
}

// One mark, keyed by the message's own event so a folded turn never renames it. Its band is the
// strip's width by `GAP`, so a press on it takes its message; a press the kit's bar claims first
// drags the thumb or pages instead.
fn element(
    plot: &Plot<'_>,
    on: bool,
    reveal: f32,
    weak: &WeakEntity<ChatView>,
    cx: &App,
) -> AnyElement {
    let label: SharedString = if plot.count == 1 {
        plot.first.label.clone()
    } else {
        format!("{} and {} more", plot.first.label, plot.count - 1).into()
    };
    let color = if on {
        crate::theme::brand_color(cx)
    } else {
        cx.theme().foreground.opacity(IDLE_INK)
    };
    let index = plot.first.index;
    let weak = weak.clone();
    let tooltip = label.clone();
    div()
        .id(ElementId::Name(
            format!("chat-tick-band-{}", plot.first.key).into(),
        ))
        .ui_container()
        .absolute()
        .top(px(plot.top))
        .left_0()
        .w(px(BAND))
        .h(px(GAP))
        .flex()
        .cursor_pointer()
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .on_click(move |_, _, cx| {
            _ = weak.update(cx, |this, cx| {
                _ = this
                    .scroller
                    .update(cx, |state, cx| state.scroll_to_item(index, cx));
            });
        })
        .child(
            div()
                .id(plot.first.element.clone())
                .ui_observe_as(Facts {
                    selected: Some(on),
                    ..Facts::button(label.clone())
                })
                .aria_label(label)
                .w(px(MARK))
                .h(px(if on { ACTIVE } else { IDLE }))
                .opacity(if on { 1. } else { reveal })
                .rounded(px(if on { ACTIVE } else { IDLE } / 2.))
                .bg(color),
        )
        .into_any_element()
}
