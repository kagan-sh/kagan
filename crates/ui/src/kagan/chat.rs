use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use crate::theme::TypeScale as _;
use gpui_kit::base::TextSelection;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Bounds, Context, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Render,
    ScrollHandle, SharedString, StyleRefinement, Styled as _, Subscription, Window, actions, div,
    px,
};
use kg_core::{Workspace, WorkspaceEvent};
use kg_domain::{
    EVENTS_PAGE, EVENTS_PAGE_MAX, Event, EventKind, Op, OpError, OpResult, Order, ProviderCatalog,
    ThreadCommand, ThreadId, ThreadOp, ThreadOption, program_label,
};

use handoff::Handoff;

use crate::design::geometry::chat::TRANSCRIPT_ROW_INSET;
use crate::design::note::ComposerNote;
use crate::design::{IconButton, SpaceStep, fixed, space};
use crate::kagan::attention;
use crate::kagan::controls::reported;
use crate::kagan::{CancelTurn, ContinueInNewThread, EditMessage, Kagan, SendChat, Shown, screen};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

mod above;
mod attach;
mod body;
mod card;
mod composer;
pub(crate) mod draft;
mod edit;
mod embed;
mod handoff;
mod kind;
mod meridian;
mod message;
mod mode;
mod option_menu;
mod part;
mod picker;
pub(crate) mod project;
pub(crate) mod prototype;
mod queue;
mod refs;
mod work;

use message::{message_view, notice_view};

pub(crate) use embed::{Place, boxed, shown_threads};
pub(crate) use kind::{cut, step};

// A thread that starts as a chat holds its first message in the box, where the model, effort and
// mode chips are, instead of having it typed into a terminal.
pub(crate) fn seed(thread: &ThreadId, text: String, cx: &mut App) {
    draft::keep(thread, text, Vec::new(), cx);
}

pub(crate) const CONTEXT: &str = "Chat";

// Enter in a composer card takes the row the keyboard stands on; the popover's own Enter would
// close the card instead.
actions!(chat, [PickComposerRow]);

// The theme's selection orders its runs by document order, not by the order a frame painted them,
// so every run of a row takes its place from the row's first event, its block in the row, and its
// part in that block. A command and its output are two blocks, so each keeps its own lines whole.
pub(super) fn order(row: u64, place: u32, part: u32) -> u64 {
    (row.saturating_mul(2).saturating_add(u64::from(place)))
        .saturating_mul(u64::from(PARTS))
        .saturating_add(u64::from(part.min(PARTS - 1)))
}

// How much of a chat's log it holds: nothing until its newest page arrives, and then what waits
// above the oldest event held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Pages {
    #[default]
    Waiting,
    // The newest page did not come: the live events alone are drawn, and showing the thread again
    // reads it.
    Unread,
    Held {
        above: Above,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Above {
    // A page waits above the oldest event held.
    More,
    // The log starts at the oldest event held, or a page above came back empty.
    End,
    // The page above did not come: the next reach of the top asks for it again.
    Failed,
}

// One page of a thread's log, oldest first, and what waits above it.
struct Page {
    events: Vec<Event>,
    above: Above,
    options: Vec<ThreadOption>,
    commands: Vec<ThreadCommand>,
}

// A block can hold a heredoc, so its lines get more room than a row's two blocks need.
const PARTS: u32 = 1 << 20;

// The prompt box draws one line and grows to this many before it scrolls on its own.
const BOX_ROWS: usize = 6;

// The one small card open under a composer control: the mode's values or the + menu.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum ComposerMenu {
    Attach,
    Mode(String),
}

impl ComposerMenu {
    pub(super) fn is_mode(&self, id: &str) -> bool {
        matches!(self, Self::Mode(open) if open == id)
    }
}

// Only one popover may be open over the composer at once: the model/options card, a small
// composer menu (`+` or mode), the `/` / `@` picker, or the project picker.
enum ActivePopover {
    Option(option_menu::Menu),
    Composer(ComposerMenu),
    Picker(picker::Picker),
    Project(crate::kagan::project_picker::ProjectPicker),
}

// The interval a running step's time counts in, so it never needs an event to move.
const TICK: Duration = Duration::from_secs(1);

// The waiting message the person is rewriting, with its own box and the Enter that saves it.
use edit::Editing;

// The one clock a transcript's live times tick on: while a row counts, the task brings a frame a
// second; when the last one ends it stops, so an idle chat wakes for nothing.
#[derive(Default)]
struct Ticker {
    // Whether a row still counts: read by the task each second, and set by every sync.
    live: bool,
    // Whether the task is still looping, so a start after a stop makes a new one.
    running: bool,
    task: Option<gpui_kit::Task<()>>,
}

pub(crate) struct ChatView {
    thread: ThreadId,
    kagan: gpui_kit::WeakEntity<Kagan>,
    place: embed::Place,
    transcript: part::Transcript,
    pages: Pages,
    pending: Vec<Event>,
    // The log this transcript holds, ascending, so the page above refolds into it.
    events: Vec<Event>,
    older_task: Option<gpui_kit::Task<()>>,
    prompt: gpui_kit::Entity<TextareaState>,
    // The files the next send carries, in the order the box draws them.
    attachments: Vec<attach::Staged>,
    pub(super) thread_refs: Vec<ThreadId>,
    pub(super) handoff: Option<Handoff>,
    pub(super) acp_catalog: Option<Vec<ProviderCatalog>>,
    catalog_task: Option<gpui_kit::Task<()>>,
    scroller: gpui_kit::Entity<MessageScrollerState>,
    more: BTreeSet<u64>,
    // The one open popover over the composer, and the scroll the mode card keeps so a long list
    // opens on the value in force and follows the keyboard.
    popover: Option<ActivePopover>,
    composer_scroll: ScrollHandle,
    // The token a list was closed with, until the person types something else.
    dismissed: Option<String>,
    // The folder's files, read once per chat.
    files: picker::Files,
    // The command a picked draft leads with, and the hint it asked for.
    command_hint: Option<(String, String)>,
    editing: Option<Editing>,
    message_focus: BTreeMap<u64, FocusHandle>,
    working: bool,
    // The width the transcript's rows had at the last paint, which a row cuts its title to, and
    // the height of the scroll track, which a tick's place in the transcript is mapped onto.
    row_width: Option<f32>,
    track_height: Option<f32>,
    meridian: meridian::Meridian,
    ticker: Ticker,
    // The composer's column width at the last paint, so a card open over a column that moved asks
    // for the frame that redraws it at the new width.
    column: Option<f32>,
    notice: Option<ComposerNote>,
    sending: Option<gpui_kit::Task<()>>,
    // The focus path of the composer's controls row, so the row's reveal covers every Tab stop in
    // it, including a plugin's prompt buttons, without naming each handle.
    controls_focus: FocusHandle,
    project_focus: Option<FocusHandle>,
    cards: above::Cards,
    children: Vec<(ThreadId, SharedString)>,
    asking: bool,
    load_task: Option<gpui_kit::Task<()>>,
    // A seeded thread never takes the agent's connection, so a test stands in for a live turn.
    #[cfg(test)]
    pretend_answering: Option<()>,
    _events: Subscription,
    _prompt: Subscription,
    _scroller: Subscription,
    _questions: Subscription,
    _keys: Subscription,
}

// The box's own keys, taken before the text area's bindings and the window's Escape: lists take
// arrows and Enter while open, and Backspace at caret 0 pops the last thread reference pill.
fn box_keys(window: &Window, cx: &mut Context<ChatView>) -> Subscription {
    let this = cx.weak_entity();
    let here = window.window_handle();
    cx.intercept_keystrokes(move |event, window, cx| {
        if window.window_handle() != here {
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
    prompt: &gpui_kit::Entity<TextareaState>,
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
    fn picker(&self) -> Option<&picker::Picker> {
        match &self.popover {
            Some(ActivePopover::Picker(p)) => Some(p),
            _ => None,
        }
    }

    fn picker_mut(&mut self) -> Option<&mut picker::Picker> {
        match &mut self.popover {
            Some(ActivePopover::Picker(p)) => Some(p),
            _ => None,
        }
    }

    // One panel at a time: a small card takes the place of the model card or a list over the box.
    pub(super) fn open_composer_menu(&mut self, menu: ComposerMenu, cx: &mut Context<Self>) {
        self.popover = Some(ActivePopover::Composer(menu));
        cx.notify();
    }

    pub(super) fn close_composer_menu(&mut self, cx: &mut Context<Self>) {
        if matches!(self.popover, Some(ActivePopover::Composer(_))) {
            self.popover = None;
            cx.notify();
        }
    }

    pub(super) fn close_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old) = self.popover.take() else {
            return;
        };
        if matches!(old, ActivePopover::Option(_) | ActivePopover::Project(_)) {
            window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    // The box goes with this view when the center shows another thread, so every change is kept
    // with its thread. A keystroke touches the text alone: the files already kept for that thread
    // stay where they are, so typing never copies their bytes.
    fn prompt_event(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(event, InputEvent::Change) {
            // The first keystroke clears the note the person just earned: it was about the box
            // as it stood before they typed.
            self.notice = None;
            let text = self.prompt.read(cx).value().to_string();
            draft::text(&self.thread, text, cx);
            self.track_picker(cx);
        }
        match event {
            InputEvent::PressEnter {
                shift: false,
                secondary: false,
            } => self.submit(window, cx),
            // The secondary Enter sends now: it cancels the reply and holds this text first.
            InputEvent::PressEnter {
                shift: false,
                secondary: true,
            } => self.steer_draft(window, cx),
            _ => {}
        }
    }

    pub(crate) fn new(
        thread: ThreadId,
        kagan: gpui_kit::WeakEntity<Kagan>,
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
            command_hint: None,
            editing: None,
            message_focus: BTreeMap::new(),
            working: false,
            row_width: None,
            track_height: None,
            meridian: meridian::new(window, cx),
            ticker: Ticker::default(),
            column: None,
            notice: None,
            sending: None,
            controls_focus: cx.focus_handle(),
            project_focus: None,
            cards: above::Cards::default(),
            children: Vec::new(),
            asking: false,
            load_task: None,
            #[cfg(test)]
            pretend_answering: None,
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
    pub(super) fn paste_review(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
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

    // A chat shown again keeps its fold and starts where a fresh one did: at its newest row, with
    // the draft waiting rather than as an undo step (decision 294). A first page that failed is
    // read again, because the view is kept and nothing else would read it.
    pub(crate) fn reshown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let restored = restore_draft(&self.thread, &self.prompt, window, cx);
        self.thread_refs = restored.thread_refs;
        self.attachments = restored.attachments;
        self.handoff = restored.handoff;
        if self.pages == Pages::Unread {
            self.load(cx);
        }
        self.scroller
            .update(cx, MessageScrollerState::scroll_to_end);
        cx.notify();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let read = read_page(&self.thread, None, cx);
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            _ = this.update(cx, |this, cx| {
                if let Ok(page) = read {
                    this.pages = Pages::Held { above: page.above };
                    this.events = page.events;
                    // A live event that landed while the page was read joins it once, by seq.
                    let pending = std::mem::take(&mut this.pending);
                    let last = this.events.last().map_or(0, |event| event.seq);
                    this.events
                        .extend(pending.into_iter().filter(|event| event.seq > last));
                    this.transcript.fold_from(&this.events);
                    if this.transcript.options.is_empty() {
                        this.transcript.options = page.options;
                    }
                    if this.transcript.commands.is_empty() {
                        this.transcript.commands = page.commands;
                    }
                } else {
                    // A load that fails still ends the wait: the live events behind it are drawn,
                    // and the box says why the log is missing.
                    this.pages = Pages::Unread;
                    let pending = std::mem::take(&mut this.pending);
                    for event in &pending {
                        this.absorb(event, cx);
                    }
                }
                this.read_children(cx);
                this.sync(cx);
                cx.notify();
            });
        }));
    }

    // The page above the oldest event held joins the transcript, and the reading position stays
    // on the row the person was on.
    fn older_page(&mut self, cx: &mut Context<Self>) {
        let Some(first) = self.events.first().map(|event| event.seq) else {
            return;
        };
        if !self.older_waits() || self.older_task.is_some() {
            return;
        }
        let read = read_page(&self.thread, Some(first), cx);
        self.older_task = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            _ = this.update(cx, |this, cx| {
                this.older_task = None;
                let Ok(page) = read else {
                    // The page will not come: the box says so, and the next reach of the top asks
                    // again.
                    this.pages = Pages::Held {
                        above: Above::Failed,
                    };
                    cx.notify();
                    return;
                };
                if page.events.is_empty() {
                    this.pages = Pages::Held { above: Above::End };
                    return;
                }
                this.pages = Pages::Held { above: page.above };
                let mut events = page.events;
                events.append(&mut this.events);
                this.events = events;
                this.refold(cx);
            });
        }));
    }

    fn older_waits(&self) -> bool {
        matches!(
            self.pages,
            Pages::Held {
                above: Above::More | Above::Failed
            }
        )
    }

    // Why the transcript is missing a page, in one line under the box.
    pub(super) fn page_problem(&self) -> Option<&'static str> {
        match self.pages {
            Pages::Unread => Some("Could not read this chat's log. Open the thread again to try."),
            Pages::Held {
                above: Above::Failed,
            } => Some("Could not load older events. Scroll up to try again."),
            Pages::Waiting
            | Pages::Held {
                above: Above::More | Above::End,
            } => None,
        }
    }

    // Rebuilds the rows from the whole log held. The list keeps the row the person was reading at
    // the top, so the page that arrives above it never moves the words under the pointer.
    fn refold(&mut self, cx: &mut Context<Self>) {
        let anchor = self.scroller.read(cx).logical_scroll_top();
        let held = self.transcript.rows.get(anchor.item_ix).map(|row| row.id);
        let shown = self.scroller.read(cx).item_count();
        self.transcript.fold_from(&self.events);
        let rows = self.transcript.rows.len();
        // The row an event seq sits in: the first row whose own first event is not after it.
        let at = held.map(|id| {
            self.transcript
                .rows
                .partition_point(|row| row.id <= id)
                .saturating_sub(1)
        });
        self.scroller.update(cx, |state, cx| {
            state.splice(0..shown, rows, cx);
            // A scroll still landing after the list was rebuilt reaches a row no longer here, so
            // the list stays where it is until a row names its place.
            if let Some(at) = at {
                state.scroll_to_offset(
                    gpui_kit::ListOffset {
                        item_ix: at,
                        offset_in_item: anchor.offset_in_item,
                    },
                    cx,
                );
            }
        });
        self.refresh_commands();
        self.sync(cx);
    }

    // The person reached the top of what this transcript holds: the page above it joins.
    // shortcut: a page that folds to no rows asks for the next one, so a log of thousands of
    // consecutive plan or usage events costs one read a page; upgrade with a row-aware page size
    // if such a log ever exists.
    fn older_at_top(&mut self, cx: &mut Context<Self>) {
        if self.older_task.is_some() || !self.older_waits() {
            return;
        }
        if self.scroller.read(cx).logical_scroll_top().item_ix > 0 {
            return;
        }
        self.older_page(cx);
    }

    fn absorb(&mut self, event: &Event, cx: &mut Context<Self>) {
        if event.thread_id == self.thread && matches!(event.kind, EventKind::Rewound { .. }) {
            self.events.clear();
            self.pending.clear();
            self.pages = Pages::Waiting;
            self.older_task = None;
            self.message_focus.clear();
            self.transcript.fold_from(&[]);
            self.transcript.options.clear();
            self.transcript.commands.clear();
            self.load(cx);
            self.sync(cx);
            cx.notify();
            return;
        }
        if self.pages == Pages::Waiting {
            self.pending.push(event.clone());
            return;
        }
        self.events.push(event.clone());
        if let part::Fold::Dirty(from) = self.transcript.absorb(event) {
            self.sync(cx);
            let count = self.scroller.read(cx).item_count();
            let _ = self.scroller.update(cx, |state, cx| {
                state.remeasure_items(from.min(count)..count, cx)
            });
        }
        if matches!(&event.kind, EventKind::Commands { .. }) {
            self.refresh_commands();
        }
        cx.notify();
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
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
        cx.notify();
    }

    // Starts the one ticker when a row begins counting and lets it stop with the last one, so a
    // running step's time moves every second without an event and an idle chat wakes for nothing.
    fn tick(&mut self, cx: &mut Context<Self>) {
        self.ticker.live = self.running(cx) && self.transcript.ticking();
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

    fn row_changed(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        self.scroller
            .update(cx, |state, cx| state.remeasure_items(index..index + 1, cx))
    }

    fn read_children(&mut self, cx: &App) {
        let workspace = Workspace::global(cx);
        let workspace = workspace.read(cx);
        self.children = workspace
            .thread_records(cx)
            .into_iter()
            .filter(|thread| {
                thread.parent_thread_id.as_ref() == Some(&self.thread) && thread.status.running()
            })
            .map(|thread| (thread.id, SharedString::from(thread.title)))
            .collect();
    }

    fn toggle(&mut self, key: part::RowKey, cx: &mut Context<Self>) {
        let answering = self.answering(cx);
        if let Some(index) = self.transcript.toggle(key, answering) {
            self.row_changed(index, cx);
        }
        cx.notify();
    }

    fn is_open(&self, index: usize, cx: &App) -> bool {
        self.transcript.is_open(index, self.answering(cx))
    }

    fn toggle_more(&mut self, row: u64, cx: &mut Context<Self>) {
        if !self.more.remove(&row) {
            self.more.insert(row);
        }
        if let Some(index) = self.transcript.rows.iter().position(|line| line.id == row) {
            self.row_changed(index, cx);
        }
        cx.notify();
    }

    fn say(&mut self, text: String, cx: &mut Context<Self>) {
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
    pub(super) fn say_copied(&mut self, cx: &mut Context<Self>) {
        self.prompt.update(cx, |prompt, cx| {
            let end = prompt.selected_range().end;
            prompt.set_selected_range(end..end, cx);
        });
        cx.notify();
    }

    fn run(
        &mut self,
        op: Op,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(
            &mut Self,
            Result<kg_domain::OpResult, kg_domain::OpError>,
            &mut Window,
            &mut Context<Self>,
        ) + 'static,
    ) {
        if self.sending.is_some() {
            return;
        }
        let sent = Workspace::dispatch(op, cx);
        self.sending = Some(cx.spawn_in(window, async move |this, cx| {
            let result = sent.await;
            _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                done(this, result, window, cx);
                cx.notify();
            });
        }));
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.handoff.is_some() {
            self.submit_handoff(window, cx);
            return;
        }
        let text = self.prompt.read(cx).value().trim().to_owned();
        let mut attachments = self.attachments();
        attachments.extend(self.mention_attachments(cx));
        if text.is_empty() && attachments.is_empty() {
            self.notice = Some(ComposerNote::hint("Type a prompt or add a file."));
            cx.notify();
            return;
        }
        let op = Op::Thread(ThreadOp::Input {
            id: self.thread.clone(),
            terminal: None,
            text,
            attachments,
        });
        self.run(op, window, cx, |this, result, window, cx| match result {
            Ok(_) => {
                this.notice = None;
                this.prompt
                    .update(cx, |prompt, cx| prompt.set_value("", window, cx));
                this.clear_attachments(cx);
                this.thread_refs.clear();
                draft::keep_all(
                    &this.thread,
                    String::new(),
                    Vec::new(),
                    Vec::new(),
                    None,
                    cx,
                );
            }
            Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
        });
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let op = Op::Thread(ThreadOp::Cancel {
            id: self.thread.clone(),
        });
        self.run(op, window, cx, |this, result, _window, _cx| {
            if let Err(error) = result {
                this.notice = Some(ComposerNote::failed(format!("{error}")));
            }
        });
    }

    // Start again sends its own thread, so an embed starts its thread and not the one on screen.
    fn start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let op = Op::Thread(ThreadOp::StartAgain {
            id: self.thread.clone(),
        });
        self.run(op, window, cx, |this, result, _window, _cx| {
            if let Err(error) = result {
                this.notice = Some(ComposerNote::failed(format!(
                    "Could not start the thread again: {error}"
                )));
            }
        });
    }

    // Escape cancels this chat's reply; with none to cancel it goes on, so a page behind it closes.
    fn cancel_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.answering(cx) {
            cx.propagate();
            return;
        }
        self.cancel(window, cx);
    }

    fn answering(&self, cx: &App) -> bool {
        #[cfg(test)]
        if self.pretend_answering.is_some() {
            return true;
        }
        self.thread_state(cx)
            .is_some_and(|(status, busy)| status.running() && busy)
    }

    // A test stands in for the live turn a seeded thread cannot have.
    #[cfg(test)]
    pub(crate) fn pretend_answering(&mut self, cx: &mut Context<Self>) {
        self.pretend_answering = Some(());
        self.sync(cx);
    }

    fn running(&self, cx: &App) -> bool {
        self.thread_state(cx)
            .is_some_and(|(status, _)| status.running())
    }

    fn archived(&self, cx: &App) -> bool {
        Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .is_some_and(|thread| thread.read(cx).record().archived_at.is_some())
    }

    fn thread_state(&self, cx: &App) -> Option<(kg_domain::ThreadStatus, bool)> {
        Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .map(|thread| (thread.read(cx).record().status, thread.read(cx).busy()))
    }

    fn who(&self, cx: &App) -> SharedString {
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
    pub(crate) fn shown_chat(&self) -> Option<gpui_kit::Entity<ChatView>> {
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

impl Render for ChatView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_with(None, window, cx)
    }
}

impl ChatView {
    pub(crate) fn render_with(
        &mut self,
        transcript: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let answering = self.answering(cx);
        let running = self.running(cx);
        let body = match transcript {
            Some(transcript) => transcript,
            None => self.transcript(window, cx).into_any_element(),
        };
        let below = composer::bottom(self, answering, running, window, cx);
        // An embed names its thread: two panels can show the same agent's two transcripts.
        let title = (self.place == embed::Place::Embedded).then(|| {
            Workspace::global(cx)
                .read(cx)
                .thread(&self.thread)
                .map_or_else(
                    || self.thread.0.clone(),
                    |thread| thread.read(cx).record().title.clone(),
                )
        });
        v_flex()
            .size_full()
            .min_h_0()
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &CancelTurn, window, cx| this.cancel_turn(window, cx)))
            .on_action(cx.listener(|this, _: &SendChat, window, cx| this.steer_draft(window, cx)))
            .on_action(
                cx.listener(|this, _: &EditMessage, window, cx| this.edit_message(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ContinueInNewThread, window, cx| {
                this.continue_thread(window, cx);
            }))
            .when_some(title, |root, title| {
                root.child(
                    div()
                        .id("chat-embedded-thread")
                        .ui_observe_as(Facts::label("Thread", title.clone()))
                        .flex_none()
                        .px(px(space(SpaceStep::Lg, cx)))
                        .pt(px(space(SpaceStep::Sm, cx)))
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(title),
                )
            })
            .child(body)
            .child(below)
            .into_any_element()
    }
}

impl ChatView {
    // The question this thread waits on, as the one quiet line the transcript keeps for it.
    fn awaiting(&self, cx: &App) -> Option<SharedString> {
        let attention = attention::global(cx);
        let asked = attention
            .read(cx)
            .questions
            .iter()
            .find(|asked| asked.thread_id == self.thread && !asked.is_permission())?;
        Some(format!("Waiting for answer {}", asked.title).into())
    }

    fn transcript(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        let scroller = self.scroller.clone();
        let empty = self.transcript.rows.is_empty();
        let empty_text = composer::empty_text(self, cx);
        let meridian = meridian::render(self, &weak, window, cx);
        // The row the top cuts, so its edge dissolves like the bottom's, and whether the reader is
        // away from the live end, which is the one time the way back is drawn.
        let top = scroller.read(cx).logical_scroll_top();
        let cut = top.item_ix > 0 || top.offset_in_item > px(0.);
        let away = scroller.read(cx).is_scrolled_up();
        // One rhythm for the whole transcript: 8 px at its ends, then 8 px under every top-level
        // row, so a turn, its answer and the next turn read as three blocks. The scroller fills the
        // panel and every row carries the 16 px inset, so the bar sits at the panel's edge and the
        // words stay in the one column the box uses.
        let list = MessageScroller::new("chat-rows", scroller.clone(), move |index, window, cx| {
            row_at(&weak, index, window, cx)
        })
        .with_row_style(
            StyleRefinement::default()
                .px(px(TRANSCRIPT_ROW_INSET))
                .pb(px(0.)),
        )
        .with_list_style(
            StyleRefinement::default()
                .pt(px(space(SpaceStep::Sm, cx)))
                .pb(px(space(SpaceStep::Sm, cx))),
        )
        .with_bottom_fade(cx.theme().background)
        // The way back to the live end is kagan's own control, so it is in the accessibility tree
        // and on the Tab path; the kit's is drawn outside both.
        .jump_button(false);
        v_flex()
            .id("chat-transcript")
            .ui_container()
            .relative()
            .flex_1()
            .min_h_0()
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.copied_release(window, cx)),
            )
            // A release past the transcript's edge lands on a control that may swallow the
            // bubble, so the capture phase ends the selection here.
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.copied_release(window, cx)),
            )
            // Opt+Up and Opt+Down step between the person's messages while they read. The chord
            // is not bound anywhere else; in a text field the field keeps it.
            .capture_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, _, cx| {
                if !event.keystroke.modifiers.alt {
                    return;
                }
                let forward = match event.keystroke.key.as_str() {
                    "down" => true,
                    "up" => false,
                    _ => return,
                };
                this.meridian_step_prompt(forward, cx);
                cx.stop_propagation();
            }))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .when(empty, |column| {
                        column
                            .max_w(px(composer::COLUMN))
                            .mx_auto()
                            .w_full()
                            .px(px(space(SpaceStep::Lg, cx)))
                            .items_center()
                            .justify_center()
                            .child(nothing_yet(empty_text.clone().into(), cx))
                    })
                    .when(!empty, |column| {
                        // A row cuts its title to the width it had at the last paint, so the list
                        // tells the view how wide it is.
                        let measured = cx.weak_entity();
                        column.child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .on_children_prepainted(
                                    move |bounds: Vec<Bounds<Pixels>>, _, cx| {
                                        let width = bounds.first().map(|b| {
                                            b.size.width.as_f32() - 2. * TRANSCRIPT_ROW_INSET
                                        });
                                        let height = bounds.first().map(|b| b.size.height.as_f32());
                                        _ = measured.update(cx, |this, cx| {
                                            if this.row_width != width
                                                || this.track_height != height
                                            {
                                                this.row_width = width;
                                                this.track_height = height;
                                                // A size fixed during paint is the next frame's:
                                                // ask for that frame, once.
                                                let view = cx.entity_id();
                                                cx.defer(move |cx| cx.notify(view));
                                            }
                                        });
                                    },
                                )
                                .child(list),
                        )
                    }),
            )
            // The meridian is drawn after the top fade, and the fade ends before the scroll bar's
            // lane, so neither the top tick nor the bar's head is painted over.
            .when(cut, |root| root.child(top_fade(cx)))
            .children(meridian)
            .when(away, |root| {
                root.child(jump_to_latest(scroller.clone(), window, cx))
            })
    }

    fn compact(tokens: u64) -> String {
        if tokens >= 1_000_000 {
            format!("{}M", tokens / 1_000_000)
        } else if tokens >= 1_000 {
            format!("{}K", tokens / 1_000)
        } else {
            tokens.to_string()
        }
    }
}

// The one word a copy says, wherever its words came from and wherever they were shown.
impl Kagan {
    pub(super) fn said_copied(&mut self, cx: &mut Context<Self>) {
        // A copy never covers an Undo waiting where the toast would sit.
        if !self.toasts.holds_undo() {
            self.show_toast(super::toast::Toast::said("Copied".to_owned()), cx);
        }
    }
}

// The one line an empty transcript keeps, centred in the column the box uses.
fn nothing_yet(text: SharedString, cx: &App) -> AnyElement {
    div()
        .id("chat-empty")
        .ui_observe_as(Facts::label(text.clone(), text.clone()))
        .type_body(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

// The row the top cuts ends on its bubble's border, which reads as a bar under the header: the
// same fade the bottom keeps dissolves it, while the reader is away from the transcript's top. It
// stops where the kit's bar lane begins, so a scrolled bar's head keeps its colour.
fn top_fade(cx: &App) -> AnyElement {
    let ground = cx.theme().background;
    div()
        .id("chat-top-fade")
        .ui_container()
        .absolute()
        .left_0()
        .right(Scrollbar::width())
        .top_0()
        .h(px(space(SpaceStep::Xl, cx)))
        .bg(gpui_kit::linear_gradient(
            180.,
            gpui_kit::linear_color_stop(ground, 0.),
            gpui_kit::linear_color_stop(ground.opacity(0.), 1.),
        ))
        .into_any_element()
}

// The one way back to the live end: a circle over the transcript's foot that takes the keyboard
// and says its name, so a pointer, a key and a screen reader all reach it.
fn jump_to_latest(
    scroller: gpui_kit::Entity<MessageScrollerState>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let focus = crate::kagan::tab_stop(window, cx, "chat-jump-focus");
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(space(SpaceStep::Sm, cx)))
        .flex()
        .justify_center()
        .child(reported(
            "chat-jump",
            Facts {
                focus: Some(focus.clone()),
                ..Facts::button("Jump to latest")
            },
            IconButton::secondary(
                "chat-jump-button",
                gpui_kit::assets::IconName::ArrowDown,
                "Jump to latest",
            )
            .focus(&focus)
            .on_click(move |_, _, cx| {
                scroller.update(cx, MessageScrollerState::scroll_to_end);
            }),
        ))
        .into_any_element()
}

// One read of a thread's log, in the shape a page step asks for.
#[derive(Clone, Copy)]
struct Log {
    after: Option<u64>,
    before: Option<u64>,
    limit: u32,
    order: Order,
    kind: Option<&'static str>,
}

// One page of a thread's log, oldest first. The page starts at the first event of its oldest turn,
// so the fold a page shows is the fold the whole log shows: a page that starts inside a turn would
// draw that turn's steps loose, and fold them into a group when the page above brought its start.
// shortcut: a turn longer than one bounded read keeps a mid-turn page, and the pages above bring
// the rest of it; upgrade with a turn-aware store read if such a turn is common.
fn read_page(
    thread: &ThreadId,
    before: Option<u64>,
    cx: &mut App,
) -> gpui_kit::Task<Result<Page, OpError>> {
    let newest = read_log(
        thread,
        Log {
            after: None,
            before,
            limit: EVENTS_PAGE,
            order: Order::Desc,
            kind: None,
        },
        cx,
    );
    let offered = before.is_none().then(|| {
        (
            read_offered(thread, "options", cx),
            read_offered(thread, "commands", cx),
        )
    });
    let id = thread.clone();
    cx.spawn(async move |cx| {
        let newest = events_of(newest.await)?;
        let (options, commands) = match offered {
            Some((options_read, commands_read)) => (
                latest_options(events_of(options_read.await)?),
                latest_commands(events_of(commands_read.await)?),
            ),
            None => (Vec::new(), Vec::new()),
        };
        let older = newest.len() == EVENTS_PAGE as usize;
        let above = if older { Above::More } else { Above::End };
        let Some(oldest) = newest
            .last()
            .map(|event| (event.seq, event.kind == EventKind::TurnStarted))
        else {
            return Ok(Page {
                events: Vec::new(),
                above,
                options,
                commands,
            });
        };
        let (oldest_seq, starts_turn) = oldest;
        let mut events: Vec<Event> = newest.into_iter().rev().collect();
        if starts_turn {
            return Ok(Page {
                events,
                above,
                options,
                commands,
            });
        }
        let Some(start) = cx.update(|cx| turn_start(&id, oldest_seq, cx)).await? else {
            return Ok(Page {
                events,
                above,
                options,
                commands,
            });
        };
        let gap = cx.update(|cx| {
            read_log(
                &id,
                Log {
                    after: Some(start.saturating_sub(1)),
                    before: Some(oldest_seq),
                    limit: EVENTS_PAGE_MAX,
                    order: Order::Asc,
                    kind: None,
                },
                cx,
            )
        });
        let mut gap = events_of(gap.await)?;
        // A gap the read could not hold leaves the page as it came: prepending part of the turn
        // would hide the rest of it for good, and the pages above still bring every event.
        if u64::try_from(gap.len()).is_ok_and(|len| len == oldest_seq.saturating_sub(start)) {
            gap.append(&mut events);
            events = gap;
        }
        Ok(Page {
            events,
            above,
            options,
            commands,
        })
    })
}

fn read_offered(
    thread: &ThreadId,
    kind: &'static str,
    cx: &mut App,
) -> gpui_kit::Task<Result<OpResult, OpError>> {
    read_log(
        thread,
        Log {
            after: None,
            before: None,
            limit: 1,
            order: Order::Desc,
            kind: Some(kind),
        },
        cx,
    )
}

fn latest_options(events: Vec<Event>) -> Vec<ThreadOption> {
    events
        .into_iter()
        .rev()
        .find_map(|event| match event.kind {
            EventKind::Options { options } => Some(options),
            _ => None,
        })
        .unwrap_or_default()
}

fn latest_commands(events: Vec<Event>) -> Vec<ThreadCommand> {
    events
        .into_iter()
        .rev()
        .find_map(|event| match event.kind {
            EventKind::Commands { commands } => Some(commands),
            _ => None,
        })
        .unwrap_or_default()
}

// The seq of the newest turn's start above a seq, so a page can begin where the turn it holds part
// of began.
fn turn_start(
    thread: &ThreadId,
    before: u64,
    cx: &mut App,
) -> gpui_kit::Task<Result<Option<u64>, OpError>> {
    let read = read_log(
        thread,
        Log {
            after: None,
            before: Some(before),
            limit: 1,
            order: Order::Desc,
            kind: Some("turn.started"),
        },
        cx,
    );
    cx.spawn(async move |_| Ok(events_of(read.await)?.first().map(|event| event.seq)))
}

fn read_log(
    thread: &ThreadId,
    log: Log,
    cx: &mut App,
) -> gpui_kit::Task<Result<OpResult, OpError>> {
    Workspace::dispatch(
        Op::Thread(ThreadOp::Events {
            id: thread.clone(),
            after_seq: log.after,
            before_seq: log.before,
            limit: Some(log.limit),
            order: Some(log.order),
            kind: log.kind.map(str::to_owned),
            all: false,
        }),
        cx,
    )
}

fn events_of(result: Result<OpResult, OpError>) -> Result<Vec<Event>, OpError> {
    match result? {
        OpResult::Events(events) => Ok(events),
        _ => Err(OpError::Failed(
            "an events read answered another result".into(),
        )),
    }
}

fn row_at(
    weak: &gpui_kit::WeakEntity<ChatView>,
    index: usize,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    // The list's own 8 px closes the transcript, so the last row carries no gap of its own.
    let (row, rows, working, waiting) = weak
        .read_with(cx, |this, cx| {
            (
                this.transcript.rows.get(index).cloned(),
                this.transcript.rows.len(),
                this.working,
                this.awaiting(cx),
            )
        })
        .unwrap_or((None, 0, false, None));
    let tail = index + 1 == rows + usize::from(working) + usize::from(waiting.is_some());
    let gap = if tail { 0. } else { space(SpaceStep::Sm, cx) };
    let Some(row) = row else {
        let child = if index == rows && working {
            working_row(cx)
        } else {
            waiting.map_or_else(
                || div().into_any_element(),
                |waiting| {
                    div()
                        .id("chat-waiting")
                        .ui_observe_as(Facts::label(waiting.clone(), waiting.clone()))
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(waiting)
                        .into_any_element()
                },
            )
        };
        return column().pb(px(gap)).child(child).into_any_element();
    };
    let open = weak
        .read_with(cx, |this, cx| this.is_open(index, cx))
        .unwrap_or(false);
    let live = weak
        .read_with(cx, |this, cx| {
            this.running(cx) && index + 1 == this.transcript.rows.len()
        })
        .unwrap_or(false);
    column()
        .pb(px(gap))
        .child(work::row_element(&row, open, live, 0., weak, window, cx))
        .into_any_element()
}

// The one column the transcript and the prompt box share: the scroller fills the panel, so every
// row brings the column back to COLUMN wide and centres it.
fn column() -> gpui_kit::Div {
    div().max_w(px(composer::COLUMN)).mx_auto().w_full()
}

fn working_row(cx: &mut App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    div()
        .id("chat-working")
        .ui_observe_as(Facts::label("Working", "working"))
        .h(px(crate::theme::row_height(cx)))
        .flex()
        .items_center()
        .gap(px(fixed::GAP_ICON))
        .text_color(muted)
        .type_caption(cx)
        .child(crate::theme::Tone::Busy.mark(cx))
        .child("Working…")
        .into_any_element()
}
