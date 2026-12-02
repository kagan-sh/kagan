// The tick rail at the transcript's right edge: one tick per message the person sent.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, div, px,
};
use kg_domain::Role;

use super::ChatView;
use super::part::RowKind;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The row's 16 px inset and the kit's 6 px thumb at 4..10 from the edge leave this 6 px strip, so a
// tick covers no word.
const INSET: f32 = 10.;
const LINE: f32 = 6.;
const SLOT: f32 = 12.;
const IDLE: f32 = 2.;
const ACTIVE: f32 = 5.;
const ROW: f32 = 12.;
const WORDS: usize = 8;

// A tick per message the person sent, between the column and the scroll bar. The tail's tick is
// the turn being read; away from the tail it is the last turn whose message sits at or above the
// top of the viewport.
pub(super) fn rail(view: &ChatView, weak: &WeakEntity<ChatView>, cx: &App) -> Option<AnyElement> {
    let state = view.scroller.read(cx);
    let top = state.logical_scroll_top();
    if top.item_ix == 0 && top.offset_in_item <= px(0.) && state.is_following_tail() {
        return None;
    }
    let sent: Vec<(usize, u64, String)> = view
        .transcript
        .rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| match &row.kind {
            RowKind::Message {
                role: Role::User,
                text,
                ..
            } => Some((index, row.id, first_words(text))),
            _ => None,
        })
        .collect();
    let active = if state.is_following_tail() {
        sent.last().map(|(index, ..)| *index)
    } else {
        sent.iter()
            .rev()
            .find(|(index, ..)| *index <= top.item_ix)
            .map(|(index, ..)| *index)
    };
    let ticks: Vec<AnyElement> = sent
        .iter()
        .map(|(index, id, words)| tick(weak, *index, *id, words, active == Some(*index), cx))
        .collect();
    if ticks.is_empty() {
        return None;
    }
    Some(
        // shortcut: more ticks than the panel is tall clip the rail's ends; a proportional rail
        // would need the list's pixel extent, which the kit does not expose.
        div()
            .id("chat-rail")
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
fn tick(
    weak: &WeakEntity<ChatView>,
    index: usize,
    id: u64,
    words: &str,
    active: bool,
    cx: &App,
) -> AnyElement {
    let (tip, name) = if words.is_empty() {
        let words = "Your message".to_owned();
        (words.clone(), words)
    } else {
        (words.to_owned(), format!("Your message: {words}"))
    };
    let color = if active {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    };
    let height = if active { ACTIVE } else { IDLE };
    let weak = weak.clone();
    div()
        .id(gpui_kit::ElementId::Name(format!("chat-tick-{id}").into()))
        .ui_observe_as(Facts {
            selected: Some(active),
            ..Facts::button(name.clone())
        })
        .aria_label(name)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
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

// The words a tick's tooltip and name carry: the first eight, so one tick never holds a paragraph.
fn first_words(text: &str) -> String {
    let mut words = text.split_whitespace();
    let line = words.by_ref().take(WORDS).collect::<Vec<_>>().join(" ");
    if words.next().is_some() {
        format!("{line}…")
    } else {
        line
    }
}
