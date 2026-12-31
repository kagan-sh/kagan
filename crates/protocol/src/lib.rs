//! Version 1 wire contract between a kagan host and its clients: single JSON
//! lines bounded by [`MAX_FRAME_BYTES`].
#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};

use kg_domain::{
    Environment, Event, Op, OpError, OpResult, PendingInteraction, PendingInteractionId, Project,
    ProjectId, QueuedMessage, SavedProgram, Section, Thread, ThreadId, ThreadRuntime,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

mod compact;
mod crypto;
mod digest;
mod framing;
mod noise;
mod snapshot;
#[cfg(test)]
mod tests;
mod v2;

pub use compact::{CompactGrid, CompactRow, GridMeta, GridRowDiff, GridUpdate, StyledSpan};
pub use crypto::{
    CryptoError, DeviceId, DeviceScope, Domain, HostId, PairingUri, SigningKeypair,
    VerifyingPubkey, redeem_payload,
};
pub use digest::{
    ApprovalDigests, ApprovalReceipt, approval_digests, detail_digest, fields_digest, prompt_digest,
};
pub use framing::FrameReader;
#[cfg(feature = "tokio")]
pub use noise::{
    NoiseAsyncReader, NoiseAsyncWriter, accept_noise_async, connect_ik_async, read_handshake_frame,
    write_handshake_frame,
};
pub use noise::{NoiseHandshake, NoiseReader, NoiseSession, NoiseStream, NoiseWriter};
pub use snapshot::{
    GridAnsi, GridCell, GridColor, GridCursor, GridHyperlink, GridMotion, GridMouse, GridSelection,
    GridSnapshot, GridWeight,
};
pub use v2::{Capabilities, NotificationEvent, PreferenceDelta, WorkspaceDelta, WorkspaceState};

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME_BYTES: usize = 16 << 20;
pub const MAX_PREAUTH_FRAME_BYTES: usize = 4096;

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
    #[serde(default)]
    pub capabilities: Capabilities,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerHello {
    pub protocol: u32,
    pub host_id: String,
    pub version: String,
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<DeviceScope>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Topic {
    Workspace,
    ThreadEvents { thread_id: ThreadId },
    TerminalScreen { thread_id: ThreadId },
    Interactions,
    Notifications,
    Preferences,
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameResult<T> {
    Ok(T),
    Err(OpError),
}

impl<T> From<Result<T, OpError>> for FrameResult<T> {
    fn from(result: Result<T, OpError>) -> Self {
        match result {
            Ok(value) => Self::Ok(value),
            Err(error) => Self::Err(error),
        }
    }
}

impl<T> From<FrameResult<T>> for Result<T, OpError> {
    fn from(result: FrameResult<T>) -> Self {
        match result {
            FrameResult::Ok(value) => Ok(value),
            FrameResult::Err(error) => Err(error),
        }
    }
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
    },
    PersonAnswer {
        id: u64,
        target: AnswerTarget,
        option_id: String,
        fields: BTreeMap<String, Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        receipt: Option<ApprovalReceipt>,
    },
    CancelQuestion {
        id: u64,
        thread_id: ThreadId,
        interaction_id: PendingInteractionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        receipt: Option<ApprovalReceipt>,
    },
    ApproveSetup {
        id: u64,
        project_id: ProjectId,
        hash: String,
        run: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        receipt: Option<ApprovalReceipt>,
    },
    PairStart {
        id: u64,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        advertise: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        auto_confirm: bool,
    },
    PairConfirm {
        id: u64,
        code: String,
    },
    PairRevoke {
        id: u64,
        device_id: String,
    },
    PairList {
        id: u64,
    },
    PairRedeem {
        id: u64,
        ticket: String,
        device_id: String,
        label: String,
        signature: String,
    },
    Ping {
        seq: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum HostFrame {
    Reply {
        id: u64,
        result: FrameResult<Box<OpResult>>,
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
        #[serde(default)]
        sections: Vec<Section>,
        #[serde(default)]
        saved_programs: Vec<SavedProgram>,
        #[serde(default)]
        thread_runtimes: BTreeMap<ThreadId, ThreadRuntime>,
        #[serde(default)]
        queued: BTreeMap<ThreadId, Vec<QueuedMessage>>,
        #[serde(default)]
        pending_interactions: Vec<PendingInteraction>,
        #[serde(default)]
        standalone_approvals: Vec<PendingInteraction>,
        #[serde(default)]
        pending: Vec<PendingInteraction>,
    },
    PairRedeemed {
        id: u64,
        host_id: String,
        device_id: String,
        scope: DeviceScope,
    },
    Pong {
        seq: u64,
    },
    Event(HostEvent),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostEvent {
    WorkspaceChanged {
        generation: u64,
        projects: Vec<Project>,
        threads: Vec<Thread>,
        environments: Vec<Environment>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        sections: Vec<Section>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        saved_programs: Vec<SavedProgram>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        thread_runtimes: BTreeMap<ThreadId, ThreadRuntime>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        queued: BTreeMap<ThreadId, Vec<QueuedMessage>>,
    },
    ThreadEvent {
        thread_id: ThreadId,
        event: Box<Event>,
    },
    ScreenDirty {
        thread_id: ThreadId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terminal: Option<u32>,
    },
    PendingChanged {
        pending: Vec<PendingInteraction>,
    },
    Notification(NotificationEvent),
    PreferenceChanged(PreferenceDelta),
    GridUpdate(GridUpdate),
    WorkspaceDelta(WorkspaceDelta),
    Lagged {
        skipped: u64,
    },
    Resync {
        generation: u64,
    },
}

#[must_use]
pub fn setup_interaction_id(project_id: &ProjectId, hash: &str) -> String {
    format!("setup:{}:{hash}", project_id.0)
}

#[must_use]
pub fn setup_prompt(project_id: &ProjectId, hash: &str) -> String {
    format!(
        "Approve setup script for project {} at {hash}",
        project_id.0
    )
}

#[must_use]
pub fn setup_option_id(run: bool) -> &'static str {
    if run { "approve" } else { "decline" }
}

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("frame is {size} bytes, over the {MAX_FRAME_BYTES} byte limit")]
    FrameTooLarge { size: usize },
    #[error("frame contains an embedded line break")]
    InvalidFraming,
    #[error("could not encode frame: {0}")]
    Encode(#[source] serde_json::Error),
    #[error("could not decode frame: {0}")]
    Decode(#[source] serde_json::Error),
}

struct BoundedLine {
    bytes: Vec<u8>,
    size: usize,
    overflow: bool,
}

impl io::Write for BoundedLine {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.size = self.size.saturating_add(buf.len());
        if self.overflow || self.size > MAX_FRAME_BYTES {
            if !self.overflow {
                self.overflow = true;
                self.bytes = Vec::new();
            }
            return Ok(buf.len());
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Encodes a frame as one JSON line of at most [`MAX_FRAME_BYTES`] bytes.
/// # Errors
/// Returns [`ProtocolError::FrameTooLarge`] when the frame exceeds [`MAX_FRAME_BYTES`], or
/// [`ProtocolError::Encode`] when the value cannot be serialized as JSON.
pub fn encode_line(frame: &impl Serialize) -> Result<String, ProtocolError> {
    let mut line = BoundedLine {
        bytes: Vec::new(),
        size: 0,
        overflow: false,
    };
    serde_json::to_writer(&mut line, frame).map_err(ProtocolError::Encode)?;
    if line.overflow {
        return Err(ProtocolError::FrameTooLarge { size: line.size });
    }
    String::from_utf8(line.bytes).map_err(|error| {
        ProtocolError::Encode(serde_json::Error::io(io::Error::new(
            io::ErrorKind::InvalidData,
            error,
        )))
    })
}

/// Decodes one JSON frame line of at most [`MAX_FRAME_BYTES`] bytes.
/// # Errors
/// Returns [`ProtocolError::InvalidFraming`], [`ProtocolError::FrameTooLarge`], or
/// [`ProtocolError::Decode`].
pub fn decode_line<T: DeserializeOwned>(line: &str) -> Result<T, ProtocolError> {
    let line = match line.strip_suffix('\n') {
        Some(rest) => rest.strip_suffix('\r').unwrap_or(rest),
        None => line,
    };
    if line.contains(['\n', '\r']) {
        return Err(ProtocolError::InvalidFraming);
    }
    if line.len() > MAX_FRAME_BYTES {
        return Err(ProtocolError::FrameTooLarge { size: line.len() });
    }
    serde_json::from_str(line).map_err(ProtocolError::Decode)
}

/// Reads one newline-terminated frame line of at most [`MAX_FRAME_BYTES`] bytes.
/// # Errors
/// Returns an I/O error when reading fails, the line is too long, or its bytes are not UTF-8.
pub fn read_frame_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    FrameReader::new(MAX_FRAME_BYTES).read_line(reader)
}

/// Writes one frame as a newline-terminated JSON line and flushes the writer.
/// # Errors
/// Returns an I/O error when the frame cannot be encoded, written, or flushed.
pub fn write_frame_line(writer: &mut impl Write, frame: &impl Serialize) -> io::Result<()> {
    let mut line = encode_line(frame)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    line.push('\n');
    writer.write_all(line.as_bytes())?;
    writer.flush()
}
