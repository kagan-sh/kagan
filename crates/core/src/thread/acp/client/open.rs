use std::path::PathBuf;

use futures::channel::mpsc;

use crate::runtime::Runtime;
use crate::thread::acp::active::Active;
use crate::thread::acp::adapter;
use crate::thread::acp::event::{AcpError, AcpEvent, Replay, Restored, SessionSupport};
use crate::thread::acp::guard;
use crate::thread::acp::link::AcpCommand;
use crate::thread::acp::link::FileSupport;
use crate::thread::acp::map;
use crate::thread::acp::option::Options;
use crate::thread::acp::proto::{Connection, RpcError, SessionEvent};
use crate::thread::acp::start::{Opening, Session};
use crate::thread::acp::startup::{self, Stop, Timing};
use crate::thread::acp::transport::Progress;
use crate::thread::acp::wire::{
    ClientCapabilities, ClientSessionCapabilities, ForkSessionRequest, ForkSessionResponse,
    InitializeRequest, InitializeResponse, LoadSessionRequest, LoadSessionResponse, McpServerStdio,
    Meta, NewSessionRequest, NewSessionResponse, ProtocolVersion, SessionCursorsCapabilities,
    SessionUpdate, SystemPrompt,
};
use crate::thread::program::AdapterRun;

use super::serve::serve;

pub(super) struct Wiring<'a> {
    pub(super) folder: PathBuf,
    pub(super) session: Session,
    pub(super) adapter: Option<AdapterRun>,
    pub(super) events: &'a async_channel::Sender<AcpEvent>,
    pub(super) commands: async_channel::Receiver<AcpCommand>,
    pub(super) runtime: &'a Runtime,
    pub(super) progress: Progress,
    pub(super) cli: PathBuf,
}

struct Handshake {
    files: FileSupport,
    forks: bool,
    load_session: bool,
    prompt_advertised: bool,
}

async fn handshake(connection: &Connection, progress: &Progress) -> Result<Handshake, AcpError> {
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
    progress.bump();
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
    progress: &Progress,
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
    } = handshake(connection, progress).await?;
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
                session_id: &session_id,
                cwd: &open.folder,
                mcp_servers: &open.servers,
                system_prompt: open.prompt.as_ref(),
                meta: open.meta.as_ref(),
            };
            match connection
                .request::<LoadSessionResponse>("session/load", request)
                .await
            {
                Ok(response) => {
                    let options = Options::new(response.modes, response.config_options);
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
    progress.bump();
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
    let source = source.to_string();
    let request = ForkSessionRequest {
        session_id: &source,
        cursor_id: cursor.as_ref().map(kg_domain::Cursor::as_str),
        cwd: &open.folder,
        mcp_servers: &open.servers,
        system_prompt: open.prompt.as_ref(),
        meta: open.meta.as_ref(),
    };
    let forked: ForkSessionResponse = connection
        .request("session/fork", request)
        .await
        .map_err(AcpError::Fork)?;
    let options = Options::new(forked.modes, forked.config_options);
    match attach(connection, events, open, forked.session_id).await {
        Ok((session, load, replay)) => {
            let options = if options.is_native_empty() {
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
        cwd: &open.folder,
        mcp_servers: &open.servers,
        system_prompt: open.prompt.as_ref(),
        meta: open.meta.as_ref(),
    };
    let response: NewSessionResponse = connection.request("session/new", request).await?;
    let options = Options::new(response.modes, response.config_options);
    let session = Active::new(response.session_id, connection, events);
    Ok((session, options))
}

// Loads a stored or forked session and harvests its replay for cursor alignment.
async fn attach<'a>(
    connection: &'a Connection,
    events: &'a mut mpsc::UnboundedReceiver<SessionEvent>,
    open: &OpenContext,
    session_id: String,
) -> Result<(Active<'a>, Options, Replay), RpcError> {
    let request = LoadSessionRequest {
        session_id: &session_id,
        cwd: &open.folder,
        mcp_servers: &open.servers,
        system_prompt: open.prompt.as_ref(),
        meta: open.meta.as_ref(),
    };
    let response: LoadSessionResponse = connection.request("session/load", request).await?;
    let options = Options::new(response.modes, response.config_options);
    let mut session = Active::new(session_id, connection, events);
    let replay = harvest(&mut session);
    Ok((session, options, replay))
}

pub(super) async fn talk(
    connection: Connection,
    mut session_events: mpsc::UnboundedReceiver<SessionEvent>,
    wiring: Wiring<'_>,
) -> Result<(), AcpError> {
    let Wiring {
        folder,
        session,
        adapter,
        events,
        commands,
        runtime,
        progress,
        cli,
    } = wiring;
    let work_progress = progress.clone();
    let handshake = open_session(
        &connection,
        &mut session_events,
        folder,
        session,
        &work_progress,
    );
    let timing = Timing::from_env();
    let setup = match startup::watch(handshake, progress, events, runtime, timing).await {
        Ok(setup) => setup,
        Err(Stop::Failed(error)) => {
            if let Some(adapter) = &adapter {
                adapter::failed(adapter);
            }
            return Err(error);
        }
        Err(Stop::Timeout(timeout)) => {
            if let Some(adapter) = &adapter {
                adapter::failed(adapter);
            }
            return Err(AcpError::Handshake(timeout));
        }
    };
    if let Some(adapter) = &adapter {
        adapter::succeeded(adapter);
    }
    let (mut session, restored, options, support, replay) = setup;
    let id = session.session_id().to_owned();
    if events
        .send(AcpEvent::Session {
            id,
            restored,
            options: options.list.clone(),
            support,
            replay,
            pinned: Vec::new(),
        })
        .await
        .is_err()
    {
        return Err(AcpError::Ended);
    }
    serve(&mut session, &commands, events, options, cli).await
}

// The replay is the conversation kagan already stores; only its person's messages and cursors
// are kept, to align the replay with the thread's log. Everything else is dropped, as today.
fn harvest(session: &mut Active<'_>) -> Replay {
    // The connection queues every replay update before it resolves the load response, so this sees them all.
    let mut replay = Replay::default();
    while let Ok(event) = session.events.try_recv() {
        match event {
            SessionEvent::Notification(notification) => match notification.update {
                SessionUpdate::UserMessageChunk(content) => {
                    let Some(chunk) = map::chunk(content) else {
                        continue;
                    };
                    match replay.messages.last_mut() {
                        Some((last_id, text))
                            if last_id.is_some() && *last_id == chunk.message_id =>
                        {
                            text.push_str(&chunk.text);
                        }
                        _ => replay.messages.push((chunk.message_id, chunk.text)),
                    }
                }
                update => {
                    if let Some(map::Update::Cursor(cursor)) = map::read(update) {
                        replay.cursors.push(cursor);
                    }
                }
            },
            SessionEvent::Request(_, responder)
            | SessionEvent::UnknownRequest { responder, .. } => {
                let _ = responder.respond_error(RpcError::method_not_found());
            }
            SessionEvent::PromptResponse(_) => {}
        }
    }
    replay
}
