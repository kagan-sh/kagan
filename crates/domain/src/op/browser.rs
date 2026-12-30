use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ThreadId;

/// One fixed DOM action on a page, as the Browser tab and a web panel both run it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PageAction<'a> {
    Click { ref_id: u32 },
    Hover { ref_id: u32 },
    Fill { ref_id: u32, text: &'a str },
    Type { text: &'a str },
    Press { key: &'a str },
    Select { ref_id: u32, option: &'a str },
    Scroll { dy: f32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum BrowserOp {
    Open {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Status {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Snapshot {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        diff: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Goto {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Back {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Forward {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Reload {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Click {
        #[serde(rename = "ref")]
        ref_id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Hover {
        #[serde(rename = "ref")]
        ref_id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Fill {
        #[serde(rename = "ref")]
        ref_id: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Type {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Press {
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Select {
        #[serde(rename = "ref")]
        ref_id: u32,
        option: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Scroll {
        dy: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Wait {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selector: Option<String>,
        #[serde(default = "wait_timeout_default")]
        timeout_ms: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Console {
        #[serde(default)]
        clear: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Eval {
        js: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Screenshot {
        path: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        thread_id: ThreadId,
    },
    Close {
        thread_id: ThreadId,
    },
    Tabs {
        thread_id: ThreadId,
    },
    TabNew {
        url: Option<String>,
        thread_id: ThreadId,
    },
    TabSelect {
        tab: u32,
        thread_id: ThreadId,
    },
    TabClose {
        tab: Option<u32>,
        thread_id: ThreadId,
    },
}

impl BrowserOp {
    /// The thread that must own the page this verb reaches.
    #[must_use]
    pub fn thread(&self) -> &ThreadId {
        match self {
            Self::Open { thread_id, .. }
            | Self::Status { thread_id, .. }
            | Self::Snapshot { thread_id, .. }
            | Self::Goto { thread_id, .. }
            | Self::Back { thread_id, .. }
            | Self::Forward { thread_id, .. }
            | Self::Reload { thread_id, .. }
            | Self::Click { thread_id, .. }
            | Self::Hover { thread_id, .. }
            | Self::Fill { thread_id, .. }
            | Self::Type { thread_id, .. }
            | Self::Press { thread_id, .. }
            | Self::Select { thread_id, .. }
            | Self::Scroll { thread_id, .. }
            | Self::Wait { thread_id, .. }
            | Self::Console { thread_id, .. }
            | Self::Eval { thread_id, .. }
            | Self::Screenshot { thread_id, .. }
            | Self::Close { thread_id }
            | Self::Tabs { thread_id }
            | Self::TabNew { thread_id, .. }
            | Self::TabSelect { thread_id, .. }
            | Self::TabClose { thread_id, .. } => thread_id,
        }
    }

    /// The tab this verb names with `--tab`, or `None` for the active tab or a tab verb.
    #[must_use]
    pub fn tab(&self) -> Option<u32> {
        match self {
            Self::Open { tab, .. }
            | Self::Status { tab, .. }
            | Self::Snapshot { tab, .. }
            | Self::Goto { tab, .. }
            | Self::Back { tab, .. }
            | Self::Forward { tab, .. }
            | Self::Reload { tab, .. }
            | Self::Click { tab, .. }
            | Self::Hover { tab, .. }
            | Self::Fill { tab, .. }
            | Self::Type { tab, .. }
            | Self::Press { tab, .. }
            | Self::Select { tab, .. }
            | Self::Scroll { tab, .. }
            | Self::Wait { tab, .. }
            | Self::Console { tab, .. }
            | Self::Eval { tab, .. }
            | Self::Screenshot { tab, .. } => *tab,
            Self::Close { .. }
            | Self::Tabs { .. }
            | Self::TabNew { .. }
            | Self::TabSelect { .. }
            | Self::TabClose { .. } => None,
        }
    }

    /// The page action this verb runs, or `None` for a verb that loads, reads or ends the page.
    #[must_use]
    pub fn action(&self) -> Option<PageAction<'_>> {
        Some(match self {
            Self::Click { ref_id, .. } => PageAction::Click { ref_id: *ref_id },
            Self::Hover { ref_id, .. } => PageAction::Hover { ref_id: *ref_id },
            Self::Fill { ref_id, text, .. } => PageAction::Fill {
                ref_id: *ref_id,
                text: text.as_deref().unwrap_or_default(),
            },
            Self::Type { text, .. } => PageAction::Type { text },
            Self::Press { key, .. } => PageAction::Press { key },
            Self::Select { ref_id, option, .. } => PageAction::Select {
                ref_id: *ref_id,
                option,
            },
            Self::Scroll { dy, .. } => PageAction::Scroll { dy: *dy },
            Self::Open { .. }
            | Self::Status { .. }
            | Self::Snapshot { .. }
            | Self::Goto { .. }
            | Self::Back { .. }
            | Self::Forward { .. }
            | Self::Reload { .. }
            | Self::Wait { .. }
            | Self::Console { .. }
            | Self::Eval { .. }
            | Self::Screenshot { .. }
            | Self::Close { .. }
            | Self::Tabs { .. }
            | Self::TabNew { .. }
            | Self::TabSelect { .. }
            | Self::TabClose { .. } => return None,
        })
    }
}

/// The page a thread drives, as `open` and `status` report it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserView {
    pub thread_id: ThreadId,
    pub thread: String,
    pub url: String,
    pub title: String,
    /// Whether the driven page is the tab on screen.
    pub shown: bool,
}

/// One Browser tab as `tabs` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserTabView {
    pub id: u32,
    pub active: bool,
    pub url: String,
    pub title: String,
}

/// Controls and text read from the page. Text is what a person can read on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserSnapshot {
    pub url: String,
    pub title: String,
    pub controls: Vec<BrowserControl>,
    pub text: String,
    pub truncated: bool,
}

fn wait_timeout_default() -> u64 {
    10_000
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserConsoleEntry {
    pub level: String,
    pub message: String,
}

/// One control the snapshot found, with the ref the next command names it by.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserControl {
    #[serde(rename = "ref")]
    pub ref_id: u32,
    pub role: String,
    pub name: String,
    /// Landmark or heading context when the name repeats on the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// Never a password's value.
    pub value: Option<String>,
    pub focused: bool,
    pub disabled: bool,
    pub checked: Option<bool>,
}
