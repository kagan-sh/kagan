//! The meridian: one hairline down the transcript's right margin, the person's messages engraved
//! on it at their place in the thread, and the ledger it opens.

use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, FocusHandle, Focusable as _,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, ScrollHandle,
    Styled as _, Subscription, Task, WeakEntity, Window, div, px,
};
use kg_domain::Role;

mod ledger;
mod rail;

use super::ChatView;
use super::part::MessageMark;
use crate::design::{self, SpaceStep, fixed, space};
use crate::ui_observe::UiObserveExt as _;

// A hover that survives this long is a person looking, not a pointer crossing the margin.
const HOVER: Duration = Duration::from_millis(150);

// How long a hover-opened ledger waits after the pointer leaves both the rail and the card, so a
// path that slips outside the two for a frame does not close it.
const LINGER: Duration = Duration::from_millis(250);

// How the ledger was opened: a hover closes with the pointer after a moment, a press or the
// keyboard stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opened {
    Hover,
    Pinned,
}

/// The meridian's state, kept with its chat: its Tab stop, its filter, and the ledger it opens.
pub(super) struct Meridian {
    focus: FocusHandle,
    search: Entity<InputState>,
    open: Option<Opened>,
    // The message the keyboard stands on, by its row's event seq.
    selected: Option<u64>,
    // Escape closed the ledger and put the keyboard back here: the focus event that follows must
    // not open it again.
    dismissed: bool,
    // The point on the rail the card stands beside, from the transcript's top edge, in points.
    anchor: f32,
    // The pointer is on the margin, and the timer that opens the ledger after `HOVER`.
    hot: bool,
    timer: Option<Task<()>>,
    // The wait after the pointer leaves before a hover-opened ledger closes.
    linger: Option<Task<()>>,
    scroll: ScrollHandle,
    focus_watch: Option<Subscription>,
    keys_watch: Option<Subscription>,
    search_watch: Option<Subscription>,
}

// One merged group of the person's messages on the line.
pub(super) struct Plot<'a> {
    first: &'a MessageMark,
    count: usize,
    top: f32,
}

pub(super) fn new(window: &mut Window, cx: &mut Context<ChatView>) -> Meridian {
    let focus = cx.focus_handle().tab_stop(true);
    let search = cx.new(|cx| InputState::new(window, cx).placeholder("Filter messages"));
    Meridian {
        focus,
        search,
        open: None,
        selected: None,
        dismissed: false,
        anchor: 0.,
        hot: false,
        timer: None,
        linger: None,
        scroll: ScrollHandle::new(),
        focus_watch: None,
        keys_watch: None,
        search_watch: None,
    }
    .watched(window, cx)
}

impl Meridian {
    fn watched(mut self, window: &mut Window, cx: &mut Context<ChatView>) -> Self {
        self.watch(window, cx);
        self
    }

    // Focus draws the ledger. The window reports no blur to a listener while it is inactive, so
    // a Tab or a press elsewhere is what closes one, not `on_blur`.
    fn watch(&mut self, window: &mut Window, cx: &mut Context<ChatView>) {
        let focus = self.focus.clone();
        let opened = cx.on_focus(&focus, window, |_view, window, cx| {
            // The focus event fires inside the frame that moved the keyboard; a notify here would
            // be cleared with that frame, so the ledger opens in a frame of its own.
            cx.defer_in(window, |view, window, cx| {
                if window.focused(cx) == Some(view.meridian.focus.clone()) {
                    view.meridian_focused(cx);
                }
            });
        });
        // The kit's field binds Up and Down for its caret, and bindings run before an element's
        // key listener. An interceptor is the one door that sees the key first: while the ledger
        // is open on its field, the arrows and Enter belong to the list, and Tab closes it.
        let view = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            let key = event.keystroke.key.as_str();
            if !matches!(key, "up" | "down" | "enter" | "escape" | "tab") {
                return;
            }
            let (open, on_meridian, on_field) = view
                .read_with(cx, |view, cx| {
                    (
                        view.meridian.open.is_some(),
                        view.meridian.focus.is_focused(window),
                        view.meridian
                            .search
                            .read(cx)
                            .focus_handle(cx)
                            .is_focused(window),
                    )
                })
                .unwrap_or((false, false, false));
            if !open {
                return;
            }
            if key == "tab" {
                if on_meridian || on_field {
                    _ = view.update(cx, |view, cx| view.meridian_close(window, cx));
                }
                return;
            }
            if !on_field {
                return;
            }
            cx.stop_propagation();
            _ = view.update(cx, |view, cx| match key {
                "escape" => view.meridian_escape(window, cx),
                "down" => view.meridian_step(true, cx),
                "up" => view.meridian_step(false, cx),
                _ => view.meridian_pick(window, cx),
            });
        });
        let typed = cx.subscribe_in(&self.search, window, |view, _, event, _, cx| {
            if matches!(event, InputEvent::Change) {
                view.meridian_filtered(cx);
            }
        });
        self.focus_watch = Some(opened);
        self.keys_watch = Some(keys);
        self.search_watch = Some(typed);
    }
}

impl ChatView {
    pub(super) fn meridian_focused(&mut self, cx: &mut Context<Self>) {
        if self.meridian.dismissed {
            self.meridian.dismissed = false;
            return;
        }
        if self.meridian.open.is_none() {
            self.meridian.open = Some(Opened::Pinned);
            if self.meridian.selected.is_none() {
                self.meridian.selected = self.meridian_active(cx);
            }
            self.meridian.anchor = self.meridian_anchor(cx);
            self.meridian_reveal(cx);
            cx.notify();
        }
    }

    // Enter or Down on the meridian: the ledger takes the keyboard on the message in view.
    pub(super) fn meridian_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.meridian.open = Some(Opened::Pinned);
        if self.meridian.selected.is_none() {
            self.meridian.selected = self.meridian_active(cx);
        }
        self.meridian.anchor = self.meridian_anchor(cx);
        self.meridian_reveal(cx);
        let search = self.meridian.search.read(cx).focus_handle(cx);
        window.focus(&search, cx);
        cx.notify();
    }

    pub(super) fn meridian_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.meridian.open.take().is_some() {
            self.meridian.selected = None;
            // A pending hover or linger must not reopen or re-close the ledger a frame later.
            self.meridian.timer = None;
            self.meridian.linger = None;
            let search = self.meridian.search.clone();
            search.update(cx, |search, cx| search.set_value("", window, cx));
            cx.notify();
        }
    }

    // Escape returns the keyboard to the meridian, whether the ledger was opened by keys or hover.
    pub(super) fn meridian_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let search = self.meridian.search.read(cx).focus_handle(cx);
        if search.is_focused(window) {
            self.meridian.dismissed = true;
        }
        self.meridian_close(window, cx);
        window.focus(&self.meridian.focus, cx);
    }

    #[cfg(test)]
    pub(crate) fn meridian_search_focus(&self, cx: &App) -> FocusHandle {
        self.meridian.search.read(cx).focus_handle(cx)
    }

    #[cfg(test)]
    pub(crate) fn meridian_query(&self, cx: &App) -> String {
        self.meridian.search.read(cx).value().to_string()
    }

    // Typing narrows the list: a row the query hid is not the keyboard's row any more.
    fn meridian_filtered(&mut self, cx: &mut Context<Self>) {
        let query = self.meridian.search.read(cx).value().to_lowercase();
        let visible = visible(self, &query);
        let kept = self
            .meridian
            .selected
            .is_some_and(|key| visible.iter().any(|(_, mark)| mark.key == key));
        if !kept {
            self.meridian.selected = visible.first().map(|(_, mark)| mark.key);
            self.meridian.scroll.scroll_to_item(0);
        }
        cx.notify();
    }

    pub(super) fn meridian_step(&mut self, down: bool, cx: &mut Context<Self>) {
        let query = self.meridian.search.read(cx).value().to_lowercase();
        let visible = visible(self, &query);
        if visible.is_empty() {
            return;
        }
        let current = self
            .meridian
            .selected
            .and_then(|key| visible.iter().position(|(_, mark)| mark.key == key))
            .unwrap_or(0);
        let next = if down {
            current.saturating_add(1).min(visible.len() - 1)
        } else {
            current.saturating_sub(1)
        };
        self.meridian.selected = Some(visible[next].1.key);
        self.meridian.scroll.scroll_to_item(next);
        cx.notify();
    }

    // Enter on a ledger row: read that message in the transcript.
    pub(super) fn meridian_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.meridian.selected else {
            return;
        };
        self.meridian_jump(key, window, cx);
    }

    fn meridian_reveal(&mut self, cx: &mut Context<Self>) {
        let query = self.meridian.search.read(cx).value().to_lowercase();
        let visible = visible(self, &query);
        let Some(key) = self.meridian.selected else {
            return;
        };
        if let Some(position) = visible.iter().position(|(_, mark)| mark.key == key) {
            self.meridian.scroll.scroll_to_item(position);
        }
    }

    // The message at or above the top of the transcript: the bar's and the ledger's place.
    pub(super) fn meridian_active(&self, cx: &App) -> Option<u64> {
        let state = self.scroller.read(cx);
        let marks = &self.transcript.messages;
        if state.is_following_tail() {
            return marks.last().map(|mark| mark.key);
        }
        let top = state.logical_scroll_top().item_ix;
        marks
            .iter()
            .rev()
            .find(|mark| mark.index <= top)
            .map(|mark| mark.key)
    }

    // Where the keyboard's message stands on the line, so a keys-opened ledger sits at its tick.
    fn meridian_anchor(&self, cx: &App) -> f32 {
        let inset = space(SpaceStep::Sm, cx);
        let span = (self.track_height.unwrap_or(0.) - 2. * inset).max(0.);
        let index = self
            .meridian
            .selected
            .and_then(|key| self.transcript.messages.iter().find(|mark| mark.key == key))
            .map_or(0, |mark| mark.index);
        inset
            + (span * share(index, self.transcript.rows.len()))
                .min((span - fixed::MERIDIAN_TICK).max(0.))
    }

    // The ledger's Enter, or a row's click, reads that message and gives the keyboard back to it.
    pub(super) fn meridian_jump(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self
            .transcript
            .messages
            .iter()
            .find(|mark| mark.key == key)
            .map(|mark| mark.index)
        else {
            return;
        };
        self.meridian_close(window, cx);
        self.scroller
            .update(cx, |state, cx| state.scroll_to_item(index, cx));
        self.meridian.dismissed = true;
        window.focus(&self.meridian.focus, cx);
        cx.notify();
    }

    // A press on the rail pins the ledger at that point; a press anywhere else closes the one it
    // opened.
    pub(super) fn meridian_pressed(
        &mut self,
        position: Point<Pixels>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if on_rail(position, bounds) {
            self.meridian.anchor = (position.y - bounds.origin.y).as_f32();
            self.meridian.open = Some(Opened::Pinned);
            self.meridian.selected = self.meridian_active(cx);
            self.meridian_reveal(cx);
            cx.notify();
            return;
        }
        if self.meridian.open.is_some() && !over_ledger(self, position, bounds, cx) {
            self.meridian_close(window, cx);
        }
    }

    // The pointer crossed the margin, or left it. Geometry is the container's right edge.
    pub(super) fn meridian_hover(
        &mut self,
        position: Point<Pixels>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let right = bounds.right();
        let band_left = right - px(fixed::MERIDIAN_AIM + fixed::MERIDIAN_BAND);
        let on_band = on_rail(position, bounds);
        if on_band {
            // The card follows the rail, never the card's own box: a move inside it must not move it.
            let anchor = (position.y - bounds.origin.y).as_f32();
            if (self.meridian.anchor - anchor).abs() > f32::EPSILON {
                self.meridian.anchor = anchor;
                if self.meridian.open.is_some() {
                    cx.notify();
                }
            }
        }
        let card = card_box(self, bounds.size.height.as_f32(), cx);
        let card_left = right - px(card.right + card.width);
        let card_top = bounds.origin.y + px(card.top);
        let on_card = self.meridian.open.is_some()
            && position.x >= card_left
            && position.x <= right - px(card.right)
            && position.y >= card_top
            && position.y <= card_top + px(card.height);
        // The reserved gap between the band and the card stays hot, so crossing it is no flicker.
        let on_gap = self.meridian.open.is_some()
            && position.x < band_left
            && position.x >= right - px(card.right)
            && position.y >= bounds.origin.y
            && position.y <= bounds.bottom();
        let on = on_band || on_card || on_gap;
        if self.meridian.hot == on {
            return;
        }
        self.meridian.hot = on;
        if on {
            self.meridian.linger = None;
            if self.meridian.open.is_none() && self.meridian.timer.is_none() {
                self.meridian.timer = Some(cx.spawn(async move |view, cx| {
                    cx.background_executor().timer(HOVER).await;
                    _ = view.update(cx, ChatView::meridian_hovered);
                }));
            }
            return;
        }
        self.meridian.timer = None;
        if self.meridian.open == Some(Opened::Hover) {
            self.meridian.linger = Some(cx.spawn_in(window, async move |view, cx| {
                cx.background_executor().timer(LINGER).await;
                _ = view.update_in(cx, |view, window, cx| {
                    view.meridian_lingering(window, cx);
                });
            }));
        }
    }

    fn meridian_hovered(&mut self, cx: &mut Context<Self>) {
        self.meridian.timer = None;
        if self.meridian.hot && self.meridian.open.is_none() {
            self.meridian.open = Some(Opened::Hover);
            self.meridian.selected = self.meridian_active(cx);
            self.meridian_reveal(cx);
            cx.notify();
        }
    }

    // The pointer has been off the rail and the card for the whole linger: a peek is over.
    fn meridian_lingering(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.meridian.linger = None;
        let search = self.meridian.search.read(cx).focus_handle(cx);
        if self.meridian.open == Some(Opened::Hover)
            && !self.meridian.hot
            && !search.is_focused(window)
        {
            self.meridian_close(window, cx);
        }
    }

    // Opt+Up and Opt+Down step between the person's messages from the transcript.
    pub(super) fn meridian_step_prompt(&mut self, forward: bool, cx: &mut Context<Self>) {
        let top = self.scroller.read(cx).logical_scroll_top().item_ix;
        let prompts: Vec<usize> = self
            .transcript
            .messages
            .iter()
            .filter(|mark| mark.role == Role::User)
            .map(|mark| mark.index)
            .collect();
        let target = if forward {
            prompts
                .iter()
                .copied()
                .find(|index| *index > top)
                .or_else(|| prompts.last().copied())
        } else {
            prompts
                .iter()
                .rev()
                .copied()
                .find(|index| *index < top)
                .or_else(|| prompts.first().copied())
        };
        let Some(index) = target else {
            return;
        };
        self.scroller
            .update(cx, |state, cx| state.scroll_to_item(index, cx));
        cx.notify();
    }
}

fn visible<'a>(chat: &'a ChatView, query: &str) -> Vec<(usize, &'a MessageMark)> {
    chat.transcript
        .messages
        .iter()
        .enumerate()
        .filter(|(_, mark)| query.is_empty() || mark.line.to_lowercase().contains(query))
        .collect()
}

// The ledger's card once, for its own paint and for the pointer's hit test: its right edge is a
// gap left of the aim band, its height is the list it holds rather than the room it may take, and
// its top centres it on the point the person hovered or pressed, inside the transcript.
#[derive(Clone, Copy)]
struct Card {
    width: f32,
    right: f32,
    top: f32,
    height: f32,
    list: f32,
}

fn card_box(chat: &ChatView, height: f32, cx: &App) -> Card {
    let pad = space(SpaceStep::Sm, cx);
    let gap = space(SpaceStep::Sm, cx);
    let query = chat.meridian.search.read(cx).value().to_lowercase();
    let rows = visible(chat, &query).len().max(1);
    let rows = u16::try_from(rows).map_or(f32::INFINITY, f32::from);
    let max = (height - 2. * pad).clamp(0., fixed::LEDGER_MAX);
    let list = ((max - fixed::FORM_CONTROL_HEIGHT - 3. * gap).max(design::ROW_ONE_LINE))
        .min(rows * design::ROW_ONE_LINE);
    let card = (2. * pad + fixed::FORM_CONTROL_HEIGHT + gap + list).min(max);
    let lowest = (height - pad - card).max(pad);
    Card {
        width: fixed::LEDGER_WIDTH,
        right: fixed::MERIDIAN_AIM + fixed::MERIDIAN_BAND + gap,
        top: (chat.meridian.anchor - card / 2.).clamp(pad, lowest),
        height: card,
        list,
    }
}

// The aim band: a press anywhere in it pins the ledger at that point.
fn on_rail(position: Point<Pixels>, bounds: Bounds<Pixels>) -> bool {
    let right = bounds.right();
    position.x >= right - px(fixed::MERIDIAN_AIM + fixed::MERIDIAN_BAND)
        && position.x <= right - px(fixed::MERIDIAN_AIM)
        && position.y >= bounds.origin.y
        && position.y <= bounds.bottom()
}

// The aim band and the ledger's card: a press on either leaves the ledger open.
fn over_ledger(chat: &ChatView, position: Point<Pixels>, bounds: Bounds<Pixels>, cx: &App) -> bool {
    let right = bounds.right();
    let band_left = right - px(fixed::MERIDIAN_AIM + fixed::MERIDIAN_BAND);
    if position.x >= band_left && position.x <= right - px(fixed::MERIDIAN_AIM) {
        return true;
    }
    let card = card_box(chat, bounds.size.height.as_f32(), cx);
    let card_left = right - px(card.right + card.width);
    let card_top = bounds.origin.y + px(card.top);
    position.x >= card_left
        && position.x <= right - px(card.right)
        && position.y >= card_top
        && position.y <= card_top + px(card.height)
}

// The person's messages at their row's share of the transcript, merged where the marks would
// touch: the line holds at most one mark per 8 points, however long the thread.
fn plot<'a>(marks: &'a [MessageMark], rows: usize, span: f32) -> Vec<Plot<'a>> {
    let mut plots: Vec<Plot<'a>> = Vec::new();
    for mark in marks.iter().filter(|mark| mark.role == Role::User) {
        let top = (span * share(mark.index, rows)).min((span - fixed::MERIDIAN_TICK).max(0.));
        match plots.last_mut() {
            Some(plot) if top - plot.top < fixed::MERIDIAN_GAP => plot.count += 1,
            _ => plots.push(Plot {
                first: mark,
                count: 1,
                top,
            }),
        }
    }
    plots
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a list longer than f32 counts exactly draws fewer marks than the line holds"
)]
pub(super) fn share(index: usize, rows: usize) -> f32 {
    index as f32 / rows.max(1) as f32
}

pub(super) fn render(
    chat: &ChatView,
    weak: &WeakEntity<ChatView>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Option<AnyElement> {
    let height = chat.track_height.filter(|height| *height > 0.)?;
    let rows = chat.transcript.rows.len();
    let prompts = chat
        .transcript
        .messages
        .iter()
        .filter(|mark| mark.role == Role::User)
        .count();
    if rows == 0 || prompts < 3 {
        return None;
    }
    let inset = space(SpaceStep::Sm, cx);
    let span = height - 2. * inset;
    if span <= fixed::MERIDIAN_TICK {
        return None;
    }
    let active = chat.meridian_active(cx);
    let plots = plot(&chat.transcript.messages, rows, span);
    let card = card_box(chat, height, cx);
    let mut margin = div()
        .id("chat-meridian-margin")
        .ui_container()
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .w(px(card.right + card.width))
        .child(rail::pointer(weak));
    if let Some(element) = ledger::card(chat, weak, active, card, window, cx) {
        margin = margin.child(element);
    }
    Some(
        margin
            .child(rail::render(chat, &plots, active, span, window, cx))
            .into_any_element(),
    )
}
