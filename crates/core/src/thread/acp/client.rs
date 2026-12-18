use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::BackgroundExecutor;
use kg_domain::{EventKind, ThreadOption, TurnOutcome};
use kg_process::Process;
use kg_terminal::Exit;

use super::map;
use super::proto::{self, Connection, RpcError, SessionEvent};
use super::transport::{EXIT_GRACE, Transport, carry, pump, spawn, tail_text};
use super::wire::{ContentBlock, McpServerStdio};

mod open;
mod serve;

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;

const EXIT_POLL: Duration = Duration::from_millis(20);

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
    #[error("the agent did not answer in {} s", .0.as_secs())]
    Handshake(Duration),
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
    pub(super) forwarded: crate::thread::run::AcpForwardedOptions,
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
}

pub(super) async fn run(
    launch: Launch,
    executor: BackgroundExecutor,
    events: async_channel::Sender<AcpEvent>,
    commands: async_channel::Receiver<AcpCommand>,
) {
    let mut process = match spawn(&launch) {
        Ok(process) => process,
        Err(error) => {
            send(
                &events,
                AcpEvent::Ended {
                    exit: None,
                    error: Some(error.to_string()),
                },
            )
            .await;
            return;
        }
    };
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let transport = match carry(&mut process, &tail) {
        Ok(transport) => transport,
        Err(error) => {
            send(
                &events,
                AcpEvent::Ended {
                    exit: None,
                    error: Some(error.to_string()),
                },
            )
            .await;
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
        launch.cwd.clone(),
        launch.session,
        &events,
        commands,
        &executor,
    );
    let failure = pump(lines, frames, connection, &executor)
        .await
        .err()
        .map(|error| error.to_string());
    let exit = exit_status(&mut process, &executor).await;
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

async fn send(events: &async_channel::Sender<AcpEvent>, event: AcpEvent) {
    let _ = events.send(event).await;
}

fn join(failure: Option<String>, tail: Option<String>) -> Option<String> {
    match (failure, tail) {
        (Some(failure), Some(tail)) => Some(format!("{failure}\n{tail}")),
        (failure, tail) => failure.or(tail),
    }
}

async fn connect(
    inbound: mpsc::UnboundedReceiver<proto::Message>,
    outbound: mpsc::UnboundedSender<proto::Message>,
    folder: PathBuf,
    session: Session,
    events: &async_channel::Sender<AcpEvent>,
    commands: async_channel::Receiver<AcpCommand>,
    executor: &BackgroundExecutor,
) -> Result<(), AcpError> {
    let (connection, session_events, driver) = proto::link(inbound, outbound);
    let talk = open::talk(
        connection,
        session_events,
        folder,
        session,
        events,
        commands,
        executor,
    );
    match futures::future::select(Box::pin(talk), Box::pin(driver)).await {
        futures::future::Either::Left((result, _)) => result,
        futures::future::Either::Right(((), talk)) => talk.await,
    }
}

async fn exit_status(process: &mut Process, executor: &BackgroundExecutor) -> Option<Exit> {
    let started = Instant::now();
    loop {
        match process.child().try_status() {
            Ok(Some(status)) => return exit_of(status),
            Ok(None) if started.elapsed() < EXIT_GRACE => executor.timer(EXIT_POLL).await,
            Ok(None) => {
                process.kill();
                return killed(process, executor).await;
            }
            Err(_) => return None,
        }
    }
}

async fn killed(process: &mut Process, executor: &BackgroundExecutor) -> Option<Exit> {
    for _ in 0..10 {
        if let Ok(Some(status)) = process.child().try_status() {
            return exit_of(status);
        }
        executor.timer(EXIT_POLL).await;
    }
    None
}

fn exit_of(status: ExitStatus) -> Option<Exit> {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return Some(Exit::Signal(signal));
    }
    status.code().map(exit_code)
}

// Windows reports a code above `i32::MAX` as a negative number, so the sign is cast away, not refused.
fn exit_code(code: i32) -> Exit {
    Exit::Code(code.cast_unsigned())
}
