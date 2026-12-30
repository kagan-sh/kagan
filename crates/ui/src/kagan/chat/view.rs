use crate::design::note::ComposerNote;
use crate::kagan::chat::option_menu::state::Menu;
use crate::kagan::chat::picker::state::Files;
use crate::kagan::project_picker::ProjectPicker;
#[cfg(feature = "desktop")]
use gpui::ClickEvent;
use gpui::actions;
use gpui::{Entity, EventEmitter};
use gpui::{FocusHandle, ScrollHandle, Subscription};
use gpui::{SharedString, WeakEntity};
use kg_domain::PlanEntry;
use kg_domain::ThreadOptionValue;
use kg_domain::{Event, ProjectId, ProviderCatalog, ThreadId};
use kg_kit::component::{input::TextareaState, message_scroller::MessageScrollerState};
use kg_ui_shared::chat::part;
use kg_ui_shared::chat::part::Transcript;
use kg_ui_shared::chat::part::model::Staged;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
#[derive(Clone, PartialEq, Eq)]
pub(in crate::kagan) enum ComposerMenu {
    Attach,
    Mode(String),
}
pub(super) enum ActivePopover {
    Option(Menu),
    Composer(ComposerMenu),
    Picker(crate::kagan::chat::picker::state::Picker),
    Project(ProjectPicker),
}
#[derive(Default)]
pub(super) struct Ticker {
    pub(super) live: bool,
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
    pub(super) boundary_events: Vec<Event>,
    pub(super) boundary_rows: usize,
    pub(super) boundary_after: Option<part::Boundary>,
    pub(super) stream: Vec<Event>,
    pub(super) stream_task: Option<gpui::Task<()>>,
    pub(super) frame: FrameState,
    pub(super) frame_bounds: crate::ui_observe::FrameBounds,
    pub(super) older_task: Option<gpui::Task<()>>,
    pub(super) prompt: gpui::Entity<TextareaState>,
    pub(super) history: crate::kagan::chat::composer::history::PromptHistory,
    pub(super) attachments: Vec<Staged>,
    pub(in crate::kagan) thread_refs: Vec<ThreadId>,
    pub(in crate::kagan) handoff: Option<Handoff>,
    pub(in crate::kagan) acp_catalog: Option<Vec<ProviderCatalog>>,
    pub(super) catalog_task: Option<gpui::Task<()>>,
    pub(super) scroller: gpui::Entity<MessageScrollerState>,
    pub(super) more: BTreeSet<u64>,
    pub(super) popover: Option<ActivePopover>,
    pub(super) composer_scroll: ScrollHandle,
    pub(super) dismissed: Option<String>,
    pub(super) files: Files,
    pub(super) file_folders: Vec<String>,
    pub(super) folder_key: Option<crate::kagan::ThreadKey>,
    pub(super) command_hint: Option<(String, String)>,
    pub(super) editing: Option<Editing>,
    pub(super) message_focus: BTreeMap<u64, gpui::FocusHandle>,
    pub(super) working: bool,
    pub(super) visible: bool,
    pub(super) row_width: Option<f32>,
    pub(super) track_height: Option<f32>,
    pub(super) ticker: Ticker,
    pub(super) column: Option<f32>,
    pub(super) notice: Option<ComposerNote>,
    pub(super) sending: Option<gpui::Task<()>>,
    pub(super) pending_mode_switch: Option<super::mode_switch::PendingModeSwitch>,
    pub(super) queued_mode_switch: Option<super::mode_switch::QueuedModeSwitch>,
    pub(super) controls_focus: FocusHandle,
    pub(super) project_focus: Option<FocusHandle>,
    pub(super) cards: gpui::Entity<Cards>,
    pub(super) asking: bool,
    pub(super) search: Option<super::search::ChatSearch>,
    pub(super) load_task: Option<gpui::Task<()>>,
    pub(super) _events: Subscription,
    pub(super) _prompt: Subscription,
    pub(super) _scroller: Subscription,
    pub(super) _questions: Subscription,
    pub(super) _keys: Subscription,
    pub(super) _release: Subscription,
}
pub(crate) enum ChatRequest {
    Select(ThreadId),
    Review(String),
    #[cfg(feature = "desktop")]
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Pages {
    #[default]
    Waiting,
    Unread,
    Held {
        above: Above,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Above {
    More,
    End,
    Failed,
}
actions!(chat, [PickComposerRow]);
pub(super) const BOX_ROWS: usize = 6;
pub(super) const TICK: Duration = Duration::from_secs(1);
