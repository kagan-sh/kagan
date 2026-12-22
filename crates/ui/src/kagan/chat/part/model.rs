use crate::{design::prose, kagan::chat::part::diff::DiffBody};
use gpui::{ImageSource, SharedString};
use kg_domain::{Attachment, Role, Timestamp, ToolCall, TurnOutcome};
use std::rc::Rc;

// id is the seq of the first event the row came from, so it is stable across appends.
#[derive(Clone, Debug)]
pub(in crate::kagan::chat) struct Row {
    pub(in crate::kagan::chat) id: u64,
    pub(in crate::kagan) kind: RowKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::kagan::chat) enum RowKey {
    Row(u64),
    Bundle(u64),
    Turn(u64),
}

#[derive(Clone, Debug)]
pub(in crate::kagan::chat) enum RowKind {
    Message {
        role: Role,
        text: String,
        shared: SharedString,
        message_id: Option<String>,
        staged: Vec<Staged>,
        at: Timestamp,
        // What the text's last block is, taken when it arrives: reading it in a frame would parse
        // the whole message again on every frame.
        ending: prose::Ending,
    },
    Thought(Box<ThoughtRow>),
    Work(Box<ToolRow>),
    Bundle(Vec<Rc<Row>>),
    Notice(String),
    Turn(Box<TurnRow>),
}

#[derive(Clone, Debug)]
pub(in crate::kagan::chat) struct TurnRow {
    pub(in crate::kagan::chat) from: Timestamp,
    pub(in crate::kagan::chat) to: Timestamp,
    pub(in crate::kagan::chat) state: GroupState,
    pub(in crate::kagan::chat) members: Vec<Rc<Row>>,
}

// How a turn's group ended. Only the turn's last group can still be open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::kagan::chat) enum GroupState {
    // The turn is open: the group takes its work as it comes, and says `Working`.
    Open,
    // A message or a notice ended this run of work, and the turn goes on. Work after it opens a
    // group of its own, below the message, so the rows stay in time order.
    RunEnded,
    Ended(TurnOutcome),
}

#[derive(Clone, Debug)]
pub(in crate::kagan::chat) struct ThoughtRow {
    pub(in crate::kagan::chat) text: String,
    pub(in crate::kagan::chat) message_id: Option<String>,
    pub(in crate::kagan::chat) from: Timestamp,
    pub(in crate::kagan::chat) to: Timestamp,
}

#[derive(Clone, Debug)]
pub(in crate::kagan::chat) struct ToolRow {
    pub(in crate::kagan::chat) call: ToolCall,
    pub(in crate::kagan::chat) counts: (usize, usize),
    // The lines the call's output holds, taken when the output arrives: a read's row says them on
    // every frame, and counting them there would read the whole output on every frame.
    pub(in crate::kagan::chat) lines: Option<usize>,
    // The diff its body shows, taken when the diff arrives: diffing the file in a frame would read
    // it whole on every frame.
    pub(in crate::kagan::chat) diff_body: Option<DiffBody>,
    pub(in crate::kagan::chat) mcp_items: Option<usize>,
    pub(in crate::kagan::chat) from: Timestamp,
    pub(in crate::kagan::chat) to: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolStage {
    Waiting,
    Running,
    Settled,
}

#[derive(Clone)]
pub(in crate::kagan::chat) struct Staged {
    pub(in crate::kagan::chat) attachment: Attachment,
    pub(in crate::kagan::chat) image: Option<ImageSource>,
    pub(in crate::kagan::chat) size: u64,
}
