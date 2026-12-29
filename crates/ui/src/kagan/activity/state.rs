use gpui::{FocusHandle, ScrollHandle, SharedString};
#[cfg(feature = "desktop")]
use kg_domain::PluginId;
use kg_domain::{ThreadId, Timestamp};
#[cfg(feature = "desktop")]
use std::collections::BTreeMap;
use std::collections::VecDeque;

pub(in crate::kagan) const CONTEXT: &str = "ActivityStrip";
pub(in crate::kagan::activity) const VISIBLE: usize = 8;

#[derive(Clone, Copy)]
pub(crate) enum Part {
    Update,
    Install,
    Log,
}

pub(in crate::kagan) fn now() -> Timestamp {
    Timestamp(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
            }),
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan) enum What {
    Finished,
    Stopped,
    NeedsYou,
    Failed(String),
    #[cfg(feature = "desktop")]
    Installed,
    #[cfg(feature = "desktop")]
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
    #[cfg(feature = "desktop")]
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
