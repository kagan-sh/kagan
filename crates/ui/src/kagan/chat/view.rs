use crate::design::note::ComposerNote;
use crate::kagan::chat::meridian::state::Meridian;
use crate::kagan::chat::option_menu::state::Menu;
use crate::kagan::chat::part;
use crate::kagan::chat::part::Transcript;
use crate::kagan::chat::part::model::Staged;
use crate::kagan::chat::picker::state::Files;
use crate::kagan::project_picker::ProjectPicker;
use gpui::actions;
use gpui::{ClickEvent, Entity, EventEmitter};
use gpui::{FocusHandle, ScrollHandle, Subscription};
use gpui::{SharedString, WeakEntity};
use kg_domain::PlanEntry;
use kg_domain::ThreadOptionValue;
use kg_domain::{Event, ProjectId, ProviderCatalog, ThreadId};
use kg_kit::component::{input::TextareaState, message_scroller::MessageScrollerState};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

// The one small card open under a composer control: the mode's values or the + menu.
#[derive(Clone, PartialEq, Eq)]
pub(in crate::kagan) enum ComposerMenu {
    Attach,
    Mode(String),
}

// Only one popover may be open over the composer at once: the model/options card, a small
// composer menu (`+` or mode), the `/` / `@` picker, or the project picker.
pub(super) enum ActivePopover {
    Option(Menu),
    Composer(ComposerMenu),
    Picker(crate::kagan::chat::picker::state::Picker),
    Project(ProjectPicker),
}

// The one clock a transcript's live times tick on: while a row counts, the task brings a frame a
// second; when the last one ends it stops, so an idle chat wakes for nothing.
#[derive(Default)]
pub(super) struct Ticker {
    // Whether a row still counts: read by the task each second, and set by every sync.
    pub(super) live: bool,
    // Whether the task is still looping, so a start after a stop makes a new one.
    pub(super) running: bool,
    pub(super) task: Option<gpui::Task<()>>,
}

#[derive(Default)]
pub(super) struct FrameState {
    pub(super) scroller_quiet: bool,
    pub(super) focus_prompt: bool,
}

pub(crate) struct ChatView {
    pub(super) thread: ThreadId,
    pub(super) place: Place,
    pub(super) transcript: Transcript,
    pub(super) pages: Pages,
    pub(super) pending: Vec<Event>,
    pub(super) oldest_seq: Option<u64>,
    pub(super) oldest_boundary: Option<part::Boundary>,
    pub(super) turn_starts: Vec<u64>,
    // The oldest page's events before its first turn start, kept only until an older page
    // brings that turn's beginning.
    pub(super) boundary_events: Vec<Event>,
    pub(super) boundary_rows: usize,
    pub(super) boundary_after: Option<part::Boundary>,
    pub(super) stream: Vec<Event>,
    pub(super) stream_task: Option<gpui::Task<()>>,
    pub(super) frame: FrameState,
    pub(super) older_task: Option<gpui::Task<()>>,
    pub(super) prompt: gpui::Entity<TextareaState>,
    // The files the next send carries, in the order the box draws them.
    pub(super) attachments: Vec<Staged>,
    pub(in crate::kagan) thread_refs: Vec<ThreadId>,
    pub(in crate::kagan) handoff: Option<Handoff>,
    pub(in crate::kagan) acp_catalog: Option<Vec<ProviderCatalog>>,
    pub(super) catalog_task: Option<gpui::Task<()>>,
    pub(super) scroller: gpui::Entity<MessageScrollerState>,
    pub(super) more: BTreeSet<u64>,
    // The one open popover over the composer, and the scroll the mode card keeps so a long list
    // opens on the value in force and follows the keyboard.
    pub(super) popover: Option<ActivePopover>,
    pub(super) composer_scroll: ScrollHandle,
    // The token a list was closed with, until the person types something else.
    pub(super) dismissed: Option<String>,
    pub(super) files: Files,
    pub(super) file_folders: Vec<String>,
    pub(super) folder_key: Option<crate::kagan::ThreadKey>,
    // The command a picked draft leads with, and the hint it asked for.
    pub(super) command_hint: Option<(String, String)>,
    pub(super) editing: Option<Editing>,
    pub(super) message_focus: BTreeMap<u64, gpui::FocusHandle>,
    pub(super) working: bool,
    pub(super) visible: bool,
    // The width the transcript's rows had at the last paint, which a row cuts its title to, and
    // the height of the scroll track, which a tick's place in the transcript is mapped onto.
    pub(super) row_width: Option<f32>,
    pub(super) track_height: Option<f32>,
    pub(super) meridian: Meridian,
    pub(super) ticker: Ticker,
    // The composer's column width at the last paint, so a card open over a column that moved asks
    // for the frame that redraws it at the new width.
    pub(super) column: Option<f32>,
    pub(super) notice: Option<ComposerNote>,
    pub(super) sending: Option<gpui::Task<()>>,
    pub(super) pending_mode_switch: Option<super::mode_switch::PendingModeSwitch>,
    pub(super) queued_mode_switch: Option<super::mode_switch::PendingModeSwitch>,
    // The focus path of the composer's controls row, so the row's reveal covers every Tab stop in
    // it, including a plugin's prompt buttons, without naming each handle.
    pub(super) controls_focus: FocusHandle,
    pub(super) project_focus: Option<FocusHandle>,
    pub(super) cards: gpui::Entity<Cards>,
    pub(super) asking: bool,
    pub(super) load_task: Option<gpui::Task<()>>,
    pub(super) _events: Subscription,
    pub(super) _prompt: Subscription,
    pub(super) _scroller: Subscription,
    pub(super) _questions: Subscription,
    pub(super) _keys: Subscription,
}

pub(crate) enum ChatRequest {
    Select(ThreadId),
    Review(String),
    Link {
        url: SharedString,
        event: ClickEvent,
    },
    NewThreadHere,
    MoveTo(ProjectId),
    FocusWork,
    Copied(String),
    Note(String),
}

impl EventEmitter<ChatRequest> for ChatView {}

pub(super) struct Cards {
    pub(super) open: BTreeSet<&'static str>,
    pub(super) children: Vec<(ThreadId, SharedString)>,
    pub(super) plan: Option<(u64, Vec<PlanEntry>)>,
    pub(super) chat: WeakEntity<ChatView>,
}

pub(super) enum EditTarget {
    Queued(u64),
    Sent { seq: u64, staged: Vec<Staged> },
}

pub(super) struct Editing {
    pub(super) target: EditTarget,
    pub(super) text: Entity<TextareaState>,
    pub(super) _watch: Subscription,
}

// Where a chat is drawn. The center's chat owns the window's keyboard; an embed never takes it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Center,
    Embedded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Handoff {
    pub(super) provider: String,
    pub(super) provider_label: String,
    pub(super) model: Option<ThreadOptionValue>,
    pub(super) source_thread: ThreadId,
    pub(super) auto_seeded_prefix: bool,
}

// How much of a chat's log it holds: nothing until its newest page arrives, and then what waits
// above the oldest event held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Pages {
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
pub(super) enum Above {
    // A page waits above the oldest event held.
    More,
    // The log starts at the oldest event held, or a page above came back empty.
    End,
    // The page above did not come: the next reach of the top asks for it again.
    Failed,
}

// Enter in a composer card takes the row the keyboard stands on; the popover's own Enter would
// close the card instead.
actions!(chat, [PickComposerRow]);

// The prompt box draws one line and grows to this many before it scrolls on its own.
pub(super) const BOX_ROWS: usize = 6;

// The interval a running step's time counts in, so it never needs an event to move.
pub(super) const TICK: Duration = Duration::from_secs(1);
