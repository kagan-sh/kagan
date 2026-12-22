use gpui::{Entity, FocusHandle, ScrollHandle, Subscription, Task};
use kg_kit::component::input::InputState;

// How the ledger was opened: a hover closes with the pointer after a moment, a press or the
// keyboard stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Opened {
    Hover,
    Pinned,
}

pub(in crate::kagan::chat) struct Meridian {
    pub(super) focus: FocusHandle,
    pub(super) search: Entity<InputState>,
    pub(super) open: Option<Opened>,
    // The message the keyboard stands on, by its row's event seq.
    pub(super) selected: Option<u64>,
    // Escape closed the ledger and put the keyboard back here: the focus event that follows must
    // not open it again.
    pub(super) dismissed: bool,
    // The point on the rail the card stands beside, from the transcript's top edge, in points.
    pub(super) anchor: f32,
    // The list's room when the ledger opened, kept while it is open so a query that narrows the
    // list never moves the field above it.
    pub(super) list: f32,
    // The pointer is on the margin, and the timer that opens the ledger after `HOVER`.
    pub(super) hot: bool,
    pub(super) timer: Option<Task<()>>,
    // The wait after the pointer leaves before a hover-opened ledger closes.
    pub(super) linger: Option<Task<()>>,
    pub(super) scroll: ScrollHandle,
    pub(super) focus_watch: Option<Subscription>,
    pub(super) keys_watch: Option<Subscription>,
    pub(super) search_watch: Option<Subscription>,
}
