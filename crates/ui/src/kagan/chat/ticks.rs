// The ticks on the scroll bar's track: one mark per message the person sent, at that message's
// share of the transcript, merged where marks would crowd.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, div, px,
};

use super::ChatView;
use super::part::Tick;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The kit's track is 16 px wide at the panel's edge and its thumb sits 4 px in, at 6 px wide and
// 8 px while the pointer is on it. The marks share that lane, so a tick makes no second column,
// and the strip widens to the thumb's active width under the pointer.
const INSET: f32 = 4.;
const LANE: f32 = 6.;
const HOVER_LANE: f32 = 8.;
const MARK: f32 = 4.;
const IDLE: f32 = 2.;
const ACTIVE: f32 = 5.;
// Marks closer than this merge into one, so the strip can never draw a ladder taller than its
// track.
const GAP: f32 = 6.;
const IDLE_INK: f32 = 0.35;

// One mark: the first tick it stands for, the last tick it carries, and where it sits.
struct Plot<'a> {
    first: &'a Tick,
    last: usize,
    count: usize,
    top: f32,
}

// The transcript's cached ticks, mapped onto the track. The tail's tick is the turn being read;
// away from the tail it is the last turn whose message sits at or above the top of the viewport.
pub(super) fn column(view: &ChatView, weak: &WeakEntity<ChatView>, cx: &App) -> Option<AnyElement> {
    let state = view.scroller.read(cx);
    let top = state.logical_scroll_top();
    if top.item_ix == 0 && top.offset_in_item <= px(0.) && state.is_following_tail() {
        return None;
    }
    let height = view.track_height.filter(|height| *height > 0.)?;
    let count = state.item_count();
    let marks = &view.transcript.ticks;
    if count == 0 || marks.is_empty() {
        return None;
    }
    let active = if state.is_following_tail() {
        marks.last().map(|tick| tick.index)
    } else {
        marks
            .iter()
            .rev()
            .find(|tick| tick.index <= top.item_ix)
            .map(|tick| tick.index)
    };
    let plots = plot(marks, count, height);
    let bands: Vec<AnyElement> = plots
        .iter()
        .enumerate()
        .map(|(place, plot)| {
            // A band reaches halfway to its neighbours, or to the track's end, so the whole strip
            // is the hit area and the tooltip is always the nearest message.
            let start = if place == 0 {
                0.
            } else {
                plots[place - 1].top.midpoint(plot.top)
            };
            let end = plots
                .get(place + 1)
                .map_or(height, |next| plot.top.midpoint(next.top));
            element(plot, start, end - start, active, weak, cx)
        })
        .collect();
    let hover = weak.clone();
    Some(
        div()
            .id("chat-ticks")
            .on_hover(move |over, _, cx| {
                _ = hover.update(cx, |this, cx| {
                    let lane = over.then_some(HOVER_LANE);
                    if this.tick_lane != lane {
                        this.tick_lane = lane;
                        cx.notify();
                    }
                });
            })
            .ui_container()
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(INSET))
            .w(px(view.tick_lane.unwrap_or(LANE)))
            .overflow_hidden()
            .children(bands)
            .into_any_element(),
    )
}

// A tick's place in the transcript is its row's share of the list: the kit reports the row count
// and no per-row extent, so an unmeasured row weighs the same as any other. Merging caps the marks
// at the track's height over `GAP`, not at the transcript's length.
fn plot(marks: &[Tick], count: usize, height: f32) -> Vec<Plot<'_>> {
    let mut plots: Vec<Plot<'_>> = Vec::new();
    for tick in marks {
        let top = height * share(tick.index, count);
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

// A row's share of the list. The integer is narrowed first, so the cast is exact for any list a
// person could scroll; a row count past a `u16` is already past every mark the strip can hold.
fn share(index: usize, count: usize) -> f32 {
    let index = f32::from(u16::try_from(index).unwrap_or(u16::MAX));
    let count = f32::from(u16::try_from(count).unwrap_or(u16::MAX));
    index / count
}

// One mark, keyed by the message's own event so a folded turn never renames it.
fn element(
    plot: &Plot<'_>,
    start: f32,
    height: f32,
    active: Option<usize>,
    weak: &WeakEntity<ChatView>,
    cx: &App,
) -> AnyElement {
    let on = active.is_some_and(|index| plot.first.index <= index && index <= plot.last);
    let label: SharedString = if plot.count == 1 {
        plot.first.label.clone()
    } else {
        format!("{}, and {} more", plot.first.label, plot.count - 1).into()
    };
    let color = if on {
        crate::theme::brand_color(cx)
    } else {
        cx.theme().foreground.opacity(IDLE_INK)
    };
    let index = plot.first.index;
    let weak = weak.clone();
    let tooltip = label.clone();
    let band = div()
        .id(ElementId::NamedInteger(
            "chat-tick-band".into(),
            plot.first.key,
        ))
        .absolute()
        .top(px(start))
        .left_0()
        .w_full()
        .h(px(height.max(1.)))
        .pt(px(plot.top - start))
        .flex()
        .justify_center()
        .cursor_pointer()
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
        .on_click(move |_, _, cx| {
            _ = weak.update(cx, |this, cx| {
                _ = this
                    .scroller
                    .update(cx, |state, cx| state.scroll_to_item(index, cx));
            });
        });
    band.child(
        div()
            .id(plot.first.element.clone())
            .ui_observe_as(Facts {
                selected: Some(on),
                ..Facts::button(label.clone())
            })
            .aria_label(label)
            .w(px(MARK))
            .h(px(if on { ACTIVE } else { IDLE }))
            .rounded(px(if on { ACTIVE } else { IDLE } / 2.))
            .bg(color),
    )
    .into_any_element()
}
