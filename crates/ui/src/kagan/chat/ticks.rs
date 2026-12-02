// The tick column at the transcript's right edge: one tick per message the person sent.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, div, px,
};

use super::ChatView;
use super::part::Tick;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The row's 16 px inset and the kit's 6 px thumb at 4..10 from the edge leave this 6 px strip, so
// a tick covers no word.
const INSET: f32 = 10.;
const LINE: f32 = 6.;
const SLOT: f32 = 12.;
const IDLE: f32 = 2.;
const ACTIVE: f32 = 5.;
const ROW: f32 = 12.;

// The transcript's cached ticks, between the column and the scroll bar. The tail's tick is the
// turn being read; away from the tail it is the last turn whose message sits at or above the top
// of the viewport.
pub(super) fn column(view: &ChatView, weak: &WeakEntity<ChatView>, cx: &App) -> Option<AnyElement> {
    let state = view.scroller.read(cx);
    let top = state.logical_scroll_top();
    if top.item_ix == 0 && top.offset_in_item <= px(0.) && state.is_following_tail() {
        return None;
    }
    let marks = &view.transcript.ticks;
    let active = if state.is_following_tail() {
        marks.last().map(|tick| tick.index)
    } else {
        marks
            .iter()
            .rev()
            .find(|tick| tick.index <= top.item_ix)
            .map(|tick| tick.index)
    };
    let ticks: Vec<AnyElement> = marks
        .iter()
        .map(|tick| element(tick, active == Some(tick.index), weak, cx))
        .collect();
    if ticks.is_empty() {
        return None;
    }
    Some(
        // shortcut: a slot shrinks to its 2 px line while the 4 px gap stays, so a 552 px
        // transcript holds 92 ticks and past that the column clips at both ends; a proportional
        // column would need the list's pixel extent, which the kit does not expose.
        div()
            .id("chat-ticks")
            .ui_container()
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(INSET))
            .flex()
            .flex_col()
            .items_end()
            .justify_center()
            .gap_1()
            .overflow_hidden()
            .children(ticks)
            .into_any_element(),
    )
}

// One tick, keyed by the message's own event so a folded turn never renames it.
fn element(tick: &Tick, active: bool, weak: &WeakEntity<ChatView>, cx: &App) -> AnyElement {
    let color = if active {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    };
    let height = if active { ACTIVE } else { IDLE };
    let label = tick.label.clone();
    let index = tick.index;
    let weak = weak.clone();
    div()
        .id(tick.element.clone())
        .ui_observe_as(Facts {
            selected: Some(active),
            ..Facts::button(label.clone())
        })
        .aria_label(label.clone())
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
        .w(px(SLOT))
        .h(px(ROW))
        .flex()
        .items_center()
        .justify_end()
        .cursor_pointer()
        .child(
            div()
                .w(px(LINE))
                .h(px(height))
                .rounded(px(height / 2.))
                .bg(color),
        )
        .on_click(move |_, _, cx| {
            _ = weak.update(cx, |this, cx| {
                _ = this
                    .scroller
                    .update(cx, |state, cx| state.scroll_to_item(index, cx));
            });
        })
        .into_any_element()
}
