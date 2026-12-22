use gpui::actions;
use gpui::{ScrollHandle, Task};
use kg_domain::UsageView;

// The card's own state: closed, just opened (so the next frame hands the keyboard over), or open.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Card {
    #[default]
    Closed,
    Opening,
    Open,
}

#[derive(Default)]
pub(crate) struct Usage {
    pub(super) enabled: bool,
    pub(super) card: Card,
    pub(super) view: Option<UsageView>,
    pub(super) failure: Option<String>,
    pub(super) loading: bool,
    // The reading in flight, and the sign-in a door started. They are separate slots so one
    // cannot drop the other's task and cancel it.
    pub(super) reading: Option<Task<()>>,
    pub(super) door: Option<Task<()>>,
    pub(super) timer: Option<Task<()>>,
    // The list's own scroll port, so its rows end before the same gutter as the thread list.
    pub(super) scroll: ScrollHandle,
}

pub(crate) const CONTEXT: &str = "UsageCard";

// Tab and Shift-Tab walk the popover's own controls and stop there, so the window behind the card
// is never reached. The bindings live with the app's keys, as the command list's do.
actions!(usage, [Next, Previous]);
