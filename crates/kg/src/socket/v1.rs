use std::{
    collections::BTreeMap,
    io::{self, BufReader},
    net::TcpStream,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use async_channel::Receiver;
use kg_core::{CoreEventSubscription, PreferenceSubscription, WorkspaceEvent, WorkspaceSnapshot};
use kg_domain::{
    Op, OpError, OpResult, PendingInteraction, PendingInteractionId, ProjectId, ThreadId,
};
use kg_protocol::{
    AnswerTarget, ClientFrame, ClientHello, ClientRole, FrameResult, GridSnapshot, HostFrame,
    NotificationEvent, PROTOCOL_VERSION, ServerHello, decode_line, read_frame_line,
    write_frame_line,
};
use serde_json::{Value, json};

mod auth;
mod events;
mod session;
pub(crate) mod transport;
mod wire;
pub(crate) use auth::HostAuth;
use events::spawn_events;
use session::{Session, spawn_job};
pub(crate) use transport::Conn;

const MAX_TOPICS: usize = 1024;
const WINDOW_ONLY: &str =
    "person approvals are answered only in the kagan window, never over a socket";

#[derive(Clone, Debug)]
pub(crate) struct HostSnapshot {
    pub(crate) workspace: Arc<WorkspaceSnapshot>,
    pub(crate) pending: Vec<PendingInteraction>,
}

#[derive(Clone, Debug)]
pub(crate) struct EventSnapshot {
    pub(crate) workspace: Option<Arc<WorkspaceSnapshot>>,
    pub(crate) pending: Option<Vec<PendingInteraction>>,
}

pub(crate) trait Host: Send + Sync + 'static {
    fn hello(&self) -> ServerHello;
    fn snapshot(&self) -> Result<HostSnapshot, OpError>;
    fn snapshot_for(&self, workspace: bool, pending: bool) -> Result<EventSnapshot, OpError> {
        let snapshot = self.snapshot()?;
        Ok(EventSnapshot {
            workspace: workspace.then_some(snapshot.workspace),
            pending: pending.then_some(snapshot.pending),
        })
    }
    fn subscribe(&self) -> Result<CoreEventSubscription, OpError>;
    fn subscribe_preferences(&self) -> Option<PreferenceSubscription> {
        None
    }
    fn notification(&self, _event: &WorkspaceEvent) -> Result<Option<NotificationEvent>, OpError> {
        Ok(None)
    }
    fn dispatch(
        &self,
        op: Op,
        gone: &Receiver<()>,
        waiting: &mut dyn FnMut(&str),
    ) -> Result<OpResult, OpError>;
    fn grid(&self, thread_id: &ThreadId) -> Option<GridSnapshot>;
    fn grid_terminal(&self, thread_id: &ThreadId, _terminal: Option<u32>) -> Option<GridSnapshot> {
        self.grid(thread_id)
    }
    fn answer(
        &self,
        _thread_id: &ThreadId,
        _interaction_id: PendingInteractionId,
        _option_id: String,
        _fields: BTreeMap<String, Value>,
    ) -> Result<OpResult, OpError> {
        Err(OpError::Invalid(
            "person answers are not available on this host".into(),
        ))
    }
    fn answer_standalone(
        &self,
        _interaction_id: PendingInteractionId,
        _option_id: String,
    ) -> Result<OpResult, OpError> {
        Err(OpError::Invalid(
            "person answers are not available on this host".into(),
        ))
    }
    fn cancel_question(
        &self,
        _thread_id: &ThreadId,
        _interaction_id: PendingInteractionId,
    ) -> Result<OpResult, OpError> {
        Err(OpError::Invalid(
            "person answers are not available on this host".into(),
        ))
    }
    fn approve_setup(
        &self,
        _project_id: ProjectId,
        _hash: String,
        _run: bool,
    ) -> Result<OpResult, OpError> {
        Err(OpError::Invalid(
            "person answers are not available on this host".into(),
        ))
    }
}

pub(crate) fn serve(
    conn: Conn,
    mut reader: BufReader<Conn>,
    hello: &ClientHello,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
) -> io::Result<()> {
    if hello.protocol != PROTOCOL_VERSION {
        return refuse(
            &conn,
            format!(
                "unsupported protocol {}; this host speaks {PROTOCOL_VERSION}",
                hello.protocol
            ),
        );
    }
    let can_answer = match hello.role {
        ClientRole::Cli => {
            if let Some(auth) = auth
                && !auth.host_token()?.matches(hello.token.as_deref())
            {
                return refuse(&conn, "invalid host token".into());
            }
            false
        }
        ClientRole::Ui => {
            let token = hello.token.as_deref().unwrap_or_default();
            let authenticated = auth
                .as_ref()
                .is_some_and(|auth| auth.verify_local_ui(token) || auth.verify_paired(token));
            if !authenticated {
                return refuse(
                    &conn,
                    format!(
                        "the ui role requires a local ui nonce or a paired device token; {WINDOW_ONLY}"
                    ),
                );
            }
            true
        }
    };
    let events = host
        .subscribe()
        .map_err(|error| io::Error::other(error.to_string()))?;
    let preferences = host.subscribe_preferences();
    write_frame_line(&mut conn.clone(), &host.hello())?;
    let (session, event_stopped) = Session::open_with(conn, can_answer);
    spawn_events(
        Arc::clone(&session),
        Arc::clone(host),
        events,
        preferences,
        event_stopped,
    );
    let result = read_frames(&session, &mut reader, host, auth);
    session.disconnect();
    result
}

pub(crate) fn accept(
    conn: Conn,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
) -> io::Result<()> {
    let mut reader = BufReader::new(conn.clone());
    let line = match read_frame_line(&mut reader) {
        Ok(Some(line)) => line,
        Ok(None) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            return refuse(&conn, error.to_string());
        }
        Err(error) => return Err(error),
    };
    let hello = match decode_line::<ClientHello>(&line) {
        Ok(hello) => hello,
        Err(error) => return refuse(&conn, error.to_string()),
    };
    serve(conn, reader, &hello, host, auth)
}

pub(crate) fn accept_tcp(
    stream: TcpStream,
    host: &Arc<dyn Host>,
    auth: &Arc<HostAuth>,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    accept(Conn::tcp(stream), host, Some(auth))
}

fn read_frames(
    session: &Arc<Session>,
    reader: &mut BufReader<Conn>,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
) -> io::Result<()> {
    loop {
        if session.is_closed() {
            return Ok(());
        }
        let Some(line) = read_frame_line(reader)? else {
            return Ok(());
        };
        let frame = decode_line::<ClientFrame>(&line)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        let terminal = matches!(frame, ClientFrame::Grid { .. })
            .then(|| grid_terminal(&line))
            .flatten();
        if session.is_closed() {
            return Ok(());
        }
        handle_frame(session, host, auth, frame, terminal);
    }
}

fn grid_terminal(line: &str) -> Option<u32> {
    let value: Value = serde_json::from_str(line).ok()?;
    let terminal = value.get("payload")?.get("terminal")?.as_u64()?;
    u32::try_from(terminal).ok()
}

fn handle_frame(
    session: &Arc<Session>,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
    frame: ClientFrame,
    terminal: Option<u32>,
) {
    match frame {
        ClientFrame::Dispatch { id, op } => dispatch_job(session, host, id, *op),
        ClientFrame::Grid { id, thread_id } => {
            let host = Arc::clone(host);
            let started = spawn_job(session, move || HostFrame::Grid {
                id,
                grid: host.grid_terminal(&thread_id, terminal),
            });
            if !started {
                let _ = session.send(&HostFrame::Grid { id, grid: None });
            }
        }
        ClientFrame::PersonAnswer {
            id,
            target,
            option_id,
            fields,
        } => {
            if !allow_person(session, id) {
                return;
            }
            let host = Arc::clone(host);
            spawn_reply(session, id, move || match target {
                AnswerTarget::Thread {
                    thread_id,
                    interaction_id,
                } => host.answer(&thread_id, interaction_id, option_id, fields),
                AnswerTarget::Standalone { interaction_id } => {
                    host.answer_standalone(interaction_id, option_id)
                }
            });
        }
        ClientFrame::CancelQuestion {
            id,
            thread_id,
            interaction_id,
        } => {
            if !allow_person(session, id) {
                return;
            }
            let host = Arc::clone(host);
            spawn_reply(session, id, move || {
                host.cancel_question(&thread_id, interaction_id)
            });
        }
        ClientFrame::ApproveSetup {
            id,
            project_id,
            hash,
            run,
        } => {
            if !allow_person(session, id) {
                return;
            }
            let host = Arc::clone(host);
            spawn_reply(session, id, move || {
                host.approve_setup(project_id, hash, run)
            });
        }
        frame @ (ClientFrame::PairStart { .. }
        | ClientFrame::PairConfirm { .. }
        | ClientFrame::PairRevoke { .. }
        | ClientFrame::PairList { .. }) => pairing_frame(session, auth, frame),
        frame => control_frame(session, host, frame),
    }
}

fn allow_person(session: &Session, id: u64) -> bool {
    if session.can_answer() {
        return true;
    }
    let _ = session.send(&error_reply(id, OpError::Invalid(WINDOW_ONLY.into())));
    false
}

fn control_frame(session: &Arc<Session>, host: &Arc<dyn Host>, frame: ClientFrame) {
    match frame {
        ClientFrame::Subscribe { topics, .. } => {
            let non_empty = !topics.is_empty();
            let allowed = {
                let mut set = kg_process::lock(&session.topics);
                let mut allowed = true;
                for topic in topics {
                    set.insert(topic);
                    if set.total() > MAX_TOPICS {
                        allowed = false;
                        break;
                    }
                }
                allowed
            };
            if !allowed {
                session.disconnect();
                return;
            }
            if non_empty {
                events::send_snapshot(session, &**host);
            }
        }
        ClientFrame::Unsubscribe { topics } => {
            let mut set = kg_process::lock(&session.topics);
            for topic in topics {
                set.remove(topic);
            }
        }
        ClientFrame::UiDriverReply { .. } => {
            kg_process::log::error(format_args!("ui driver reply refused: {WINDOW_ONLY}"));
        }
        _ => {}
    }
}

fn pairing_frame(session: &Arc<Session>, auth: Option<&Arc<HostAuth>>, frame: ClientFrame) {
    match frame {
        ClientFrame::PairStart { id, label } => {
            pairing_job(session, auth, id, move |auth| {
                let challenge = auth.start_pairing(&label);
                Ok(json!({
                    "code": challenge.code,
                    "label": challenge.label,
                    "expires_at": millis(challenge.expires_at),
                }))
            });
        }
        ClientFrame::PairConfirm { id, code } => {
            pairing_job(session, auth, id, move |auth| {
                let (device, token) = auth.confirm_pairing(&code)?;
                Ok(json!({
                    "id": device.id.as_str(),
                    "label": device.label,
                    "token": token,
                    "created_at": millis(device.created_at),
                }))
            });
        }
        ClientFrame::PairRevoke { id, device_id } => {
            pairing_job(session, auth, id, move |auth| {
                Ok(json!({ "revoked": auth.revoke_pairing(&device_id)? }))
            });
        }
        ClientFrame::PairList { id } => {
            pairing_job(session, auth, id, move |auth| {
                let devices: Vec<Value> = auth
                    .paired_devices()
                    .into_iter()
                    .map(|device| {
                        json!({
                            "id": device.id.as_str(),
                            "label": device.label,
                            "created_at": millis(device.created_at),
                            "revoked_at": device.revoked_at.map(millis),
                        })
                    })
                    .collect();
                Ok(Value::Array(devices))
            });
        }
        _ => {}
    }
}

fn pairing_job(
    session: &Arc<Session>,
    auth: Option<&Arc<HostAuth>>,
    id: u64,
    job: impl FnOnce(&HostAuth) -> io::Result<Value> + Send + 'static,
) {
    if !allow_person(session, id) {
        return;
    }
    let Some(auth) = auth.cloned() else {
        let _ = session.send(&error_reply(
            id,
            OpError::Invalid("pairing is not available on this host".into()),
        ));
        return;
    };
    let started = spawn_job(session, move || HostFrame::Reply {
        id,
        result: FrameResult::from(
            job(&auth)
                .map(|value| Box::new(OpResult::Text(value.to_string())))
                .map_err(|error| OpError::Failed(error.to_string())),
        ),
    });
    if !started {
        let _ = session.send(&error_reply(
            id,
            OpError::Full("too many requests are in flight".into()),
        ));
    }
}

fn millis(time: SystemTime) -> u64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
        Err(_) => 0,
    }
}

fn dispatch_job(session: &Arc<Session>, host: &Arc<dyn Host>, id: u64, op: Op) {
    let host = Arc::clone(host);
    let gone = session.gone.clone();
    let waiting_session = Arc::clone(session);
    spawn_reply(session, id, move || {
        let mut waiting = |question: &str| {
            let _ = waiting_session.send(&HostFrame::Waiting {
                id,
                question: question.to_owned(),
            });
        };
        host.dispatch(op, &gone, &mut waiting)
    });
}

fn spawn_reply(
    session: &Arc<Session>,
    id: u64,
    job: impl FnOnce() -> Result<OpResult, OpError> + Send + 'static,
) {
    let started = spawn_job(session, move || HostFrame::Reply {
        id,
        result: FrameResult::from(job().map(Box::new)),
    });
    if !started {
        let _ = session.send(&error_reply(
            id,
            OpError::Full("too many requests are in flight".into()),
        ));
    }
}

fn error_reply(id: u64, error: OpError) -> HostFrame {
    HostFrame::Reply {
        id,
        result: FrameResult::Err(error),
    }
}

fn refuse(conn: &Conn, message: String) -> io::Result<()> {
    write_frame_line(&mut conn.clone(), &OpError::Invalid(message))
}

#[cfg(test)]
mod tests;
