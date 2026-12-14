use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    CancelNotification, ClientCapabilities, ClientSessionCapabilities, ContentBlock,
    ForkSessionRequest, InitializeRequest, LoadSessionRequest, McpServer, NewSessionRequest,
    RequestPermissionRequest, SessionCursorsCapabilities, SessionNotification,
};
use agent_client_protocol::v1::{ActiveSession, SessionMessage, SessionSetup};
use agent_client_protocol::{Agent, Channel, Client, Dispatch};
use gpui_kit::BackgroundExecutor;
use kg_domain::{EventKind, ThreadCommand, ThreadOption, ToolStatus, TurnOutcome};
use kg_process::Process;
use kg_terminal::Exit;

use super::guard;
use super::map;
use super::option::{Options, choose};
use super::permission::Asking;
use super::transport::{EXIT_GRACE, Transport, carry, pump, spawn, tail_text};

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
    Protocol(#[from] agent_client_protocol::Error),
    #[error("the agent could not fork the conversation: {0}")]
    Fork(#[source] agent_client_protocol::Error),
    #[error("the thread ended")]
    Ended,
}

impl From<AcpError> for agent_client_protocol::Error {
    fn from(error: AcpError) -> Self {
        // The SDK's closure carries its own error type, so kagan's failure becomes its message.
        Self::new(
            agent_client_protocol::ErrorCode::INTERNAL_ERROR,
            error.to_string(),
        )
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
    pub(super) servers: Vec<McpServer>,
    pub(super) note: Option<String>,
    pub(super) plugin: Option<PathBuf>,
    pub(super) allow_native_subagents: bool,
    pub(super) forwarded: crate::thread::run::AcpForwardedOptions,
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
        channel,
    } = transport;
    let connection = connect(
        channel,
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
    transport: Channel,
    folder: PathBuf,
    session: Session,
    events: &async_channel::Sender<AcpEvent>,
    commands: async_channel::Receiver<AcpCommand>,
    executor: &BackgroundExecutor,
) -> Result<(), AcpError> {
    // The SDK's closure carries its own error type, so kagan's failure becomes its message there.
    let failed = Client
        .v1()
        .name("kagan")
        .connect_with(transport, async |cx| {
            talk(cx, folder, session, events, commands, executor)
                .await
                .map_err(agent_client_protocol::Error::from)
        })
        .await;
    failed.map_err(AcpError::from)
}

async fn open_session(
    cx: &agent_client_protocol::v1::ConnectionTo<Agent>,
    folder: PathBuf,
    session: Session,
) -> Result<
    (
        agent_client_protocol::v1::ActiveSession<'_, Agent>,
        Restored,
        Options,
        SessionSupport,
        Replay,
    ),
    AcpError,
> {
    let Session {
        opening,
        servers,
        note,
        plugin,
        allow_native_subagents,
        forwarded,
    } = session;
    let initialized = cx
        .send_request(
            InitializeRequest::new(ProtocolVersion::V1).client_capabilities(
                ClientCapabilities::new().session(
                    ClientSessionCapabilities::new().cursors(SessionCursorsCapabilities::new()),
                ),
            ),
        )
        .block_task()
        .await?;
    let forks = initialized
        .agent_capabilities
        .session_capabilities
        .fork
        .is_some()
        && initialized.agent_capabilities.load_session;
    let advertised = initialized
        .agent_capabilities
        .session_capabilities
        .system_prompt
        .is_some();
    let capabilities = initialized.agent_capabilities.prompt_capabilities;
    let files = FileSupport {
        images: capabilities.image,
        embedded: capabilities.embedded_context,
    };
    let prompt = guard::prompt(note.as_deref(), advertised);
    let meta = guard::meta(
        note.is_some(),
        plugin.as_deref(),
        allow_native_subagents,
        &forwarded,
    );
    let (session, restored, options, replay): (_, Restored, _, Replay) = match opening {
        Opening::Load(conversation) if initialized.agent_capabilities.load_session => {
            let request = LoadSessionRequest::new(conversation.to_string(), &folder)
                .mcp_servers(servers.clone())
                .system_prompt(prompt.clone())
                .meta(meta.clone());
            match attach(cx, request).await {
                Ok((session, options, replay)) => (session, Restored::Loaded, options, replay),
                Err(error) => {
                    let (session, options) =
                        new_session(cx, &folder, &servers, prompt.as_ref(), meta.as_ref()).await?;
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
            let (session, options) =
                new_session(cx, &folder, &servers, prompt.as_ref(), meta.as_ref()).await?;
            (session, Restored::New, options, Replay::default())
        }
        Opening::Fork { source, cursor } => {
            if forks {
                fork_session(
                    cx,
                    &folder,
                    &servers,
                    prompt.as_ref(),
                    meta.as_ref(),
                    source,
                    cursor,
                )
                .await?
            } else {
                let (session, options) =
                    new_session(cx, &folder, &servers, prompt.as_ref(), meta.as_ref()).await?;
                (session, Restored::New, options, Replay::default())
            }
        }
    };
    let support = SessionSupport {
        files,
        note: prompt.is_some(),
        forks,
    };
    Ok((session, restored, options, support, replay))
}

// A fork never falls back to a new session: when the agent refuses, the thread keeps its
// transcript and the op fails.
async fn fork_session(
    cx: &agent_client_protocol::v1::ConnectionTo<Agent>,
    folder: &PathBuf,
    servers: &[McpServer],
    prompt: Option<&agent_client_protocol::v1::schema::SystemPrompt>,
    meta: Option<&agent_client_protocol::v1::schema::Meta>,
    source: kg_domain::Conversation,
    cursor: Option<kg_domain::Cursor>,
) -> Result<
    (
        agent_client_protocol::v1::ActiveSession<'static, Agent>,
        Restored,
        Options,
        Replay,
    ),
    AcpError,
> {
    let request = ForkSessionRequest::new(source.to_string(), folder)
        .cursor_id(
            cursor.map(|cursor| agent_client_protocol::v1::schema::CursorId::from(cursor.as_str())),
        )
        .mcp_servers(servers.to_vec())
        .system_prompt(prompt.cloned())
        .meta(meta.cloned());
    let forked = cx
        .send_request(request)
        .block_task()
        .await
        .map_err(AcpError::Fork)?;
    let options = Options::new(forked.modes.as_ref(), forked.config_options.as_deref());
    let request = LoadSessionRequest::new(forked.session_id, folder)
        .mcp_servers(servers.to_vec())
        .system_prompt(prompt.cloned())
        .meta(meta.cloned());
    match cx
        .load_session_from(request)
        .block_task()
        .start_session()
        .await
    {
        Ok(SessionSetup {
            mut session,
            response,
            ..
        }) => {
            let replay = harvest(&mut session);
            let options = if options.list.is_empty() {
                Options::new(response.modes.as_ref(), response.config_options.as_deref())
            } else {
                options
            };
            Ok((session, Restored::Forked, options, replay))
        }
        Err(error) => Err(AcpError::Fork(error)),
    }
}

// A fresh session for a thread with no conversation to load or fork.
async fn new_session(
    cx: &agent_client_protocol::v1::ConnectionTo<Agent>,
    folder: &PathBuf,
    servers: &[McpServer],
    prompt: Option<&agent_client_protocol::v1::schema::SystemPrompt>,
    meta: Option<&agent_client_protocol::v1::schema::Meta>,
) -> Result<
    (
        agent_client_protocol::v1::ActiveSession<'static, Agent>,
        Options,
    ),
    AcpError,
> {
    let request = NewSessionRequest::new(folder)
        .mcp_servers(servers.to_vec())
        .system_prompt(prompt.cloned())
        .meta(meta.cloned());
    let SessionSetup {
        session, response, ..
    } = cx
        .build_session_from(request)
        .block_task()
        .start_session()
        .await?;
    let options = Options::new(response.modes.as_ref(), response.config_options.as_deref());
    Ok((session, options))
}

// Loads a stored or forked session and harvests its replay for cursor alignment.
async fn attach(
    cx: &agent_client_protocol::v1::ConnectionTo<Agent>,
    request: LoadSessionRequest,
) -> Result<
    (
        agent_client_protocol::v1::ActiveSession<'static, Agent>,
        Options,
        Replay,
    ),
    AcpError,
> {
    let SessionSetup {
        mut session,
        response,
        ..
    } = cx
        .load_session_from(request)
        .block_task()
        .start_session()
        .await?;
    let options = Options::new(response.modes.as_ref(), response.config_options.as_deref());
    let replay = harvest(&mut session);
    Ok((session, options, replay))
}

async fn talk(
    cx: agent_client_protocol::v1::ConnectionTo<Agent>,
    folder: PathBuf,
    session: Session,
    events: &async_channel::Sender<AcpEvent>,
    commands: async_channel::Receiver<AcpCommand>,
    executor: &BackgroundExecutor,
) -> Result<(), AcpError> {
    let handshake = open_session(&cx, folder.clone(), session);
    let setup =
        match futures::future::select(Box::pin(handshake), Box::pin(executor.timer(STARTUP))).await
        {
            futures::future::Either::Left((result, _)) => result?,
            futures::future::Either::Right(_) => return Err(AcpError::Handshake(STARTUP)),
        };
    let (mut session, restored, options, support, replay) = setup;
    let id = session.session_id().to_string();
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
fn harvest(session: &mut ActiveSession<'_, Agent>) -> Replay {
    use futures::FutureExt as _;
    // The SDK queues every replay update before it resolves the load response, so this sees them all.
    let mut replay = Replay::default();
    while let Some(Ok(message)) = session.read_update().now_or_never() {
        let SessionMessage::Message(dispatch) = message else {
            continue;
        };
        let Ok(Ok(notification)) = dispatch
            .into_raw()
            .into_notification::<SessionNotification>()
        else {
            continue;
        };
        if let Some(chunk) = map::user_message(&notification.update) {
            match replay.messages.last_mut() {
                Some((last_id, text)) if last_id.is_some() && *last_id == chunk.message_id => {
                    text.push_str(&chunk.text);
                }
                _ => replay.messages.push((chunk.message_id, chunk.text)),
            }
        } else if let Some(map::Update::Cursor(cursor)) = map::read(&notification.update) {
            replay.cursors.push(cursor);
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
    session: &mut agent_client_protocol::v1::ActiveSession<'_, Agent>,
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
            Step::Update(Ok(message)) => {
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
                session.connection().send_notification_to(
                    Agent,
                    CancelNotification::new(session.session_id().clone()),
                )?;
                asking.cancel();
            }
            Step::Command(AcpCommand::SetOption { option, value }) => {
                choose(session, events, &mut options, option, value).await;
            }
            // The update stream closes when the agent's output ends, and the commands when the
            // thread does. Either way the connection is over, not failed: the exit and the tail
            // say how it ended.
            Step::Update(Err(_)) | Step::Closed => return Ok(()),
        }
    }
}

enum Step {
    Update(Result<Box<SessionMessage>, agent_client_protocol::Error>),
    Command(AcpCommand),
    Answer(Result<crate::workspace::Reply, async_channel::RecvError>),
    Closed,
}

async fn heard(
    message: SessionMessage,
    events: &async_channel::Sender<AcpEvent>,
    unread: &mut Unread,
    repeats: &mut Repeats,
    asking: &mut Asking,
    options: &mut Options,
    commands: &mut Option<Vec<ThreadCommand>>,
) {
    match message {
        SessionMessage::PromptResponse(response) => {
            let (outcome, error) = match response {
                Ok(response) => map::outcome(response.stop_reason),
                Err(error) => (TurnOutcome::Failed, Some(error.to_string())),
            };
            send(events, AcpEvent::TurnDone { outcome, error }).await;
        }
        SessionMessage::Message(dispatch) => {
            answer(
                dispatch.into_raw(),
                events,
                unread,
                repeats,
                asking,
                options,
                commands,
            )
            .await;
        }
        // A kind this build does not name, logged once rather than on every chunk.
        _ => unread.once("another kind of message", || {
            "the agent sent something kagan does not read yet".to_owned()
        }),
    }
}

fn emit_commands(last: Option<&[ThreadCommand]>, next: &[ThreadCommand]) -> bool {
    last.is_none_or(|last| last != next)
}

async fn answer(
    dispatch: Dispatch,
    events: &async_channel::Sender<AcpEvent>,
    unread: &mut Unread,
    repeats: &mut Repeats,
    asking: &mut Asking,
    options: &mut Options,
    commands: &mut Option<Vec<ThreadCommand>>,
) {
    let dispatch = match dispatch.into_notification::<SessionNotification>() {
        Ok(Ok(notification)) => {
            match map::read(&notification.update) {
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
            }
            return;
        }
        Ok(Err(dispatch)) => dispatch,
        Err(_) => {
            eprintln!("kg: the agent sent a message kagan could not read");
            return;
        }
    };
    match dispatch.into_request::<RequestPermissionRequest>() {
        Ok(Ok((request, responder))) => {
            asking.ask(request, responder, events).await;
        }
        // The protocol answers a request kagan drops with an error, so its caller never waits; the
        // log says which one, once, so a dialect kagan does not know is visible.
        Ok(Err(dropped)) => {
            let method = dropped.method();
            unread.once(method, || {
                format!("the agent asked for {method}, which kagan does not serve yet")
            });
        }
        Err(_) => eprintln!("kg: the agent sent a request kagan could not read"),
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
