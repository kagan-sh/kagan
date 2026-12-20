use std::path::PathBuf;
use std::time::Duration;

use futures::channel::mpsc;
use gpui::BackgroundExecutor;

use super::super::guard;
use super::super::map;
use super::super::option::Options;
use super::super::proto::{Connection, RpcError, SessionEvent};
use super::super::wire::{
    ClientCapabilities, ClientSessionCapabilities, ForkSessionRequest, ForkSessionResponse,
    InitializeRequest, InitializeResponse, LoadSessionRequest, LoadSessionResponse, McpServerStdio,
    Meta, NewSessionRequest, NewSessionResponse, ProtocolVersion, SessionCursorsCapabilities,
    SystemPrompt,
};
use super::serve::serve;
use super::{
    AcpCommand, AcpError, AcpEvent, Active, FileSupport, Opening, Replay, Restored, Session,
    SessionSupport,
};

const STARTUP: Duration = Duration::from_secs(30);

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

pub(super) async fn talk(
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
            pinned: Vec::new(),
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
