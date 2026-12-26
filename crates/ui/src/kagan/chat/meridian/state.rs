use gpui::{Entity, FocusHandle, Subscription, Task, UniformListScrollHandle};
use kg_kit::component::input::InputState;

use crate::kagan::chat::part::Transcript;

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
    pub(super) scroll: UniformListScrollHandle,
    pub(super) filtered: Vec<usize>,
    pub(super) filter_query: String,
    pub(super) filter_marks: u64,
    pub(super) filter_valid: bool,
    pub(super) focus_watch: Option<Subscription>,
    pub(super) keys_watch: Option<Subscription>,
    pub(super) search_watch: Option<Subscription>,
}

impl Meridian {
    pub(super) fn refilter(&mut self, transcript: &Transcript, query: &str) {
        if self.filter_valid && self.filter_query == query && self.filter_marks == transcript.marks
        {
            return;
        }
        self.filter_query.clear();
        self.filter_query.push_str(query);
        self.filter_marks = transcript.marks;
        self.filtered = transcript
            .messages
            .iter()
            .enumerate()
            .filter(|(_, mark)| query.is_empty() || mark.line.to_lowercase().contains(query))
            .map(|(index, _)| index)
            .collect();
        self.filter_valid = true;
    }
}
