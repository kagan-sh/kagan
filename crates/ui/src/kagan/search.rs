//! The one search model behind every searchable list: the query, the items it leaves, and the
//! cursor into them.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, Pixels, ScrollHandle, Subscription,
    Window, px,
};

/// A list, a query, and the matches the query leaves, with a cursor into the matches.
///
/// The program picker and the chat's option overlay both read this, so a query narrows the same
/// way in each and a change to the same text keeps the selection the person has made.
pub(crate) struct Search<T> {
    pub(crate) all: Vec<T>,
    pub(crate) matches: Vec<T>,
    pub(crate) query: String,
    pub(crate) cursor: usize,
}

impl<T> Default for Search<T> {
    fn default() -> Self {
        Self {
            all: Vec::new(),
            matches: Vec::new(),
            query: String::new(),
            cursor: 0,
        }
    }
}

impl<T: Clone> Search<T> {
    pub(crate) fn set_all(&mut self, all: Vec<T>, keeps: impl Fn(&T, &str) -> bool) {
        self.all = all;
        self.filter(keeps);
    }

    /// Set the query and filter. A change to the same text keeps the cursor where it was.
    pub(crate) fn search(&mut self, query: &str, keeps: impl Fn(&T, &str) -> bool) {
        if query == self.query {
            return;
        }
        query.clone_into(&mut self.query);
        self.filter(keeps);
    }

    pub(crate) fn filter(&mut self, keeps: impl Fn(&T, &str) -> bool) {
        let needle = self.query.to_lowercase();
        self.matches = self
            .all
            .iter()
            .filter(|item| keeps(item, &needle))
            .cloned()
            .collect();
        self.cursor = 0;
    }

    pub(crate) fn selected(&self) -> Option<&T> {
        self.matches.get(self.cursor)
    }

    pub(crate) fn move_by(&mut self, step: isize) {
        let last = self.matches.len().saturating_sub(1).cast_signed();
        let next = (self.cursor.cast_signed() + step).clamp(0, last);
        self.cursor = next.cast_unsigned();
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CardAction {
    Step(isize),
    Pick,
    Close,
}

pub(crate) struct SearchCard<T> {
    pub(crate) search: Search<T>,
    pub(crate) input: Entity<InputState>,
    pub(crate) scroll: ScrollHandle,
    pub(crate) list_h: Pixels,
    _watch: Subscription,
}

impl<T: Clone> SearchCard<T> {
    pub(crate) fn new<V: 'static>(
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<V>,
        on_event: impl Fn(&mut V, &InputEvent, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let watch = cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
            on_event(this, event, window, cx);
        });
        Self {
            search: Search::default(),
            input,
            scroll: ScrollHandle::new(),
            list_h: px(0.),
            _watch: watch,
        }
    }

    pub(crate) fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.input.focus_handle(cx), cx);
    }

    pub(crate) fn lock_height(&mut self) {
        if self.list_h <= px(0.) {
            self.list_h = self.scroll.bounds().size.height;
        }
    }

    pub(crate) fn apply_query(&mut self, keeps: impl Fn(&T, &str) -> bool, cx: &App) {
        self.lock_height();
        let query = self.input.read(cx).value().to_string();
        self.search.search(&query, keeps);
        self.scroll.scroll_to_item(self.search.cursor);
    }

    pub(crate) fn reveal(&self, step: isize) {
        let last = self.search.matches.len().saturating_sub(1);
        let ahead = self.search.cursor.saturating_add_signed(step).min(last);
        self.scroll.scroll_to_item(ahead);
    }

    pub(crate) fn step(&mut self, delta: isize) {
        self.search.move_by(delta);
        self.reveal(delta);
    }

    pub(crate) fn key_action(key: &str) -> Option<CardAction> {
        match key {
            "up" => Some(CardAction::Step(-1)),
            "down" => Some(CardAction::Step(1)),
            "enter" => Some(CardAction::Pick),
            "escape" => Some(CardAction::Close),
            _ => None,
        }
    }
}
