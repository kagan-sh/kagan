use std::collections::{BTreeMap, BTreeSet};

use gpui::{
    App, AppContext as _, Context, FocusHandle, Focusable, ScrollHandle, SharedString,
    Subscription, Window,
};
use kg_core::{Workspace, WorkspaceEvent};
use kg_domain::{ThreadId, program_label};
use kg_kit::base::TextSelection;
use kg_kit::component::input::TextareaState;
use kg_kit::component::message_scroller::MessageScrollerState;

use super::handoff::Handoff;
use super::log::Pages;
use super::part;
use super::{ActivePopover, BOX_ROWS, ChatView, TICK, Ticker};
use super::{above, attach, draft, embed, meridian, picker};
use crate::design::note::ComposerNote;
use crate::kagan::attention;
use crate::kagan::{Kagan, Shown, screen};

// The box's own keys, taken before the text area's bindings and the window's Escape: lists take
// arrows and Enter while open, and Backspace at caret 0 pops the last thread reference pill.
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
    attachments: Vec<attach::Staged>,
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
        attachments: found
            .attachments
            .iter()
            .cloned()
            .map(attach::Staged::new)
            .collect(),
        thread_refs: found.thread_refs.clone(),
        handoff: found.handoff.clone(),
    };
    prompt.update(cx, |prompt, cx| {
        prompt.set_value(found.text, window, cx);
        prompt.set_selected_range(end..end, cx);
    });
    restored
}

impl ChatView {
    pub(crate) fn new(
        thread: ThreadId,
        kagan: gpui::WeakEntity<Kagan>,
        place: embed::Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let prompt = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, BOX_ROWS));
        // Back in this thread, the box holds the draft waiting for it, with the caret after it.
        // A box built for a thread starts with an empty history, so the restore is not an edit.
        let restored = restore_draft(&thread, &prompt, window, cx);
        let prompt_watch = cx.subscribe_in(&prompt, window, |this, _, event, window, cx| {
            this.prompt_event(event, window, cx);
        });
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        // The list lives inside this view's element tree, so a scroll that changes what the
        // scroller draws (the jump button, the bottom fade) has to bring the view back, and a
        // scroll to the top asks for the page above it.
        let scroller_watch = cx.observe(&scroller, |this, _, cx| {
            this.older_at_top(cx);
            cx.notify();
        });
        let keys = box_keys(window, cx);
        let cards = cx.new(|_| above::Cards::new(kagan.clone()));
        // A permission this thread waits on takes the box's place, so the card comes and goes
        // with the questions, not with the transcript.
        let attention = attention::global(cx);
        let questions = cx.observe_in(&attention, window, |this, _, window, cx| {
            this.question_left(window, cx);
            this.sync(cx);
            cx.notify();
        });
        let events = cx.subscribe(&Workspace::global(cx), |this, _, event, cx| {
            // Another thread's events are not this transcript's work: the fold meets the log
            // once per event that is this thread's, and the state's own changes.
            let sync = match event {
                WorkspaceEvent::Event { event, .. } if event.thread_id == this.thread => {
                    this.absorb(event, cx);
                    false
                }
                WorkspaceEvent::Changed => {
                    if !this.visible {
                        return;
                    }
                    this.sync_folder(cx);
                    this.read_children(cx);
                    true
                }
                WorkspaceEvent::Queue(id)
                | WorkspaceEvent::Waiting(id)
                | WorkspaceEvent::Finished(id) => *id == this.thread,
                _ => false,
            };
            if sync {
                this.sync(cx);
            }
        });
        let folder_key = crate::kagan::ThreadKey::of(thread.clone(), cx);
        let mut this = Self {
            thread,
            kagan,
            place,
            transcript: part::Transcript::default(),
            pages: Pages::Waiting,
            pending: Vec::new(),
            events: Vec::new(),
            older_task: None,
            prompt,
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
            files: picker::Files::Idle,
            folder_key,
            command_hint: None,
            editing: None,
            message_focus: BTreeMap::new(),
            working: false,
            visible: true,
            row_width: None,
            track_height: None,
            meridian: meridian::new(window, cx),
            ticker: Ticker::default(),
            column: None,
            notice: None,
            sending: None,
            controls_focus: cx.focus_handle(),
            project_focus: None,
            cards,
            asking: false,
            load_task: None,
            _events: events,
            _prompt: prompt_watch,
            _scroller: scroller_watch,
            _questions: questions,
            _keys: keys,
        };
        if place == embed::Place::Embedded {
            let chat = cx.weak_entity();
            embed::register(&this.thread, chat, cx);
        }
        this.load(cx);
        this
    }

    pub(crate) fn thread(&self) -> &ThreadId {
        &self.thread
    }

    // What the list reports: how many rows it holds, the row at the top, and whether the reader
    // has left the tail. The indicator draws from this state.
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

    // How often the meridian's marks have been built, for the test that a frame reads them.
    #[cfg(test)]
    pub(crate) fn mark_builds(&self) -> usize {
        self.transcript.mark_builds
    }

    pub(crate) fn draft(&self, cx: &App) -> String {
        self.prompt.read(cx).value().to_string()
    }

    pub(crate) fn set_draft(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt
            .update(cx, |prompt, cx| prompt.replace_all(text, window, cx));
        cx.notify();
    }

    // Review comments land in the box, under whatever the person already typed, so they read and
    // send them from there.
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
        // The caret waits after the comments, so the person's next word does not land inside them.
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

    // A chat shown again keeps its fold and starts where a fresh one did: at its newest row, with
    // the draft waiting rather than as an undo step. A first page that failed is
    // read again, because the view is kept and nothing else would read it.
    pub(crate) fn reshown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visible = true;
        self.sync_folder(cx);
        let restored = restore_draft(&self.thread, &self.prompt, window, cx);
        self.thread_refs = restored.thread_refs;
        self.attachments = restored.attachments;
        self.handoff = restored.handoff;
        if self.pages == Pages::Unread {
            self.load(cx);
        }
        self.read_children(cx);
        self.sync(cx);
        self.scroller
            .update(cx, MessageScrollerState::scroll_to_end);
        cx.notify();
    }

    pub(super) fn sync(&mut self, cx: &mut Context<Self>) {
        let plan = self
            .transcript
            .plan()
            .map(|(id, entries)| (id, entries.to_vec()));
        self.cards.update(cx, |cards, cx| cards.set_plan(plan, cx));
        // A turn held on a permission is not working: the card is the one thing to do.
        self.working =
            self.answering(cx) && self.asked(cx).is_none() && !self.transcript.live_last();
        let desired = self.transcript.rows.len()
            + usize::from(self.working)
            + usize::from(self.awaiting(cx).is_some());
        let current = self.scroller.read(cx).item_count();
        if desired > current {
            _ = self
                .scroller
                .update(cx, |state, cx| state.append(desired - current, cx));
        } else if desired < current {
            _ = self
                .scroller
                .update(cx, |state, cx| state.splice(desired..current, 0, cx));
        }
        self.tick(cx);
        if self.visible {
            cx.notify();
        }
    }

    // Starts the one ticker when a busy row begins counting and lets it stop with the last one,
    // so a running step's time moves every second without an event and an idle chat wakes for nothing.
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
        let children = {
            let workspace = Workspace::global(cx);
            let workspace = workspace.read(cx);
            workspace
                .thread_entities()
                .filter_map(|thread| {
                    let record = thread.read(cx).record();
                    (record.parent_thread_id.as_ref() == Some(&self.thread)
                        && record.status.running())
                    .then(|| (record.id.clone(), SharedString::from(record.title.clone())))
                })
                .collect::<Vec<_>>()
        };
        self.cards
            .update(cx, |cards, cx| cards.set_children(children, cx));
    }

    pub(super) fn toggle(&mut self, key: part::RowKey, cx: &mut Context<Self>) {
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

    // A release over the transcript copies the words its window selection crossed; the prompt box
    // is the person's own field and keeps its selection, so it never comes here.
    pub(super) fn copied_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !TextSelection::has_selection(window, cx) {
            return;
        }
        let text = TextSelection::selected_text(window, cx);
        // The kit took the keyboard to select the words, and a copied page leaves it nowhere, so
        // the center's box takes it back: the next keystroke and Enter continue the draft. The
        // text is read first, because focusing can clear the selection, and the move waits for
        // the release's own handlers so nothing later in the dispatch can take it back. An embed
        // never takes the window's keyboard.
        if self.place == embed::Place::Center {
            cx.defer_in(window, |this, window, cx| {
                let focus = this.prompt.read(cx).focus_handle(cx);
                focus.focus(window, cx);
            });
        }
        let note = cx.weak_entity();
        let kagan = self.kagan.clone();
        _ = kagan.update(cx, |_, cx| Kagan::copied(text, Some(note), cx));
    }

    // A copy made elsewhere drops the box's highlight, and the caret stays where the selection
    // ended, so the next keystroke continues the draft.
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
    }

    pub(super) fn archived(&self, cx: &App) -> bool {
        Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .is_some_and(|thread| thread.read(cx).record().archived_at.is_some())
    }

    pub(super) fn thread_state(&self, cx: &App) -> Option<(kg_domain::ThreadStatus, bool)> {
        Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .map(|thread| (thread.read(cx).record().status, thread.read(cx).busy()))
    }

    pub(super) fn who(&self, cx: &App) -> SharedString {
        Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .map_or_else(
                || "Agent".into(),
                |thread| program_label(&thread.read(cx).record().provider).into(),
            )
    }
}

impl Kagan {
    // The chat on screen, for the UI driver's attach step; a terminal thread has none.
    pub(crate) fn shown_chat(&self) -> Option<gpui::Entity<ChatView>> {
        match self.screen.current() {
            screen::Center::Work(Shown::Chat(view)) => Some(view.clone()),
            _ => None,
        }
    }
}

// The UI driver's attach step: the same path a drop takes, on the chat in the window the driver
// named. It runs inside that window's own update, so it reads the window rather than reopening
// one, and a window that is not kagan's own (About) has no chat to attach to.
pub(crate) fn attach_file(
    path: std::path::PathBuf,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), kg_domain::OpError> {
    let Some((handle, kagan)) = crate::kagan::window::front(cx) else {
        return Err(kg_domain::OpError::NotFound("no window has a chat".into()));
    };
    if handle != window.window_handle() {
        return Err(kg_domain::OpError::NotFound(
            "this window has no chat".into(),
        ));
    }
    let chat = kagan
        .update(cx, |kagan, _| kagan.shown_chat())
        .ok_or_else(|| kg_domain::OpError::NotFound("this screen has no chat".into()))?;
    chat.update(cx, |chat, cx| {
        chat.attach_paths(vec![path], window, cx);
    });
    Ok(())
}

impl Focusable for ChatView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.prompt.read(cx).focus_handle(cx)
    }
}
