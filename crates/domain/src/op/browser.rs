use std::path::PathBuf;

use clap::Subcommand;
use serde::{Deserialize, Serialize};

use super::check::carried_text;
use super::{TEXT_MAX, ThreadId};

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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Subcommand)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum BrowserOp {
    /// Give this thread the Browser tab's page and load a URL
    Open {
        url: String,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// The page this thread drives: thread, url, title, and whether the tab is drawn
    Status {
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Controls and text on the page, each control with a ref for the next command
    Snapshot {
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Load another URL in the page
    Goto {
        url: String,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Go back in the page's history
    Back {
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Go forward in the page's history
    Forward {
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Load the page again
    Reload {
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Click the control with this ref
    Click {
        #[arg(value_name = "ref")]
        #[serde(rename = "ref")]
        ref_id: u32,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Hover the control with this ref")]
    Hover {
        #[arg(
            value_name = "ref",
            help = "The control's ref from the latest snapshot"
        )]
        #[serde(rename = "ref")]
        ref_id: u32,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Set a control's text, or read it from --file
    Fill {
        #[arg(value_name = "ref")]
        #[serde(rename = "ref")]
        ref_id: u32,
        /// The text. Omit it when `--file` is set
        #[arg(required_unless_present = "file", conflicts_with = "file")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// Read the text from this path, or `-` for stdin
        #[arg(long, value_name = "PATH")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<PathBuf>,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Insert text into the focused control
    Type {
        text: String,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Press enter, escape, tab, a letter, or an arrow
    Press {
        key: String,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Choose a <select> option by value or label
    Select {
        #[arg(value_name = "ref")]
        #[serde(rename = "ref")]
        ref_id: u32,
        option: String,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Scroll the page by dy pixels
    Scroll {
        #[arg(allow_hyphen_values = true)]
        dy: f32,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Wait for text, a selector, or the page to finish loading")]
    Wait {
        #[arg(
            long,
            value_name = "SUBSTR",
            help = "Wait until visible page text contains this"
        )]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[arg(
            long,
            value_name = "CSS",
            help = "Wait until this CSS selector matches an element"
        )]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selector: Option<String>,
        #[arg(
            long,
            value_name = "MS",
            default_value_t = 10_000,
            help = "How long to wait, in milliseconds (at most 30000)"
        )]
        #[serde(default = "wait_timeout_default")]
        timeout_ms: u64,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Read captured console entries, clearing them with --clear")]
    Console {
        #[arg(long)]
        #[serde(default)]
        clear: bool,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Evaluate a JavaScript expression in the page and return its JSON result")]
    Eval {
        js: String,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Capture only the Browser tab's page to a PNG")]
    Screenshot {
        #[arg(long, help = "File to write. Omit to write under the data directory")]
        path: Option<PathBuf>,
        #[arg(long, value_name = "ID")]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    /// Stop driving; the page stays as the person's
    Close {
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "List the Browser's tabs")]
    Tabs {
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Open a new Browser tab, optionally at a URL")]
    TabNew {
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Select the Browser tab with this id")]
    TabSelect {
        #[arg(value_name = "id")]
        tab: u32,
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Close a Browser tab; the active tab when id is omitted")]
    TabClose {
        #[arg(long, value_name = "ID")]
        tab: Option<u32>,
        #[arg(env = "KG_THREAD_ID")]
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
    /// Never a password's value.
    pub value: Option<String>,
    pub focused: bool,
    pub disabled: bool,
    pub checked: Option<bool>,
}

pub(super) fn check_page_action(action: &PageAction<'_>) -> Result<(), String> {
    match action {
        PageAction::Fill { text, .. } | PageAction::Type { text } if text.len() > TEXT_MAX => {
            Err(format!("text is over {} MiB", TEXT_MAX >> 20))
        }
        PageAction::Type { text: "" } => Err("text must not be empty".into()),
        PageAction::Press { key } if key.trim().is_empty() => Err("key must not be empty".into()),
        PageAction::Scroll { dy } if !dy.is_finite() => Err("scroll must be a number".into()),
        _ => Ok(()),
    }
}

pub(super) fn browser_check(op: &BrowserOp) -> Result<(), String> {
    match op {
        BrowserOp::Open { url, .. }
        | BrowserOp::Goto { url, .. }
        | BrowserOp::TabNew { url: Some(url), .. }
            if url.trim().is_empty() =>
        {
            Err("type a web address, such as example.com".into())
        }
        BrowserOp::Fill { text, file, .. } => carried_text(text.as_ref(), file.as_ref()),
        BrowserOp::Eval { js, .. } if js.len() > TEXT_MAX => {
            Err(format!("text is over {} MiB", TEXT_MAX >> 20))
        }
        _ => op.action().as_ref().map_or(Ok(()), check_page_action),
    }
}
