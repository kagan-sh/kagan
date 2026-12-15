use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::BackgroundExecutor;
use kg_domain::{EventKind, ThreadCommand, ThreadOption, ToolStatus, TurnOutcome};
use kg_process::Process;
use kg_terminal::Exit;

use super::guard;
use super::map;
use super::option::{Options, choose};
use super::permission::Asking;
use super::proto::{self, Connection, RpcError, SessionEvent};
use super::transport::{EXIT_GRACE, Transport, carry, pump, spawn, tail_text};
use super::wire::{
    ClientCapabilities, ClientSessionCapabilities, ContentBlock, ForkSessionRequest,
    ForkSessionResponse, InitializeRequest, InitializeResponse, LoadSessionRequest,
    LoadSessionResponse, McpServerStdio, Meta, NewSessionRequest, NewSessionResponse,
    ProtocolVersion, SessionCursorsCapabilities, SystemPrompt,
};

const STARTUP: Duration = Duration::from_secs(30);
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
    Protocol(#[from] proto::RpcError),
    #[error("the agent could not fork the conversation: {0}")]
    Fork(#[source] proto::RpcError),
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
    let talk = talk(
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

struct Handshake {
    files: FileSupport,
    forks: bool,
    load_session: bool,
    prompt_advertised: bool,
}

async fn handshake(connection: &Connection) -> Result<Handshake, AcpError> {
    let initialized: InitializeResponse = connection
        .request(
            "initialize",
            InitializeRequest {
                protocol_version: ProtocolVersion::V1,
                client_capabilities: ClientCapabilities {
                    session: Some(ClientSessionCapabilities {
                        cursors: Some(SessionCursorsCapabilities {}),
                    }),
                },
            },
        )
        .await?;
    let agent = initialized.agent_capabilities;
    let capabilities = agent.prompt_capabilities;
    Ok(Handshake {
        files: FileSupport {
            images: capabilities.image,
            embedded: capabilities.embedded_context,
        },
        forks: agent.session_capabilities.fork.is_some() && agent.load_session,
        load_session: agent.load_session,
        prompt_advertised: agent.session_capabilities.system_prompt.is_some(),
    })
}

struct OpenContext {
    folder: PathBuf,
    servers: Vec<McpServerStdio>,
    prompt: Option<SystemPrompt>,
    meta: Option<Meta>,
}

async fn open_session<'a>(
    connection: &'a Connection,
    events: &'a mut mpsc::UnboundedReceiver<SessionEvent>,
    folder: PathBuf,
    session: Session,
) -> Result<(Active<'a>, Restored, Options, SessionSupport, Replay), AcpError> {
    let Session {
        opening,
        servers,
        note,
        plugin,
        allow_native_subagents,
        forwarded,
    } = session;
    let Handshake {
        files,
        forks,
        load_session,
        prompt_advertised,
    } = handshake(connection).await?;
    let prompt = guard::prompt(note.as_deref(), prompt_advertised);
    let meta = guard::meta(
        note.is_some(),
        plugin.as_deref(),
        allow_native_subagents,
        &forwarded,
    );
    let open = OpenContext {
        folder,
        servers,
        prompt,
        meta,
    };
    let (session, restored, options, replay): (_, Restored, _, Replay) = match opening {
        Opening::Load(conversation) if load_session => {
            let session_id = conversation.to_string();
            let request = LoadSessionRequest {
                session_id: session_id.clone(),
                cwd: open.folder.clone(),
                mcp_servers: open.servers.clone(),
                system_prompt: open.prompt.clone(),
                meta: open.meta.clone(),
            };
            match connection
                .request::<LoadSessionResponse>("session/load", request)
                .await
            {
                Ok(response) => {
                    let options =
                        Options::new(response.modes.as_ref(), response.config_options.as_deref());
                    let mut session = Active::new(session_id, connection, events);
                    let replay = harvest(&mut session);
                    (session, Restored::Loaded, options, replay)
                }
                Err(error) => {
                    let (session, options) = new_session(connection, events, &open).await?;
                    (
                        session,
                        Restored::Refused(error.to_string()),
                        options,
                        Replay::default(),
                    )
                }
            }
        }
        Opening::New | Opening::Load(_) => {
            let (session, options) = new_session(connection, events, &open).await?;
            (session, Restored::New, options, Replay::default())
        }
        Opening::Fork { source, cursor } => {
            if forks {
                fork_session(connection, events, &open, source, cursor).await?
            } else {
                let (session, options) = new_session(connection, events, &open).await?;
                (session, Restored::New, options, Replay::default())
            }
        }
    };
    let support = SessionSupport {
        files,
        note: open.prompt.is_some(),
        forks,
    };
    Ok((session, restored, options, support, replay))
}

// A fork never falls back to a new session: when the agent refuses, the thread keeps its
// transcript and the op fails.
async fn fork_session<'a>(
    connection: &'a Connection,
    events: &'a mut mpsc::UnboundedReceiver<SessionEvent>,
    open: &OpenContext,
    source: kg_domain::Conversation,
    cursor: Option<kg_domain::Cursor>,
) -> Result<(Active<'a>, Restored, Options, Replay), AcpError> {
    let request = ForkSessionRequest {
        session_id: source.to_string(),
        cursor_id: cursor.map(|cursor| cursor.as_str().to_owned()),
        cwd: open.folder.clone(),
        mcp_servers: open.servers.clone(),
        system_prompt: open.prompt.clone(),
        meta: open.meta.clone(),
    };
    let forked: ForkSessionResponse = connection
        .request("session/fork", request)
        .await
        .map_err(AcpError::Fork)?;
    let options = Options::new(forked.modes.as_ref(), forked.config_options.as_deref());
    let request = LoadSessionRequest {
        session_id: forked.session_id,
        cwd: open.folder.clone(),
        mcp_servers: open.servers.clone(),
        system_prompt: open.prompt.clone(),
        meta: open.meta.clone(),
    };
    match attach(connection, events, request).await {
        Ok((session, load, replay)) => {
            let options = if options.list.is_empty() {
                load
            } else {
                options
            };
            Ok((session, Restored::Forked, options, replay))
        }
        Err(error) => Err(AcpError::Fork(error)),
    }
}

// A fresh session for a thread with no conversation to load or fork.
async fn new_session<'a>(
    connection: &'a Connection,
    events: &'a mut mpsc::UnboundedReceiver<SessionEvent>,
    open: &OpenContext,
) -> Result<(Active<'a>, Options), RpcError> {
    let request = NewSessionRequest {
        cwd: open.folder.clone(),
        mcp_servers: open.servers.clone(),
        system_prompt: open.prompt.clone(),
        meta: open.meta.clone(),
    };
    let response: NewSessionResponse = connection.request("session/new", request).await?;
    let options = Options::new(response.modes.as_ref(), response.config_options.as_deref());
    let session = Active::new(response.session_id, connection, events);
    Ok((session, options))
}

// Loads a stored or forked session and harvests its replay for cursor alignment.
async fn attach<'a>(
    connection: &'a Connection,
    events: &'a mut mpsc::UnboundedReceiver<SessionEvent>,
    request: LoadSessionRequest,
) -> Result<(Active<'a>, Options, Replay), RpcError> {
    let session_id = request.session_id.clone();
    let response: LoadSessionResponse = connection.request("session/load", request).await?;
    let options = Options::new(response.modes.as_ref(), response.config_options.as_deref());
    let mut session = Active::new(session_id, connection, events);
    let replay = harvest(&mut session);
    Ok((session, options, replay))
}

async fn talk(
    connection: Connection,
    mut session_events: mpsc::UnboundedReceiver<SessionEvent>,
    folder: PathBuf,
    session: Session,
    events: &async_channel::Sender<AcpEvent>,
    commands: async_channel::Receiver<AcpCommand>,
    executor: &BackgroundExecutor,
) -> Result<(), AcpError> {
    let handshake = open_session(&connection, &mut session_events, folder.clone(), session);
    let setup =
        match futures::future::select(Box::pin(handshake), Box::pin(executor.timer(STARTUP))).await
        {
            futures::future::Either::Left((result, _)) => result?,
            futures::future::Either::Right(_) => return Err(AcpError::Handshake(STARTUP)),
        };
    let (mut session, restored, options, support, replay) = setup;
    let id = session.session_id().to_owned();
    if events
        .send(AcpEvent::Session {
            id,
            restored,
            options: options.list.clone(),
            support,
            replay,
        })
        .await
        .is_err()
    {
        return Err(AcpError::Ended);
    }
    serve(&mut session, &commands, events, options).await
}

// The replay is the conversation kagan already stores; only its person's messages and cursors
// are kept, to align the replay with the thread's log. Everything else is dropped, as today.
fn harvest(session: &mut Active<'_>) -> Replay {
    // The connection queues every replay update before it resolves the load response, so this sees them all.
    let mut replay = Replay::default();
    while let Ok(event) = session.events.try_recv() {
        match event {
            SessionEvent::Notification(notification) => {
                if let Some(chunk) = map::user_message(&notification.update) {
                    match replay.messages.last_mut() {
                        Some((last_id, text))
                            if last_id.is_some() && *last_id == chunk.message_id =>
                        {
                            text.push_str(&chunk.text);
                        }
                        _ => replay.messages.push((chunk.message_id, chunk.text)),
                    }
                } else if let Some(map::Update::Cursor(cursor)) = map::read(&notification.update) {
                    replay.cursors.push(cursor);
                }
            }
            SessionEvent::Request(_, responder)
            | SessionEvent::UnknownRequest { responder, .. } => {
                let _ = responder.respond_error(RpcError::method_not_found());
            }
            SessionEvent::PromptResponse(_) => {}
        }
    }
    replay
}

#[derive(Default)]
struct Unread(HashSet<String>);

impl Unread {
    fn once(&mut self, key: &str, line: impl FnOnce() -> String) {
        if self.0.insert(key.to_owned()) {
            eprintln!("kg: {}", line());
        }
    }
}

// ACP re-sends the whole output on every update; one the log already holds is not written again.
#[derive(Default)]
struct Repeats(HashMap<String, String>);

impl Repeats {
    fn repeats(&mut self, tool: &kg_domain::ToolCall) -> bool {
        let last = self.0.remove(&tool.id);
        let Some(output) = &tool.output else {
            return false;
        };
        if matches!(
            tool.status,
            Some(ToolStatus::Completed | ToolStatus::Failed)
        ) {
            return false;
        }
        let only_output = tool.name.is_none()
            && tool.kind.is_none()
            && tool.title.is_none()
            && tool.status.is_none()
            && tool.input.is_none()
            && tool.diff.is_empty()
            && tool.locations.is_empty();
        self.0.insert(tool.id.clone(), output.clone());
        only_output && last.is_some_and(|last| last == *output)
    }
}

async fn serve(
    session: &mut Active<'_>,
    commands: &async_channel::Receiver<AcpCommand>,
    events: &async_channel::Sender<AcpEvent>,
    mut options: Options,
) -> Result<(), AcpError> {
    use futures::FutureExt as _;

    let mut unread = Unread::default();
    let mut repeats = Repeats::default();
    let mut asking = Asking::default();
    let mut sent_commands: Option<Vec<ThreadCommand>> = None;
    loop {
        let step = if let Some(answer) = asking.opening() {
            futures::select_biased! {
                command = commands.recv().fuse() => match command {
                    Ok(command) => Step::Command(command),
                    Err(_) => Step::Closed,
                },
                update = session.read_update().fuse() => Step::Update(update.map(Box::new)),
                answer = answer.recv().fuse() => Step::Answer(answer),
            }
        } else {
            futures::select_biased! {
                command = commands.recv().fuse() => match command {
                    Ok(command) => Step::Command(command),
                    Err(_) => Step::Closed,
                },
                update = session.read_update().fuse() => Step::Update(update.map(Box::new)),
            }
        };
        match step {
            Step::Update(Some(message)) => {
                heard(
                    *message,
                    events,
                    &mut unread,
                    &mut repeats,
                    &mut asking,
                    &mut options,
                    &mut sent_commands,
                )
                .await;
            }
            Step::Answer(answer) => asking.answered(answer),
            Step::Command(AcpCommand::Prompt(prompt)) => session.send_prompt_blocks(prompt)?,
            Step::Command(AcpCommand::Cancel) => {
                session.connection().cancel(session.session_id())?;
                asking.cancel();
            }
            Step::Command(AcpCommand::SetOption { option, value }) => {
                choose(session, events, &mut options, option, value).await;
            }
            // The update stream closes when the agent's output ends, and the commands when the
            // thread does. Either way the connection is over, not failed: the exit and the tail
            // say how it ended.
            Step::Update(None) | Step::Closed => return Ok(()),
        }
    }
}

enum Step {
    Update(Option<Box<SessionEvent>>),
    Command(AcpCommand),
    Answer(Result<crate::workspace::Reply, async_channel::RecvError>),
    Closed,
}

async fn heard(
    message: SessionEvent,
    events: &async_channel::Sender<AcpEvent>,
    unread: &mut Unread,
    repeats: &mut Repeats,
    asking: &mut Asking,
    options: &mut Options,
    commands: &mut Option<Vec<ThreadCommand>>,
) {
    match message {
        SessionEvent::PromptResponse(response) => {
            let (outcome, error) = match response {
                Ok(response) => map::outcome(response.stop_reason),
                Err(error) => (TurnOutcome::Failed, Some(error.to_string())),
            };
            send(events, AcpEvent::TurnDone { outcome, error }).await;
        }
        other => {
            answer(other, events, unread, repeats, asking, options, commands).await;
        }
    }
}

fn emit_commands(last: Option<&[ThreadCommand]>, next: &[ThreadCommand]) -> bool {
    last.is_none_or(|last| last != next)
}

async fn answer(
    event: SessionEvent,
    events: &async_channel::Sender<AcpEvent>,
    unread: &mut Unread,
    repeats: &mut Repeats,
    asking: &mut Asking,
    options: &mut Options,
    commands: &mut Option<Vec<ThreadCommand>>,
) {
    match event {
        SessionEvent::Notification(notification) => match map::read(&notification.update) {
            Some(map::Update::Message(chunk)) => {
                send(
                    events,
                    AcpEvent::Chunk {
                        thought: false,
                        text: chunk.text,
                        message_id: chunk.message_id,
                    },
                )
                .await;
            }
            Some(map::Update::Thought(chunk)) => {
                send(
                    events,
                    AcpEvent::Chunk {
                        thought: true,
                        text: chunk.text,
                        message_id: chunk.message_id,
                    },
                )
                .await;
            }
            Some(map::Update::Tool(tool)) => {
                if !repeats.repeats(&tool) {
                    send(events, AcpEvent::Log(EventKind::Tool(tool))).await;
                }
            }
            Some(map::Update::Plan(entries)) => {
                send(events, AcpEvent::Log(EventKind::Plan { entries })).await;
            }
            Some(map::Update::Usage { used, size }) => {
                send(events, AcpEvent::Log(EventKind::Usage { used, size })).await;
            }
            Some(update @ (map::Update::Mode(_) | map::Update::Config(_))) => {
                if options.changed(&update) {
                    send(
                        events,
                        AcpEvent::Log(EventKind::Options {
                            options: options.list.clone(),
                        }),
                    )
                    .await;
                }
            }
            Some(map::Update::Commands(next)) => {
                if emit_commands(commands.as_deref(), &next) {
                    *commands = Some(next.clone());
                    send(
                        events,
                        AcpEvent::Log(EventKind::Commands { commands: next }),
                    )
                    .await;
                }
            }
            Some(map::Update::Cursor(cursor)) => {
                send(events, AcpEvent::Cursor(cursor)).await;
            }
            None => {
                let name = map::name(&notification.update);
                unread.once(&name, || {
                    format!("the agent sent {name}, which kagan does not draw yet")
                });
            }
        },
        SessionEvent::Request(request, responder) => {
            asking.ask(request, responder, events).await;
        }
        // The protocol answers a request kagan drops with an error, so its caller never waits; the
        // log says which one, once, so a dialect kagan does not know is visible.
        SessionEvent::UnknownRequest { method, responder } => {
            unread.once(&method, || {
                format!("the agent asked for {method}, which kagan does not serve yet")
            });
            let _ = responder.respond_error(proto::RpcError::method_not_found());
        }
        SessionEvent::PromptResponse(_) => {}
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

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;
