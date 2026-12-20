use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use gpui::{App, FocusHandle, ScrollHandle, Subscription, actions};
use kg_domain::{Event, ProviderCatalog, ThreadId};
use kg_kit::component::input::TextareaState;
use kg_kit::component::message_scroller::MessageScrollerState;

use handoff::Handoff;

use crate::design::note::ComposerNote;
use crate::kagan::Kagan;

mod above;
mod actions;
mod attach;
mod body;
mod card;
mod composer;
pub(crate) mod draft;
mod edit;
mod embed;
mod handoff;
mod kind;
mod log;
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
mod render;
mod state;
mod work;

use log::Pages;
use message::{message_view, notice_view};

pub(crate) use state::attach_file;

pub(crate) use embed::{Place, boxed, shown_threads};
#[cfg(test)]
pub(crate) use kind::cut;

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
// A block can hold a heredoc, so its lines get more room than a row's two blocks need.
const PARTS: u32 = 1 << 20;

pub(super) fn order(row: u64, place: u32, part: u32) -> u64 {
    (row.saturating_mul(2).saturating_add(u64::from(place)))
        .saturating_mul(u64::from(PARTS))
        .saturating_add(u64::from(part.min(PARTS - 1)))
}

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
    task: Option<gpui::Task<()>>,
}

pub(crate) struct ChatView {
    thread: ThreadId,
    kagan: gpui::WeakEntity<Kagan>,
    place: embed::Place,
    transcript: part::Transcript,
    pages: Pages,
    pending: Vec<Event>,
    // The log this transcript holds, ascending, so the page above refolds into it.
    events: Vec<Event>,
    older_task: Option<gpui::Task<()>>,
    prompt: gpui::Entity<TextareaState>,
    // The files the next send carries, in the order the box draws them.
    attachments: Vec<attach::Staged>,
    pub(super) thread_refs: Vec<ThreadId>,
    pub(super) handoff: Option<Handoff>,
    pub(super) acp_catalog: Option<Vec<ProviderCatalog>>,
    catalog_task: Option<gpui::Task<()>>,
    scroller: gpui::Entity<MessageScrollerState>,
    more: BTreeSet<u64>,
    // The one open popover over the composer, and the scroll the mode card keeps so a long list
    // opens on the value in force and follows the keyboard.
    popover: Option<ActivePopover>,
    composer_scroll: ScrollHandle,
    // The token a list was closed with, until the person types something else.
    dismissed: Option<String>,
    // The folder's files, read once per chat.
    files: picker::Files,
    folder_key: Option<crate::kagan::ThreadKey>,
    // The command a picked draft leads with, and the hint it asked for.
    command_hint: Option<(String, String)>,
    editing: Option<Editing>,
    message_focus: BTreeMap<u64, FocusHandle>,
    working: bool,
    visible: bool,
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
    sending: Option<gpui::Task<()>>,
    // The focus path of the composer's controls row, so the row's reveal covers every Tab stop in
    // it, including a plugin's prompt buttons, without naming each handle.
    controls_focus: FocusHandle,
    project_focus: Option<FocusHandle>,
    cards: gpui::Entity<above::Cards>,
    asking: bool,
    load_task: Option<gpui::Task<()>>,
    _events: Subscription,
    _prompt: Subscription,
    _scroller: Subscription,
    _questions: Subscription,
    _keys: Subscription,
}
