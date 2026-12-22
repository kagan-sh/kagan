use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use futures::StreamExt as _;
use futures::channel::mpsc;
use kg_domain::{ChatProtocol, EventKind, ThreadOption, TurnOutcome};
use kg_terminal::Exit;

use crate::runtime::Runtime;

use super::super::program::AdapterRun;
use super::adapter;
use super::map;
use super::proto::{self, Connection, RpcError, SessionEvent};
use super::startup::{Progress, Timeout};
use super::transport::{Transport, carry, exit_status, join, pump, send, spawn, tail_text};
use super::wire::{ContentBlock, McpServerStdio};

mod open;
mod serve;

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;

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

#[derive(Clone, Copy, Debug)]
pub(super) struct FileSupport {
    pub(super) images: bool,
    pub(super) embedded: bool,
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
pub(super) enum AcpCommand {
    Prompt(Vec<ContentBlock>),
    Cancel,
    SetOption { option: String, value: String },
}

#[derive(Debug)]
pub(super) enum Restored {
    Loaded,
    New,
    Refused(String),
    Forked,
}

#[derive(Debug)]
pub(super) enum Opening {
    New,
    Load(kg_domain::Conversation),
    Fork {
        source: kg_domain::Conversation,
        cursor: Option<kg_domain::Cursor>,
    },
}

#[derive(Debug, Default)]
pub(super) struct Replay {
    pub(super) messages: Vec<(Option<String>, String)>,
    pub(super) cursors: Vec<map::Cursor>,
}

#[derive(Debug)]
pub(super) struct Session {
    pub(super) opening: Opening,
    pub(super) servers: Vec<McpServerStdio>,
    pub(super) note: Option<String>,
    pub(super) plugin: Option<PathBuf>,
    pub(super) allow_native_subagents: bool,
    pub(super) forwarded: crate::thread::AcpForwardedOptions,
}

pub(super) struct Active<'a> {
    id: String,
    connection: &'a Connection,
    events: &'a mut mpsc::UnboundedReceiver<SessionEvent>,
}

impl<'a> Active<'a> {
    fn new(
        id: String,
        connection: &'a Connection,
        events: &'a mut mpsc::UnboundedReceiver<SessionEvent>,
    ) -> Self {
        Self {
            id,
            connection,
            events,
        }
    }

    pub(super) fn session_id(&self) -> &str {
        &self.id
    }

    pub(super) fn connection(&self) -> &Connection {
        self.connection
    }

    pub(super) fn send_prompt_blocks(&self, prompt: Vec<ContentBlock>) -> Result<(), RpcError> {
        self.connection.prompt(&self.id, prompt)
    }

    async fn read_update(&mut self) -> Option<SessionEvent> {
        self.events.next().await
    }
}

pub(super) struct Launch {
    pub(super) program: PathBuf,
    pub(super) args: Vec<OsString>,
    pub(super) cwd: PathBuf,
    pub(super) env: Vec<(OsString, OsString)>,
    pub(super) session: Session,
    pub(super) protocol: ChatProtocol,
    pub(super) adapter: Option<AdapterRun>,
}

pub(super) struct Wiring<'a> {
    pub(super) folder: PathBuf,
    pub(super) session: Session,
    pub(super) adapter: Option<AdapterRun>,
    pub(super) events: &'a async_channel::Sender<AcpEvent>,
    pub(super) commands: async_channel::Receiver<AcpCommand>,
    pub(super) runtime: &'a Runtime,
    pub(super) progress: Progress,
}

pub(super) async fn run(
    launch: Launch,
    runtime: Runtime,
    events: async_channel::Sender<AcpEvent>,
    commands: async_channel::Receiver<AcpCommand>,
) {
    let mut process = match spawn(&launch) {
        Ok(process) => process,
        Err(error) => {
            ended(&events, launch.adapter.as_ref(), error).await;
            return;
        }
    };
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let progress = Progress::new();
    let transport = match carry(&mut process, &tail, &progress) {
        Ok(transport) => transport,
        Err(error) => {
            ended(&events, launch.adapter.as_ref(), error).await;
            return;
        }
    };
    let Transport {
        lines,
        frames,
        inbound,
        outbound,
    } = transport;
    let connection = connect(
        inbound,
        outbound,
        Wiring {
            folder: launch.cwd.clone(),
            session: launch.session,
            adapter: launch.adapter,
            events: &events,
            commands,
            runtime: &runtime,
            progress,
        },
    );
    let failure = pump(lines, frames, connection, &runtime)
        .await
        .err()
        .map(|error| error.to_string());
    let exit = exit_status(&mut process, &runtime).await;
    // A clean exit needs no explanation; anything else gets the agent's own last words.
    let tail = tail_text(&tail).filter(|_| exit != Some(Exit::Code(0)));
    send(
        &events,
        AcpEvent::Ended {
            exit,
            error: join(failure, tail),
        },
    )
    .await;
}

async fn ended(
    events: &async_channel::Sender<AcpEvent>,
    adapter: Option<&AdapterRun>,
    error: impl ToString,
) {
    if let Some(adapter) = adapter {
        adapter::failed(adapter);
    }
    send(
        events,
        AcpEvent::Ended {
            exit: None,
            error: Some(error.to_string()),
        },
    )
    .await;
}

async fn connect(
    inbound: mpsc::UnboundedReceiver<proto::Message>,
    outbound: mpsc::UnboundedSender<proto::Message>,
    wiring: Wiring<'_>,
) -> Result<(), AcpError> {
    let (connection, session_events, driver) = proto::link(inbound, outbound);
    let talk = open::talk(connection, session_events, wiring);
    match futures::future::select(Box::pin(talk), Box::pin(driver)).await {
        futures::future::Either::Left((result, _)) => result,
        futures::future::Either::Right(((), talk)) => talk.await,
    }
}
