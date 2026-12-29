use crate::kagan::search::Search;
use gpui::UniformListScrollHandle;

pub(in crate::kagan::chat) enum Files {
    Idle,
    Loading { _task: gpui::Task<()> },
    Loaded(Vec<String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::kagan::chat) enum Trigger {
    Command,
    File,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::kagan::chat) enum Kind {
    Command,
    Thread,
    Project,
    Folder,
    File,
}

#[derive(Clone)]
pub(in crate::kagan::chat) struct Choice {
    pub(super) kind: Kind,
    pub(super) key: String,
    pub(super) label: String,
    pub(super) detail: Option<String>,
    pub(super) badge: Option<&'static str>,
    pub(super) insert: String,
    pub(super) hint: Option<String>,
}

#[derive(Clone, Copy)]
pub(in crate::kagan::chat) enum Line {
    Header(&'static str),
    Row(usize),
    Note(&'static str),
}

pub(in crate::kagan::chat) struct Picker {
    pub(in crate::kagan::chat) trigger: Trigger,
    pub(in crate::kagan::chat) search: Search<Choice>,
    pub(in crate::kagan::chat) lines: Vec<Line>,
    pub(in crate::kagan::chat) scroll: UniformListScrollHandle,
    pub(in crate::kagan::chat) note: Option<&'static str>,
}
