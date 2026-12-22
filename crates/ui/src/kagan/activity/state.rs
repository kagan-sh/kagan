use gpui::{FocusHandle, ScrollHandle, SharedString};
use kg_domain::{PluginId, ThreadId, Timestamp};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan) enum What {
    Finished,
    Stopped,
    NeedsYou,
    Failed(String),
    Installed,
    Command,
    Paused(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan) enum Subject {
    Thread { id: ThreadId, title: String },
    Named(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan) struct Entry {
    pub(in crate::kagan) seq: u64,
    pub(in crate::kagan) at: Timestamp,
    pub(in crate::kagan) subject: Subject,
    pub(in crate::kagan) what: What,
}

pub(in crate::kagan) struct Strip {
    pub(super) open: bool,
    pub(super) update_focus: FocusHandle,
    pub(super) install_focus: FocusHandle,
    pub(super) log_focus: FocusHandle,
    pub(super) plugins: BTreeMap<PluginId, FocusHandle>,
    pub(super) next: u64,
    pub(super) entries: VecDeque<Entry>,
    pub(super) update: Option<SharedString>,
    pub(super) install: Option<Install>,
    // Where the keyboard was when the log opened, so Escape puts it back.
    pub(super) back: Option<FocusHandle>,
    pub(super) scroll: ScrollHandle,
}

// The install line and the source it names move together: one value while an install runs.
#[derive(Clone)]
pub(super) struct Install {
    pub(super) line: SharedString,
    pub(super) source: SharedString,
}
