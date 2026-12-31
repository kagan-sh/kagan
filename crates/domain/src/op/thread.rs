use super::TurnOp;
use super::terminal::{SelectMode, TerminalOp};
use crate::{
    AskField, Attachment, InteractionOption, PluginId, ProjectId, ThreadId, ThreadNotify, Timestamp,
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

mod args;

pub use args::{
    EVENTS_PAGE, EVENTS_PAGE_MAX, MAX_THREAD_HIERARCHY_DEPTH, Metadata, OptionChoice, Order, Run,
    SEARCH_DEFAULT, SEARCH_LIMIT, SEARCH_TEXT_MAX, WaitOutcome, branch_slug, valid_branch,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum ThreadOp {
    Get {
        id: ThreadId,
    },
    List {
        project_id: Option<ProjectId>,
        archived: Option<bool>,
        limit: Option<u32>,
        before: Option<Timestamp>,
    },
    Run(Box<Run>),
    Stop {
        id: ThreadId,
    },
    Cancel {
        id: ThreadId,
    },
    Input {
        id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    Resize {
        id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        cols: u16,
        rows: u16,
    },
    Screen {
        id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        #[serde(default)]
        scrollback: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lines: Option<u32>,
    },
    Scroll {
        id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        lines: i32,
    },
    Select {
        id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        mode: SelectMode,
        column: u16,
        row: u16,
        right: bool,
    },
    Copy {
        id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
    },
    Report {
        id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        bytes: Vec<u8>,
    },
    Paste {
        id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
    },
    Send {
        id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<PathBuf>,
    },
    SendIfIdle {
        id: ThreadId,
        text: String,
        #[serde(default)]
        queue_if_busy: bool,
    },
    Queue {
        id: ThreadId,
    },
    Unqueue {
        id: ThreadId,
        message: u64,
    },
    EditQueued {
        id: ThreadId,
        message: u64,
        text: String,
    },
    Steer {
        id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<u64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    EditSent {
        id: ThreadId,
        seq: u64,
        text: String,
    },
    Continue {
        id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    Terminal(TerminalOp),
    Turn(TurnOp),
    Details {
        id: ThreadId,
    },
    Links {
        id: ThreadId,
    },
    Option {
        id: ThreadId,
        option: String,
        value: String,
    },
    Archive {
        id: ThreadId,
    },
    Unarchive {
        id: ThreadId,
    },
    Delete {
        id: ThreadId,
        #[serde(default)]
        approval_thread_id: Option<ThreadId>,
    },
    DeleteArchived,
    DeleteArchivedMany {
        ids: Vec<ThreadId>,
    },
    SetPinned {
        id: ThreadId,
        pinned: bool,
    },
    Notify {
        id: ThreadId,
        level: ThreadNotify,
    },
    Rename {
        id: ThreadId,
        title: String,
    },
    Move {
        id: ThreadId,
        project_id: ProjectId,
    },
    SetParent {
        id: ThreadId,
        parent_thread_id: Option<ThreadId>,
    },
    MarkRead {
        id: ThreadId,
    },
    Metadata {
        id: ThreadId,
        plugin_id: PluginId,
    },
    SetMetadata {
        id: ThreadId,
        plugin_id: PluginId,
        value: Value,
    },
    Events {
        id: ThreadId,
        after_seq: Option<u64>,
        before_seq: Option<u64>,
        limit: Option<u32>,
        order: Option<Order>,
        kind: Option<String>,
        all: bool,
    },
    WaitEvent {
        id: ThreadId,
        kind: String,
        after_seq: Option<u64>,
        timeout_ms: u64,
    },
    Wait {
        id: ThreadId,
        timeout_ms: u64,
    },
    Ask {
        id: ThreadId,
        title: String,
        options: Vec<InteractionOption>,
        describe: Vec<(String, String)>,
        other: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fields: Option<Vec<AskField>>,
    },
    StartAgain {
        id: ThreadId,
    },
    Wake {
        thread_id: ThreadId,
    },
    Tools {
        id: ThreadId,
    },
    Files {
        id: ThreadId,
    },
    CallTool {
        id: ThreadId,
        name: String,
        input: Value,
    },
    Interactions {
        id: ThreadId,
    },
    Search {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        #[serde(default)]
        archived: bool,
    },
}
