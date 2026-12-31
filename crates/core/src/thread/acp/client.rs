use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use futures::channel::mpsc;
use kg_terminal::Exit;

use crate::runtime::Runtime;

use super::event::{AcpError, AcpEvent};
use super::link::AcpCommand;
use super::proto::{self};
use super::start::Launch;
use super::transport::{
    Progress, Transport, carry, exit_status, join, pump, send, spawn, tail_text,
};

use open::Wiring;

#[cfg(test)]
#[path = "client_test.rs"]
mod tests;

pub(super) async fn run(
    launch: Launch,
    runtime: Runtime,
    events: async_channel::Sender<AcpEvent>,
    commands: async_channel::Receiver<AcpCommand>,
) {
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    let progress = Progress::new();
    let started = spawn(&launch).and_then(|mut process| {
        let transport = carry(&mut process, &tail, &progress)?;
        Ok((process, transport))
    });
    let (mut process, transport) = match started {
        Ok(started) => started,
        Err(error) => {
            ended(&events, error).await;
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
            events: &events,
            commands,
            runtime: &runtime,
            progress,
            cli: launch.cli,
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

async fn ended(events: &async_channel::Sender<AcpEvent>, error: impl ToString) {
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
    inbound: mpsc::Receiver<proto::Message>,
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

mod open {
    use std::path::PathBuf;

    use futures::channel::mpsc;

    use crate::runtime::Runtime;
    use crate::thread::acp::active::Active;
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
        InitializeRequest, InitializeResponse, LoadSessionRequest, LoadSessionResponse,
        McpServerStdio, Meta, NewSessionRequest, NewSessionResponse, ProtocolVersion,
        SessionCursorsCapabilities, SessionUpdate, SystemPrompt,
    };

    use super::serve::serve;

    pub(super) struct Wiring<'a> {
        pub(super) folder: PathBuf,
        pub(super) session: Session,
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

    async fn handshake(
        connection: &Connection,
        progress: &Progress,
    ) -> Result<Handshake, AcpError> {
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
            pinned: _,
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
            events,
            commands,
            runtime,
            progress,
            cli,
        } = wiring;
        let work_progress = progress.clone();
        let pinned = session.pinned.clone();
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
            Err(Stop::Failed(error)) => return Err(error),
            Err(Stop::Timeout(timeout)) => return Err(AcpError::Handshake(timeout)),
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
                pinned,
            })
            .await
            .is_err()
        {
            return Err(AcpError::Ended);
        }
        serve(&mut session, &commands, events, options, cli).await
    }

    fn harvest(session: &mut Active<'_>) -> Replay {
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
}

mod serve {
    use std::path::PathBuf;

    use kg_domain::{EventKind, ThreadCommand, TurnOutcome};

    use crate::thread::acp::active::Active;
    use crate::thread::acp::event::{AcpError, AcpEvent};
    use crate::thread::acp::link::AcpCommand;
    use crate::thread::acp::map;
    use crate::thread::acp::option::{Options, choose};
    use crate::thread::acp::permission::Asking;
    use crate::thread::acp::proto::{RpcError, SessionEvent};
    use crate::thread::acp::seen::{Repeats, Unread};
    use crate::thread::acp::transport::send;

    #[cfg(test)]
    #[path = "serve_test.rs"]
    mod tests;

    pub(super) async fn serve(
        session: &mut Active<'_>,
        commands: &async_channel::Receiver<AcpCommand>,
        events: &async_channel::Sender<AcpEvent>,
        mut options: Options,
        cli: PathBuf,
    ) -> Result<(), AcpError> {
        use futures::FutureExt as _;

        let mut unread = Unread::default();
        let mut repeats = Repeats::default();
        let mut asking = Asking::with_cli(cli);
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
                    choose(session, events, &mut options, &mut asking, option, value).await;
                }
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
                repeats.clear();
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
            SessionEvent::Notification(notification) => {
                let name = notification.update.kind();
                match map::read(notification.update) {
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
                        if options.changed(update) {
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
                        unread.once(&name, || {
                            format!("the agent sent {name}, which kagan does not draw yet")
                        });
                    }
                }
            }
            SessionEvent::Request(request, responder) => {
                asking.ask(request, responder, events).await;
            }
            SessionEvent::UnknownRequest { method, responder } => {
                unread.once(&method, || {
                    format!("the agent asked for {method}, which kagan does not serve yet")
                });
                let _ = responder.respond_error(RpcError::method_not_found());
            }
            SessionEvent::PromptResponse(_) => {}
        }
    }
}
