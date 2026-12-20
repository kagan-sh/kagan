#![expect(
    clippy::missing_errors_doc,
    reason = "encode_line and decode_line report errors through ProtocolError"
)]

use std::collections::BTreeMap;

use kg_domain::{
    Environment, Event, Op, OpError, OpResult, PendingInteraction, PendingInteractionId, Project,
    Thread, ThreadId,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

mod snapshot;
#[cfg(test)]
mod tests;

pub use snapshot::{
    GridAnsi, GridCell, GridColor, GridCursor, GridHyperlink, GridMotion, GridMouse, GridSelection,
    GridSnapshot, GridWeight,
};

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME_BYTES: usize = 16 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientRole {
    Ui,
    Cli,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientHello {
    pub protocol: u32,
    pub role: ClientRole,
    pub token: Option<String>,
    pub client: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerHello {
    pub protocol: u32,
    pub host_id: String,
    pub version: String,
    pub capabilities: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Topic {
    Workspace,
    ThreadEvents { thread_id: ThreadId },
    TerminalScreen { thread_id: ThreadId },
    Interactions,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AnswerTarget {
    Thread {
        thread_id: ThreadId,
        interaction_id: PendingInteractionId,
    },
    Standalone {
        interaction_id: PendingInteractionId,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum ClientFrame {
    Dispatch {
        id: u64,
        op: Box<Op>,
    },
    Subscribe {
        topics: Vec<Topic>,
        since_seq: Option<u64>,
    },
    Unsubscribe {
        topics: Vec<Topic>,
    },
    Grid {
        id: u64,
        thread_id: ThreadId,
    },
    PersonAnswer {
        id: u64,
        target: AnswerTarget,
        option_id: String,
        fields: BTreeMap<String, Value>,
    },
    UiDriverReply {
        job_id: u64,
        result: Result<Value, OpError>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum HostFrame {
    Reply {
        id: u64,
        result: Result<Box<OpResult>, OpError>,
    },
    Waiting {
        id: u64,
        question: String,
    },
    Grid {
        id: u64,
        grid: Option<GridSnapshot>,
    },
    Snapshot {
        generation: u64,
        projects: Vec<Project>,
        threads: Vec<Thread>,
        environments: Vec<Environment>,
        pending: Vec<PendingInteraction>,
    },
    Event(HostEvent),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostEvent {
    WorkspaceChanged {
        generation: u64,
        projects: Vec<Project>,
        threads: Vec<Thread>,
        environments: Vec<Environment>,
    },
    ThreadEvent {
        thread_id: ThreadId,
        event: Box<Event>,
    },
    ScreenDirty {
        thread_id: ThreadId,
    },
    PendingChanged {
        pending: Vec<PendingInteraction>,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("frame is {size} bytes, over the {MAX_FRAME_BYTES} byte limit")]
    FrameTooLarge { size: usize },
    #[error("could not encode frame: {0}")]
    Encode(serde_json::Error),
    #[error("could not decode frame: {0}")]
    Decode(serde_json::Error),
}

pub fn encode_line(frame: &impl Serialize) -> Result<String, ProtocolError> {
    let line = serde_json::to_string(frame).map_err(ProtocolError::Encode)?;
    if line.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge { size: line.len() });
    }
    Ok(line)
}

pub fn decode_line<T: DeserializeOwned>(line: &str) -> Result<T, ProtocolError> {
    if line.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge { size: line.len() });
    }
    serde_json::from_str(line).map_err(ProtocolError::Decode)
}
