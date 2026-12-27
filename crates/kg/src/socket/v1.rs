use std::{
    io::{self, BufReader},
    sync::Arc,
    time::Instant,
};

use kg_domain::{Op, OpError, OpResult};
use kg_protocol::{
    AnswerTarget, ApprovalReceipt, ClientFrame, ClientHello, ClientRole, DeviceScope, FrameReader,
    FrameResult, HostFrame, MAX_FRAME_BYTES, MAX_PREAUTH_FRAME_BYTES, PROTOCOL_VERSION,
    decode_line, write_frame_line,
};

mod auth;
mod events;
mod host;
mod pairing_frame;
mod replies;
mod session;
pub(crate) mod transport;
pub(crate) use auth::HostAuth;
use events::spawn_events;
pub(crate) use host::{EventSnapshot, Host, HostSnapshot};
use replies::{WINDOW_ONLY, allow_person, error_reply};
use session::{Session, SessionOptions, SessionPeer, spawn_job};
pub(crate) use transport::Conn;

const MAX_TOPICS: usize = 1024;

struct Access {
    can_answer: bool,
    can_pair: bool,
    peer: SessionPeer,
}

pub(crate) fn serve(
    conn: Conn,
    reader: BufReader<Conn>,
    hello: &ClientHello,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
) -> io::Result<()> {
    serve_with_reader(conn, reader, hello, host, auth)
}

pub(crate) fn accept(
    conn: Conn,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
) -> io::Result<()> {
    let mut reader = BufReader::new(conn.clone());
    let mut frames = FrameReader::new(MAX_PREAUTH_FRAME_BYTES);
    let deadline = Instant::now() + super::HANDSHAKE_TIMEOUT;
    let (done, waiting) = std::sync::mpsc::channel::<()>();
    let watchdog_conn = conn.clone();
    std::thread::spawn(move || {
        if matches!(
            waiting.recv_timeout(super::HANDSHAKE_TIMEOUT),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        ) {
            watchdog_conn.shutdown();
        }
    });
    loop {
        let Some(line) = read_preauth(&conn, &mut reader, &mut frames, deadline)? else {
            return Ok(());
        };
        if let Ok(hello) = decode_line::<ClientHello>(&line) {
            let _ = done.send(());
            return serve(conn, reader, &hello, host, auth);
        }
        let frame = match decode_line::<ClientFrame>(&line) {
            Ok(frame) => frame,
            Err(error) => return refuse(&conn, error.to_string()),
        };
        match frame {
            ClientFrame::Ping { seq } => {
                write_frame_line(&mut conn.clone(), &HostFrame::Pong { seq })?;
            }
            ClientFrame::PairRedeem {
                id,
                ticket,
                device_id,
                label,
                signature,
            } => {
                handle_pair_redeem(&conn, auth, id, &ticket, &device_id, &label, &signature)?;
            }
            _ => return refuse(&conn, "expected a client hello".into()),
        }
    }
}

fn serve_with_reader(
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
    let Some(access) = authorize(&conn, hello, auth)? else {
        return Ok(());
    };
    let events = host
        .subscribe()
        .map_err(|error| io::Error::other(error.to_string()))?;
    let preferences = host.subscribe_preferences();
    write_frame_line(&mut conn.clone(), &host.hello())?;
    conn.set_read_timeout(None);
    let mut frames = FrameReader::new(MAX_FRAME_BYTES);
    let (session, event_stopped) = Session::open(
        conn,
        SessionOptions {
            can_answer: access.can_answer,
            can_pair: access.can_pair,
            capabilities: hello.capabilities.clone(),
            peer: access.peer,
            active: auth.map(|auth| Arc::clone(auth.active_sessions())),
        },
    );
    spawn_events(
        Arc::clone(&session),
        Arc::clone(host),
        events,
        preferences,
        event_stopped,
    );
    let result = read_frames(&session, &mut reader, &mut frames, host, auth);
    session.disconnect();
    result
}

fn read_preauth(
    conn: &Conn,
    reader: &mut BufReader<Conn>,
    frames: &mut FrameReader,
    deadline: Instant,
) -> io::Result<Option<String>> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "the client hello deadline expired",
        ));
    }
    conn.set_read_timeout(Some(remaining));
    match frames.read_line(reader) {
        Ok(line) => Ok(line),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            let _ = refuse(conn, error.to_string());
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn handle_pair_redeem(
    conn: &Conn,
    auth: Option<&Arc<HostAuth>>,
    id: u64,
    ticket: &str,
    device_id: &str,
    label: &str,
    signature: &str,
) -> io::Result<()> {
    let frame = match redeem_result(conn, auth, id, ticket, device_id, label, signature) {
        Ok(frame) => frame,
        Err(message) => HostFrame::Reply {
            id,
            result: FrameResult::Err(OpError::Invalid(message)),
        },
    };
    write_frame_line(&mut conn.clone(), &frame)
}

fn redeem_result(
    conn: &Conn,
    auth: Option<&Arc<HostAuth>>,
    id: u64,
    ticket: &str,
    device_id: &str,
    label: &str,
    signature: &str,
) -> Result<HostFrame, String> {
    let Some(auth) = auth else {
        return Err("pairing is not available on this host".into());
    };
    let Some(noise) = conn.noise_info() else {
        return Err("pairing tickets are redeemed only over an encrypted connection".into());
    };
    let device = auth
        .redeem_pairing(ticket, device_id, label, &noise.handshake_hash, signature)
        .map_err(|error| error.to_string())?;
    Ok(HostFrame::PairRedeemed {
        id,
        host_id: auth.host_id().to_string(),
        device_id: device.id.to_string(),
        scope: device.scope,
    })
}

fn authorize(
    conn: &Conn,
    hello: &ClientHello,
    auth: Option<&Arc<HostAuth>>,
) -> io::Result<Option<Access>> {
    let Some(auth) = auth else {
        return authorize_without_auth(conn, hello);
    };
    let info = conn.noise_info();
    let by_noise = info
        .filter(|info| info.ik)
        .and_then(|info| info.remote_static)
        .and_then(|key| auth.paired_device_for_x25519(&key));
    let handshake_hash = info.map(|info| info.handshake_hash);
    match hello.role {
        ClientRole::Cli => {
            let local = info.is_none();
            let token_ok = auth.host_token()?.matches(hello.token.as_deref());
            if !local && by_noise.is_none() && !token_ok {
                refuse(conn, "invalid host token".into())?;
                return Ok(None);
            }
            let can_pair = local
                || token_ok
                || by_noise
                    .as_ref()
                    .is_some_and(|device| device.scope != DeviceScope::Viewer);
            Ok(Some(Access {
                can_answer: false,
                can_pair,
                peer: peer_from(by_noise.as_ref(), handshake_hash),
            }))
        }
        ClientRole::Ui => authorize_ui(conn, auth, hello, by_noise.as_ref(), handshake_hash),
    }
}

fn authorize_ui(
    conn: &Conn,
    auth: &HostAuth,
    hello: &ClientHello,
    by_noise: Option<&super::pairing::PairedDevice>,
    handshake_hash: Option<[u8; 32]>,
) -> io::Result<Option<Access>> {
    let token = hello.token.as_deref().unwrap_or_default();
    let local = conn.noise_info().is_none();
    let paired = if local {
        auth.paired_device_for_token(token)
    } else {
        by_noise.cloned()
    };
    let authenticated = if local {
        auth.verify_local_ui(token) || paired.is_some()
    } else {
        paired.is_some()
    };
    if !authenticated {
        refuse(
            conn,
            format!("the ui role requires a local ui nonce or a paired device key; {WINDOW_ONLY}"),
        )?;
        return Ok(None);
    }
    let allowed = paired
        .as_ref()
        .is_none_or(|device| device.scope != DeviceScope::Viewer);
    Ok(Some(Access {
        can_answer: allowed,
        can_pair: allowed,
        peer: peer_from(paired.as_ref(), handshake_hash),
    }))
}

fn authorize_without_auth(conn: &Conn, hello: &ClientHello) -> io::Result<Option<Access>> {
    match hello.role {
        ClientRole::Cli => Ok(Some(Access {
            can_answer: false,
            can_pair: false,
            peer: SessionPeer::default(),
        })),
        ClientRole::Ui => {
            refuse(conn, format!("the ui role requires auth; {WINDOW_ONLY}"))?;
            Ok(None)
        }
    }
}

fn peer_from(
    device: Option<&super::pairing::PairedDevice>,
    handshake_hash: Option<[u8; 32]>,
) -> SessionPeer {
    match device {
        Some(device) => SessionPeer {
            device_id: Some(device.id),
            pubkey: Some(device.pubkey),
            handshake_hash,
        },
        None => SessionPeer {
            device_id: None,
            pubkey: None,
            handshake_hash,
        },
    }
}

fn read_frames(
    session: &Arc<Session>,
    reader: &mut BufReader<Conn>,
    frames: &mut FrameReader,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
) -> io::Result<()> {
    loop {
        if session.is_closed() {
            return Ok(());
        }
        let Some(line) = frames.read_line(reader)? else {
            return Ok(());
        };
        let frame = decode_line::<ClientFrame>(&line)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        if session.is_closed() {
            return Ok(());
        }
        handle_frame(session, host, auth, frame);
    }
}

fn handle_frame(
    session: &Arc<Session>,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
    frame: ClientFrame,
) {
    match frame {
        ClientFrame::Dispatch { id, op } => dispatch_job(session, host, id, *op),
        ClientFrame::Grid {
            id,
            thread_id,
            terminal,
        } => {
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
            receipt,
        } => {
            if !allow_person(session, id) {
                return;
            }
            let interaction_id = match &target {
                AnswerTarget::Thread { interaction_id, .. }
                | AnswerTarget::Standalone { interaction_id } => interaction_id.0.as_str(),
            };
            if let Err(error) =
                check_receipt(session, auth, receipt.as_ref(), interaction_id, &option_id)
            {
                let _ = session.send(&error_reply(id, error));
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
            receipt,
        } => {
            if !allow_person(session, id) {
                return;
            }
            let interaction_id = format!("setup:{}:{hash}", project_id.0);
            let option_id = if run { "approve" } else { "decline" };
            if let Err(error) =
                check_receipt(session, auth, receipt.as_ref(), &interaction_id, option_id)
            {
                let _ = session.send(&error_reply(id, error));
                return;
            }
            let host = Arc::clone(host);
            spawn_reply(session, id, move || {
                host.approve_setup(project_id, hash, run)
            });
        }
        ClientFrame::Ping { seq } => {
            let _ = session.send(&HostFrame::Pong { seq });
        }
        ClientFrame::PairRedeem { id, .. } => {
            let _ = session.send(&error_reply(
                id,
                OpError::Invalid("pairing tickets are redeemed before hello".into()),
            ));
        }
        frame @ (ClientFrame::PairStart { .. }
        | ClientFrame::PairConfirm { .. }
        | ClientFrame::PairRevoke { .. }
        | ClientFrame::PairList { .. }) => pairing_frame(session, auth, frame),
        frame => control_frame(session, host, frame),
    }
}

fn check_receipt(
    session: &Session,
    auth: Option<&Arc<HostAuth>>,
    receipt: Option<&ApprovalReceipt>,
    interaction_id: &str,
    option_id: &str,
) -> Result<(), OpError> {
    let peer = session.peer();
    if peer.device_id.is_some() && peer.handshake_hash.is_some() && receipt.is_none() {
        return Err(OpError::Invalid(
            "a remote paired session requires an approval receipt".into(),
        ));
    }
    let Some(receipt) = receipt else {
        return Ok(());
    };
    let Some(device_id) = peer.device_id else {
        return Ok(());
    };
    let Some(pubkey) = peer.pubkey else {
        return Err(OpError::Invalid(
            "the paired session has no device key".into(),
        ));
    };
    let Some(auth) = auth else {
        return Err(OpError::Invalid("the host identity is unavailable".into()));
    };
    let Some(handshake_hash) = peer.handshake_hash else {
        return Err(OpError::Invalid(
            "an approval receipt requires an encrypted session".into(),
        ));
    };
    if receipt.device_id != device_id {
        return Err(OpError::Invalid(
            "the approval receipt belongs to another device".into(),
        ));
    }
    if receipt.interaction_id != interaction_id {
        return Err(OpError::Invalid(
            "the approval receipt belongs to another interaction".into(),
        ));
    }
    if receipt.option_id != option_id {
        return Err(OpError::Invalid(
            "the approval receipt belongs to another option".into(),
        ));
    }
    receipt
        .verify(&pubkey, &auth.host_id(), &handshake_hash)
        .map_err(|error| OpError::Invalid(format!("approval receipt rejected: {error}")))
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
    pairing_frame::run(session, auth, frame);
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

fn refuse(conn: &Conn, message: String) -> io::Result<()> {
    write_frame_line(&mut conn.clone(), &OpError::Invalid(message))
}

#[cfg(test)]
mod tests;
