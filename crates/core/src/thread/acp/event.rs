use std::time::Duration;

use kg_domain::{EventKind, ThreadOption, TurnOutcome};
use kg_terminal::Exit;

use super::link::FileSupport;
use super::map;
use super::proto::RpcError;

#[derive(Debug, thiserror::Error)]
pub(super) enum AcpError {
    #[error("could not start {program} in {cwd}: {source}")]
    Spawn {
        program: String,
        cwd: String,
        source: std::io::Error,
    },
    #[error("the agent gave no pipes")]
    NoPipes,
    #[error("could not set up the agent's pipes: {0}")]
    Pipes(#[source] std::io::Error),
    #[error("{0}")]
    Handshake(Timeout),
    #[error(transparent)]
    Protocol(#[from] RpcError),
    #[error("the agent could not fork the conversation: {0}")]
    Fork(#[source] RpcError),
    #[error("the thread ended")]
    Ended,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Timeout {
    Idle(Duration),
    Max(Duration),
}

impl std::fmt::Display for Timeout {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Idle(duration) => write!(
                formatter,
                "the agent stopped responding during startup ({} s without progress)",
                duration.as_secs()
            ),
            Self::Max(duration) => write!(
                formatter,
                "the agent did not finish starting in {} s",
                duration.as_secs()
            ),
        }
    }
}

#[derive(Debug)]
pub(super) enum AcpEvent {
    Session {
        id: String,
        restored: Restored,
        options: Vec<ThreadOption>,
        support: SessionSupport,
        replay: Replay,
        pinned: Vec<String>,
    },
    Log(EventKind),
    Chunk {
        thought: bool,
        text: String,
        message_id: Option<String>,
    },
    Permission {
        tool: kg_domain::ToolCall,
        options: Vec<kg_domain::InteractionOption>,
        answer: async_channel::Sender<crate::workspace::Reply>,
    },
    PermissionsCleared,
    TurnDone {
        outcome: TurnOutcome,
        error: Option<String>,
    },
    Cursor(map::Cursor),
    Ended {
        exit: Option<Exit>,
        error: Option<String>,
    },
}

// What a session's handshake settled: the files the agent takes, whether its request carried
// the note, so the `kg mcp` instructions leave the note out, and whether it can fork.
#[derive(Clone, Copy, Debug)]
pub(super) struct SessionSupport {
    pub(super) files: FileSupport,
    pub(super) note: bool,
    pub(super) forks: bool,
}

#[derive(Debug)]
pub(super) enum Restored {
    Loaded,
    New,
    Refused(String),
    Forked,
}

#[derive(Debug, Default)]
pub(super) struct Replay {
    pub(super) messages: Vec<(Option<String>, String)>,
    pub(super) cursors: Vec<map::Cursor>,
}
