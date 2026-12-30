use crate::kagan::chat::view::ChatView;
use gpui::{App, AppContext as _, Context, Entity, Focusable as _, Subscription, Task, Window};
use kg_kit::component::input::{InputEvent, InputState};
use kg_ui_shared::chat::part::model::Row;
use kg_ui_shared::chat::rail::Step;
use kg_ui_shared::chat::search::{BarState, ChatMatch, find_matches, fold_query, narrow_matches};
use std::rc::Rc;
use std::time::Duration;

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(120);

pub(super) struct ChatSearch {
    pub(super) input: Entity<InputState>,
    pub(super) matches: Vec<ChatMatch>,
    pub(super) current: Option<usize>,
    last_query: String,
    last_row_count: usize,
    debounce: Option<Task<()>>,
    pub(super) _watch: Subscription,
}

impl ChatSearch {
    pub(super) fn new(window: &mut Window, cx: &mut Context<ChatView>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in thread"));
        let watch = cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
            InputEvent::Change => this.schedule_search(cx),
            InputEvent::PressEnter { shift, .. } => {
                let step = if *shift { Step::Previous } else { Step::Next };
                this.step_search(step, cx);
            }
            _ => {}
        });
        Self {
            input,
            matches: Vec::new(),
            current: None,
            last_query: String::new(),
            last_row_count: 0,
            debounce: None,
            _watch: watch,
        }
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        let focus = self.input.focus_handle(cx);
        window.focus(&focus, cx);
        self.input.update(cx, |input, cx| {
            let len = input.value().len();
            input.set_selected_range(0..len, cx);
        });
    }

    pub(super) fn schedule(&mut self, cx: &mut Context<ChatView>) -> bool {
        let empty = self.input.read(cx).value().trim().is_empty();
        if empty {
            self.debounce = None;
            return true;
        }
        self.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            _ = this.update(cx, |this, cx| {
                this.refresh_search(true, cx);
            });
        }));
        false
    }

    pub(super) fn refresh(&mut self, rows: &[Rc<Row>], cx: &App) -> Option<ChatMatch> {
        self.debounce = None;
        let query = self.input.read(cx).value();
        let needle = fold_query(&query);
        let previous_id = self
            .current
            .and_then(|index| self.matches.get(index))
            .map(|matched| matched.row_id);
        let can_narrow = !self.last_query.is_empty()
            && self.last_row_count == rows.len()
            && needle.contains(&self.last_query);
        self.matches = if needle.is_empty() {
            Vec::new()
        } else if can_narrow {
            narrow_matches(rows, &self.matches, &needle)
        } else {
            find_matches(rows, &needle)
        };
        self.last_query = needle;
        self.last_row_count = rows.len();
        if self.matches.is_empty() {
            self.current = None;
            return None;
        }
        let next = previous_id
            .and_then(|id| self.matches.iter().position(|matched| matched.row_id == id))
            .unwrap_or(0);
        self.current = Some(next);
        self.matches.get(next).cloned()
    }

    pub(super) fn step(&mut self, step: Step) -> Option<ChatMatch> {
        if self.matches.is_empty() {
            self.current = None;
            return None;
        }
        let len = self.matches.len();
        let next = match (self.current, step) {
            (None, Step::Next) => 0,
            (None, Step::Previous) => len - 1,
            (Some(at), Step::Next) => (at + 1) % len,
            (Some(at), Step::Previous) => (at + len - 1) % len,
        };
        self.current = Some(next);
        self.matches.get(next).cloned()
    }

    pub(super) fn has_pending_debounce(&self) -> bool {
        self.debounce.is_some()
    }

    pub(super) fn matched_row_id(&self) -> Option<u64> {
        self.current
            .and_then(|index| self.matches.get(index))
            .map(|matched| matched.row_id)
    }

    pub(super) fn bar_state(&self, loading: bool, cx: &App) -> BarState<'_> {
        let query_empty = self.input.read(cx).value().trim().is_empty();
        BarState {
            input: &self.input,
            query_empty,
            total: self.matches.len(),
            current: self.current,
            loading,
        }
    }
}
