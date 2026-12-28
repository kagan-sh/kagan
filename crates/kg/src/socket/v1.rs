use std::{io, sync::Arc};

use kg_domain::{Op, OpError, OpResult};
use kg_protocol::{
    AnswerTarget, ApprovalReceipt, ClientFrame, ClientHello, ClientRole, DeviceScope, FrameReader,
    FrameResult, HostFrame, MAX_FRAME_BYTES, MAX_PREAUTH_FRAME_BYTES, PROTOCOL_VERSION,
    decode_line,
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
pub(crate) use transport::Transport;
use transport::{Incoming, NoiseInfo, Outgoing, spawn_blocking};

const MAX_TOPICS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exposure {
    Local,
    Loopback,
    Remote,
}

struct Access {
    can_answer: bool,
    can_pair: bool,
    can_confirm_pair: bool,
    peer: SessionPeer,
}

pub(crate) async fn accept(
    mut transport: Transport,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
    exposure: Exposure,
) -> io::Result<()> {
    let mut frames = FrameReader::new(MAX_PREAUTH_FRAME_BYTES);
    let deadline = tokio::time::Instant::now() + super::HANDSHAKE_TIMEOUT;
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the client hello deadline expired",
            ));
        }
        let line = match tokio::time::timeout(remaining, transport.incoming.read_line(&mut frames))
            .await
        {
            Err(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the client hello deadline expired",
                ));
            }
            Ok(Ok(line)) => line,
            Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData => {
                let _ = refuse(&mut transport.outgoing, error.to_string()).await;
                return Ok(());
            }
            Ok(Err(error)) => return Err(error),
        };
        let Some(line) = line else {
            return Ok(());
        };
        if let Ok(hello) = decode_line::<ClientHello>(&line) {
            return serve(transport, &hello, host, auth, exposure).await;
        }
        let frame = match decode_line::<ClientFrame>(&line) {
            Ok(frame) => frame,
            Err(error) => return refuse(&mut transport.outgoing, error.to_string()).await,
        };
        match frame {
            ClientFrame::Ping { seq } => {
                transport
                    .outgoing
                    .write_frame(&HostFrame::Pong { seq })
                    .await?;
            }
            ClientFrame::PairRedeem {
                id,
                ticket,
                device_id,
                label,
                signature,
            } => {
                handle_pair_redeem(
                    &mut transport.outgoing,
                    transport.noise.as_ref(),
                    auth,
                    PairRedeem {
                        id,
                        ticket: &ticket,
                        device_id: &device_id,
                        label: &label,
                        signature: &signature,
                    },
                )
                .await?;
            }
            _ => {
                return refuse(&mut transport.outgoing, "expected a client hello".into()).await;
            }
        }
    }
}

async fn serve(
    transport: Transport,
    hello: &ClientHello,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
    exposure: Exposure,
) -> io::Result<()> {
    let Transport {
        incoming,
        mut outgoing,
        noise,
    } = transport;
    if hello.protocol != PROTOCOL_VERSION {
        return refuse(
            &mut outgoing,
            format!(
                "unsupported protocol {}; this host speaks {PROTOCOL_VERSION}",
                hello.protocol
            ),
        )
        .await;
    }
    let Some(access) = authorize(&mut outgoing, noise, hello, auth, exposure).await? else {
        return Ok(());
    };
    let subscriber = Arc::clone(host);
    let (events, preferences, hello_frame) = spawn_blocking(move || {
        let events = subscriber.subscribe().map_err(|error| error.to_string())?;
        let preferences = subscriber.subscribe_preferences();
        let hello = subscriber.hello();
        Ok::<_, String>((events, preferences, hello))
    })
    .await
    .map_err(io::Error::other)?;
    outgoing.write_frame(&hello_frame).await?;
    let mut frames = FrameReader::new(MAX_FRAME_BYTES);
    let (session, event_stopped) = Session::open(
        outgoing,
        SessionOptions {
            can_answer: access.can_answer,
            can_pair: access.can_pair,
            can_confirm_pair: access.can_confirm_pair,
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
    let result = read_frames(
        &session,
        incoming,
        &mut frames,
        host,
        auth,
        session.subscribe_cancel(),
    )
    .await;
    session.disconnect();
    result
}

struct PairRedeem<'a> {
    id: u64,
    ticket: &'a str,
    device_id: &'a str,
    label: &'a str,
    signature: &'a str,
}

async fn handle_pair_redeem(
    outgoing: &mut Outgoing,
    noise: Option<&NoiseInfo>,
    auth: Option<&Arc<HostAuth>>,
    redeem: PairRedeem<'_>,
) -> io::Result<()> {
    let noise = noise.copied();
    let auth = auth.cloned();
    let id = redeem.id;
    let ticket = redeem.ticket.to_owned();
    let device_id = redeem.device_id.to_owned();
    let label = redeem.label.to_owned();
    let signature = redeem.signature.to_owned();
    let result = spawn_blocking(move || {
        redeem_result(noise, auth, id, &ticket, &device_id, &label, &signature)
    })
    .await;
    let frame = match result {
        Ok(frame) => frame,
        Err(message) => HostFrame::Reply {
            id,
            result: FrameResult::Err(OpError::Invalid(message)),
        },
    };
    outgoing.write_frame(&frame).await
}

fn redeem_result(
    noise: Option<NoiseInfo>,
    auth: Option<Arc<HostAuth>>,
    id: u64,
    ticket: &str,
    device_id: &str,
    label: &str,
    signature: &str,
) -> Result<HostFrame, String> {
    let Some(auth) = auth else {
        return Err("pairing is not available on this host".into());
    };
    let Some(noise) = noise else {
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

async fn authorize(
    outgoing: &mut Outgoing,
    noise: Option<NoiseInfo>,
    hello: &ClientHello,
    auth: Option<&Arc<HostAuth>>,
    exposure: Exposure,
) -> io::Result<Option<Access>> {
    let Some(auth) = auth else {
        return authorize_without_auth(outgoing, hello, exposure).await;
    };
    let by_noise = match noise
        .filter(|info| info.ik)
        .and_then(|info| info.remote_static)
    {
        Some(key) => {
            let auth = Arc::clone(auth);
            spawn_blocking(move || auth.paired_device_for_x25519(&key)).await
        }
        None => None,
    };
    let handshake_hash = noise.map(|info| info.handshake_hash);
    if exposure == Exposure::Remote && (noise.is_none_or(|info| !info.ik) || by_noise.is_none()) {
        refuse(
            outgoing,
            "non-loopback sessions require noise ik with a paired device".into(),
        )
        .await?;
        return Ok(None);
    }
    match hello.role {
        ClientRole::Cli => {
            if exposure == Exposure::Remote {
                return Ok(Some(Access {
                    can_answer: false,
                    can_pair: by_noise
                        .as_ref()
                        .is_some_and(|device| device.scope != DeviceScope::Viewer),
                    can_confirm_pair: false,
                    peer: peer_from(by_noise.as_ref(), handshake_hash),
                }));
            }
            let local = noise.is_none();
            let token_auth = Arc::clone(auth);
            let token = hello.token.clone();
            let token_ok = spawn_blocking(move || {
                token_auth
                    .host_token()
                    .map(|host_token| host_token.matches(token.as_deref()))
            })
            .await?;
            if !local && by_noise.is_none() && !token_ok {
                refuse(outgoing, "invalid host token".into()).await?;
                return Ok(None);
            }
            let can_pair = token_ok
                || by_noise
                    .as_ref()
                    .is_some_and(|device| device.scope != DeviceScope::Viewer);
            Ok(Some(Access {
                can_answer: false,
                can_pair,
                can_confirm_pair: false,
                peer: peer_from(by_noise.as_ref(), handshake_hash),
            }))
        }
        ClientRole::Ui => {
            authorize_ui(
                outgoing,
                auth,
                hello,
                noise,
                by_noise.as_ref(),
                handshake_hash,
                exposure,
            )
            .await
        }
    }
}

async fn authorize_ui(
    outgoing: &mut Outgoing,
    auth: &Arc<HostAuth>,
    hello: &ClientHello,
    noise: Option<NoiseInfo>,
    by_noise: Option<&super::pairing::PairedDevice>,
    handshake_hash: Option<[u8; 32]>,
    exposure: Exposure,
) -> io::Result<Option<Access>> {
    if exposure == Exposure::Remote && noise.is_none_or(|info| !info.ik) {
        refuse(
            outgoing,
            "non-loopback sessions require noise ik with a paired device".into(),
        )
        .await?;
        return Ok(None);
    }
    let token = hello.token.as_deref().unwrap_or_default();
    let local = noise.is_none();
    let paired = if local {
        let auth = Arc::clone(auth);
        let token = token.to_owned();
        spawn_blocking(move || auth.paired_device_for_token(&token)).await
    } else {
        by_noise.cloned()
    };
    if paired.is_none() {
        refuse(
            outgoing,
            format!("the ui role requires a local ui nonce or a paired device key; {WINDOW_ONLY}"),
        )
        .await?;
        return Ok(None);
    }
    let allowed = paired
        .as_ref()
        .is_none_or(|device| device.scope != DeviceScope::Viewer);
    Ok(Some(Access {
        can_answer: allowed,
        can_pair: allowed,
        can_confirm_pair: allowed,
        peer: peer_from(paired.as_ref(), handshake_hash),
    }))
}

async fn authorize_without_auth(
    outgoing: &mut Outgoing,
    hello: &ClientHello,
    exposure: Exposure,
) -> io::Result<Option<Access>> {
    match hello.role {
        ClientRole::Cli if exposure != Exposure::Remote => Ok(Some(Access {
            can_answer: false,
            can_pair: false,
            can_confirm_pair: false,
            peer: SessionPeer::default(),
        })),
        ClientRole::Cli => {
            refuse(
                outgoing,
                "non-loopback sessions require noise ik with a paired device".into(),
            )
            .await?;
            Ok(None)
        }
        ClientRole::Ui => {
            refuse(
                outgoing,
                format!("the ui role requires auth; {WINDOW_ONLY}"),
            )
            .await?;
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

async fn read_frames(
    session: &Arc<Session>,
    mut incoming: Incoming,
    frames: &mut FrameReader,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
    mut cancel: tokio::sync::watch::Receiver<bool>,
) -> io::Result<()> {
    loop {
        if session.is_closed() {
            return Ok(());
        }
        let line = tokio::select! {
            biased;
            changed = cancel.changed() => {
                if changed.is_err() || *cancel.borrow() {
                    return Ok(());
                }
                continue;
            }
            line = incoming.read_line(frames) => line?,
        };
        let Some(line) = line else {
            return Ok(());
        };
        let frame = decode_line::<ClientFrame>(&line)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        if session.is_closed() {
            return Ok(());
        }
        handle_frame(session, host, auth, frame).await;
    }
}

async fn handle_frame(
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
                check_receipt(session, auth, receipt.as_ref(), interaction_id, &option_id).await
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
                check_receipt(session, auth, receipt.as_ref(), &interaction_id, option_id).await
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
        frame => control_frame(session, host, frame).await,
    }
}

async fn check_receipt(
    session: &Session,
    auth: Option<&Arc<HostAuth>>,
    receipt: Option<&ApprovalReceipt>,
    interaction_id: &str,
    option_id: &str,
) -> Result<(), OpError> {
    let peer = session.peer().clone();
    let auth = auth.cloned();
    let receipt = receipt.cloned();
    let interaction_id = interaction_id.to_owned();
    let option_id = option_id.to_owned();
    spawn_blocking(move || {
        verify_receipt(
            &peer,
            auth.as_ref(),
            receipt.as_ref(),
            &interaction_id,
            &option_id,
        )
    })
    .await
}

fn verify_receipt(
    peer: &SessionPeer,
    auth: Option<&Arc<HostAuth>>,
    receipt: Option<&ApprovalReceipt>,
    interaction_id: &str,
    option_id: &str,
) -> Result<(), OpError> {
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

async fn control_frame(session: &Arc<Session>, host: &Arc<dyn Host>, frame: ClientFrame) {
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
                events::send_snapshot(session, host).await;
            }
        }
        ClientFrame::Unsubscribe { topics } => {
            let mut set = kg_process::lock(&session.topics);
            for topic in topics {
                set.remove(topic);
            }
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

async fn refuse(outgoing: &mut Outgoing, message: String) -> io::Result<()> {
    outgoing.write_frame(&OpError::Invalid(message)).await
}

#[cfg(test)]
mod tests;
