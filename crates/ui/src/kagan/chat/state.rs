use super::{draft, embed};
use crate::design::note::ComposerNote;
use crate::kagan::attention;
use crate::kagan::chat::picker::state::Files;
use crate::kagan::chat::view::{
    ActivePopover, BOX_ROWS, Cards, ChatRequest, ChatView, Editing, FrameState, Handoff, Pages,
    Place, TICK, Ticker,
};
use gpui::{
    App, AppContext as _, Context, FocusHandle, Focusable, ScrollHandle, SharedString,
    Subscription, Window,
};
use kg_domain::{ThreadId, program_label};
use kg_kit::base::TextSelection;
use kg_kit::component::input::TextareaState;
use kg_kit::component::message_scroller::MessageScrollerState;
use kg_ui_shared::chat::part;
use kg_ui_shared::chat::part::model::{RowKey, Staged};
use std::collections::{BTreeMap, BTreeSet};
fn box_keys(window: &Window, cx: &mut Context<ChatView>) -> Subscription {
    let this = cx.weak_entity();
    let here = window.window_handle();
    cx.intercept_keystrokes(move |event, window, cx| {
        if window.window_handle() != here {
            return;
        }
        if !this.read_with(cx, |this, _| this.visible).unwrap_or(false) {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "backspace" && !event.keystroke.modifiers.modified() {
            let popped = this
                .update(cx, |this, cx| this.pop_ref_at_caret(window, cx))
                .unwrap_or(false);
            if popped {
                cx.stop_propagation();
            }
            return;
        }
        if !matches!(key, "up" | "down" | "enter" | "tab" | "escape") {
            return;
        }
        let taken = this
            .update(cx, |this, cx| {
                if matches!(key, "up" | "down") && this.history_key(&event.keystroke, window, cx) {
                    return true;
                }
                if matches!(this.popover, Some(ActivePopover::Project(_))) {
                    match event.keystroke.key.as_str() {
                        "tab" => {
                            let delta = if event.keystroke.modifiers.shift {
                                -1
                            } else {
                                1
                            };
                            this.project_step(delta, cx);
                            return true;
                        }
                        "escape" => {
                            this.close_project_to_chip(window, cx);
                            return true;
                        }
                        _ => {}
                    }
                }
                this.picker_key(&event.keystroke, window, cx)
            })
            .unwrap_or(false);
        if taken {
            cx.stop_propagation();
        }
    })
}
struct Restored {
    attachments: Vec<Staged>,
    thread_refs: Vec<ThreadId>,
    handoff: Option<Handoff>,
}
fn restore_draft(
    thread: &ThreadId,
    prompt: &gpui::Entity<TextareaState>,
    window: &mut Window,
    cx: &mut App,
) -> Restored {
    let Some(found) = draft::of(thread, cx) else {
        return Restored {
            attachments: Vec::new(),
            thread_refs: Vec::new(),
            handoff: None,
        };
    };
    let end = found.text.len();
    let restored = Restored {
        attachments: found.attachments.iter().cloned().map(Staged::new).collect(),
        thread_refs: found.thread_refs.clone(),
        handoff: found.handoff.clone(),
    };
    prompt.update(cx, |prompt, cx| {
        prompt.set_value(found.text, window, cx);
        prompt.set_selected_range(end..end, cx);
    });
    restored
}
fn watch_workspace(window: &mut Window, cx: &mut Context<ChatView>) -> Subscription {
    crate::HostClient::global(cx).subscribe_workspace_in(window, cx, |this, event, window, cx| {
        let sync = match event {
            kg_core::WorkspaceEvent::Event { event, .. } if event.thread_id == this.thread => {
                this.absorb(event, cx);
                false
            }
            kg_core::WorkspaceEvent::Changed => {
                if !this.visible {
                    return;
                }
                this.sync_folder(cx);
                this.read_children(cx);
                true
            }
            kg_core::WorkspaceEvent::Queue(id)
            | kg_core::WorkspaceEvent::Waiting(id)
            | kg_core::WorkspaceEvent::Finished(id) => *id == this.thread,
            _ => false,
        };
        if sync {
            this.sync_in(window, cx);
        }
    })
}
impl ChatView {
    pub(crate) fn new(
        thread: ThreadId,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let prompt = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, BOX_ROWS));
        let restored = restore_draft(&thread, &prompt, window, cx);
        let prompt_watch = cx.subscribe_in(&prompt, window, |this, _, event, window, cx| {
            this.prompt_event(event, window, cx);
        });
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let scroller_watch = cx.observe(&scroller, |this, _, cx| {
            this.older_at_top(cx);
            if this.frame.scroller_quiet {
                this.frame.scroller_quiet = false;
            } else {
                cx.notify();
            }
        });
        let keys = box_keys(window, cx);
        let chat = cx.weak_entity();
        let cards = cx.new(|_| Cards::new(chat));
        let attention = attention::global(cx);
        let questions = cx.observe_in(&attention, window, |this, _, window, cx| {
            this.question_left(window, cx);
            this.sync_in(window, cx);
        });
        let events = watch_workspace(window, cx);
        kg_ui_shared::client::UiClient::watch_thread(&crate::HostClient::global(cx), &thread);
        let release = cx.on_release(|this, cx| {
            if let Some(client) = crate::HostClient::try_global(cx) {
                kg_ui_shared::client::UiClient::unwatch_thread(&client, &this.thread);
            }
        });
        let folder_key = crate::kagan::ThreadKey::of(thread.clone(), cx);
        let mut this = Self {
            thread,
            place,
            transcript: part::Transcript::default(),
            pages: Pages::Waiting,
            pending: Vec::new(),
            oldest_seq: None,
            oldest_boundary: None,
            turn_starts: Vec::new(),
            boundary_events: Vec::new(),
            boundary_rows: 0,
            boundary_after: None,
            stream: Vec::new(),
            stream_task: None,
            frame: FrameState::default(),
            frame_bounds: crate::ui_observe::FrameBounds::default(),
            older_task: None,
            prompt,
            history: crate::kagan::chat::composer::history::PromptHistory::default(),
            attachments: restored.attachments,
            thread_refs: restored.thread_refs,
            handoff: restored.handoff,
            acp_catalog: None,
            catalog_task: None,
            scroller,
            more: BTreeSet::new(),
            popover: None,
            composer_scroll: ScrollHandle::new(),
            dismissed: None,
            files: Files::Idle,
            file_folders: Vec::new(),
            folder_key,
            command_hint: None,
            editing: None,
            message_focus: BTreeMap::new(),
            working: false,
            visible: true,
            row_width: None,
            track_height: None,
            ticker: Ticker::default(),
            column: None,
            notice: None,
            sending: None,
            pending_mode_switch: None,
            queued_mode_switch: None,
            controls_focus: cx.focus_handle(),
            project_focus: None,
            cards,
            asking: false,
            search: None,
            load_task: None,
            _events: events,
            _prompt: prompt_watch,
            _scroller: scroller_watch,
            _questions: questions,
            _keys: keys,
            _release: release,
        };
        if place == Place::Embedded {
            let chat = cx.weak_entity();
            embed::register(&this.thread, chat, cx);
        }
        this.sync_placeholder(window, cx);
        this.load(cx);
        this
    }
    pub(crate) fn thread(&self) -> &ThreadId {
        &self.thread
    }
    #[cfg(test)]
    pub(crate) fn scroller_state(&self, cx: &App) -> (usize, usize, bool) {
        let state = self.scroller.read(cx);
        (
            state.item_count(),
            state.logical_scroll_top().item_ix,
            state.is_scrolled_up(),
        )
    }
    #[cfg(test)]
    pub(crate) fn following_tail(&self, cx: &App) -> bool {
        self.scroller.read(cx).is_following_tail()
    }
    pub(crate) fn draft(&self, cx: &App) -> String {
        self.prompt.read(cx).value().to_string()
    }
    pub(crate) fn set_draft(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.history.reset();
        self.prompt
            .update(cx, |prompt, cx| prompt.replace_all(text, window, cx));
        self.sync_placeholder(window, cx);
        cx.notify();
    }
    pub(in crate::kagan) fn paste_review(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.prompt.read(cx).value().trim_end().to_owned();
        if !next.is_empty() {
            next.push_str("\n\n");
        }
        next.push_str(text);
        draft::text(&self.thread, next.clone(), cx);
        let end = next.len();
        self.set_draft(next, window, cx);
        self.prompt
            .update(cx, |prompt, cx| prompt.set_selected_range(end..end, cx));
        let focus = self.prompt.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    }
    #[cfg(test)]
    pub(crate) fn is_visible(&self) -> bool {
        self.visible
    }
    pub(in crate::kagan) fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible {
            self.sync_folder(cx);
            self.read_children(cx);
            self.sync(cx);
        } else {
            self.tick(cx);
        }
    }
    pub(crate) fn reshown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visible = true;
        self.history.reset();
        self.sync_folder(cx);
        let restored = restore_draft(&self.thread, &self.prompt, window, cx);
        self.thread_refs = restored.thread_refs;
        self.attachments = restored.attachments;
        self.handoff = restored.handoff;
        if self.pages == Pages::Unread {
            self.load(cx);
        }
        self.read_children(cx);
        self.sync_in(window, cx);
        self.frame.scroller_quiet = true;
        self.scroller
            .update(cx, MessageScrollerState::scroll_to_end);
        cx.defer_in(window, |this, _, _| {
            this.frame.scroller_quiet = false;
        });
    }
    pub(super) fn sync_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        self.sync_placeholder(window, cx);
        self.sync_overlays(window, cx);
    }
    pub(super) fn sync(&mut self, cx: &mut Context<Self>) {
        self.sync_editing(cx);
        self.sync_asking(cx);
        self.sync_message_focus(cx);
        if !self.turn_open(cx) {
            self.flush_queued_mode(|| None, cx);
        }
        let plan = self
            .transcript
            .plan()
            .map(|(id, entries)| (id, entries.to_vec()));
        self.cards.update(cx, |cards, cx| cards.set_plan(plan, cx));
        self.working =
            self.answering(cx) && self.asked(cx).is_none() && !self.transcript.live_last();
        let desired = self.transcript.rows.len()
            + usize::from(self.working)
            + usize::from(self.awaiting(cx).is_some());
        let current = self.scroller.read(cx).item_count();
        if desired > current {
            self.frame.scroller_quiet = true;
            if !self
                .scroller
                .update(cx, |state, cx| state.append(desired - current, cx))
            {
                self.frame.scroller_quiet = false;
            }
        } else if desired < current {
            self.frame.scroller_quiet = true;
            if !self
                .scroller
                .update(cx, |state, cx| state.splice(desired..current, 0, cx))
            {
                self.frame.scroller_quiet = false;
            }
        }
        self.tick(cx);
        if self.search.is_some() {
            self.refresh_search(false, cx);
        }
        if self.visible {
            cx.notify();
        }
    }
    pub(super) fn scroll_to_row(&mut self, index: usize, cx: &mut Context<Self>) {
        self.frame.scroller_quiet = false;
        self.scroller
            .update(cx, |state, cx| state.scroll_to_item(index, cx));
        cx.notify();
    }
    pub(super) fn step_prompt(
        &mut self,
        step: kg_ui_shared::chat::rail::Step,
        cx: &mut Context<Self>,
    ) {
        let marks = kg_ui_shared::chat::rail::user_marks(&self.transcript.rows);
        let top = self.scroller.read(cx).logical_scroll_top().item_ix;
        if let Some(index) = kg_ui_shared::chat::rail::step_mark(&marks, top, step) {
            self.scroll_to_row(index, cx);
        }
    }
    pub(super) fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_none() {
            self.search = Some(super::search::ChatSearch::new(window, cx));
        }
        if let Some(search) = &self.search {
            search.focus(window, cx);
        }
        if self.older_waits() {
            self.load_all_history(cx);
        }
        self.refresh_search(false, cx);
    }
    pub(super) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.take().is_none() {
            return;
        }
        let focus = self.prompt.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }
    pub(super) fn schedule_search(&mut self, cx: &mut Context<Self>) {
        let immediate = self
            .search
            .as_mut()
            .is_some_and(|search| search.schedule(cx));
        if immediate {
            self.refresh_search(false, cx);
        }
    }
    pub(super) fn refresh_search(&mut self, jump: bool, cx: &mut Context<Self>) {
        let matched = self
            .search
            .as_mut()
            .and_then(|search| search.refresh(&self.transcript.rows, cx));
        if jump && let Some(matched) = matched {
            self.jump_to_match(&matched, cx);
        } else {
            cx.notify();
        }
    }
    pub(super) fn step_search(
        &mut self,
        step: kg_ui_shared::chat::rail::Step,
        cx: &mut Context<Self>,
    ) {
        if self
            .search
            .as_ref()
            .is_some_and(super::search::ChatSearch::has_pending_debounce)
        {
            self.refresh_search(true, cx);
            return;
        }
        let matched = self.search.as_mut().and_then(|search| search.step(step));
        if let Some(matched) = matched {
            self.jump_to_match(&matched, cx);
        } else {
            cx.notify();
        }
    }
    pub(super) fn matched_row(&self) -> Option<u64> {
        self.search
            .as_ref()
            .and_then(super::search::ChatSearch::matched_row_id)
    }
    fn jump_to_match(
        &mut self,
        matched: &kg_ui_shared::chat::search::ChatMatch,
        cx: &mut Context<Self>,
    ) {
        for &key in &matched.expand {
            if let Some(top) = self.transcript.reveal(key) {
                self.row_changed(top, cx);
            }
        }
        self.scroll_to_row(matched.row_index, cx);
    }
    fn sync_message_focus(&mut self, cx: &mut Context<Self>) {
        let keys: BTreeSet<u64> = self.transcript.messages().map(|(key, _)| key).collect();
        self.message_focus.retain(|id, _| keys.contains(id));
        for key in keys {
            self.message_focus
                .entry(key)
                .or_insert_with(|| cx.focus_handle().tab_stop(true));
        }
    }
    fn sync_editing(&mut self, cx: &App) {
        let Some(id) = self.editing.as_ref().and_then(Editing::queued_id) else {
            return;
        };
        let held = crate::HostClient::global(cx).queued(&self.thread, cx);
        if self.archived(cx) || !held.iter().any(|row| row.id == id) {
            self.editing = None;
        }
    }
    fn sync_asking(&mut self, cx: &App) {
        if self.asked(cx).is_some() || self.waiting_question(cx) {
            self.asking = true;
            if self.picker().is_some() {
                self.popover = None;
            }
        }
    }
    pub(super) fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticker.live = self.visible && self.transcript.ticking(self.busy(cx));
        if !self.ticker.live || self.ticker.running {
            return;
        }
        self.ticker.running = true;
        self.ticker.task = Some(cx.spawn(async |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let more = this
                    .update(cx, |this, cx| {
                        if !this.ticker.live {
                            this.ticker.running = false;
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !more {
                    break;
                }
            }
        }));
    }
    pub(super) fn row_changed(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        self.scroller
            .update(cx, |state, cx| state.remeasure_items(index..index + 1, cx))
    }
    pub(super) fn read_children(&mut self, cx: &mut Context<Self>) {
        let snapshot = crate::HostClient::global(cx).snapshot(cx);
        let children = snapshot
            .threads
            .iter()
            .filter(|record| {
                record.parent_thread_id.as_ref() == Some(&self.thread) && record.status.running()
            })
            .map(|record| (record.id.clone(), SharedString::from(record.title.clone())))
            .collect::<Vec<_>>();
        self.cards
            .update(cx, |cards, cx| cards.set_children(children, cx));
    }
    pub(super) fn toggle(&mut self, key: RowKey, cx: &mut Context<Self>) {
        let answering = self.answering(cx);
        if let Some(index) = self.transcript.toggle(key, answering) {
            self.row_changed(index, cx);
        }
        cx.notify();
    }
    pub(super) fn is_open(&self, index: usize, cx: &App) -> bool {
        self.transcript.is_open(index, self.answering(cx))
    }
    pub(super) fn toggle_more(&mut self, row: u64, cx: &mut Context<Self>) {
        if !self.more.remove(&row) {
            self.more.insert(row);
        }
        if let Some(index) = self.transcript.rows.iter().position(|line| line.id == row) {
            self.row_changed(index, cx);
        }
        cx.notify();
    }
    pub(super) fn say(&mut self, text: String, cx: &mut Context<Self>) {
        self.notice = Some(ComposerNote::failed(text));
        cx.notify();
    }
    pub(super) fn copied_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !TextSelection::has_selection(window, cx) {
            return;
        }
        let text = TextSelection::selected_text(window, cx);
        if self.place == Place::Center {
            cx.defer_in(window, |this, window, cx| {
                let focus = this.prompt.read(cx).focus_handle(cx);
                focus.focus(window, cx);
            });
        }
        cx.emit(ChatRequest::Copied(text));
    }
    pub(in crate::kagan) fn say_copied(&mut self, cx: &mut Context<Self>) {
        self.prompt.update(cx, |prompt, cx| {
            let end = prompt.selected_range().end;
            prompt.set_selected_range(end..end, cx);
        });
        cx.notify();
    }
    pub(super) fn answering(&self, cx: &App) -> bool {
        self.running(cx) && self.busy(cx)
    }
    pub(super) fn busy(&self, cx: &App) -> bool {
        self.thread_state(cx).is_some_and(|(_, busy)| busy)
    }
    pub(super) fn running(&self, cx: &App) -> bool {
        self.thread_state(cx)
            .is_some_and(|(status, _)| status.running())
            || crate::HostClient::global(cx).resting(&self.thread, cx)
    }
    pub(super) fn archived(&self, cx: &App) -> bool {
        crate::HostClient::global(cx)
            .thread(&self.thread, cx)
            .is_some_and(|thread| thread.archived_at.is_some())
    }
    pub(super) fn thread_state(&self, cx: &App) -> Option<(kg_domain::ThreadStatus, bool)> {
        crate::HostClient::global(cx).thread_state(&self.thread, cx)
    }
    pub(super) fn who(&self, cx: &App) -> SharedString {
        crate::HostClient::global(cx)
            .thread(&self.thread, cx)
            .map_or_else(
                || "Agent".into(),
                |thread| program_label(&thread.provider).into(),
            )
    }
}
impl Focusable for ChatView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.prompt.read(cx).focus_handle(cx)
    }
}
