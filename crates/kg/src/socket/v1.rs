use std::{collections::BTreeMap, future::Future, io, sync::Arc, time::Duration};

use kg_domain::{
    ApprovalDetail, InteractionOption, Op, OpError, OpResult, PendingInteractionId, ThreadId,
    WindowOp,
};
use kg_protocol::{
    AnswerTarget, ApprovalReceipt, ClientFrame, ClientHello, ClientRole, DeviceScope, FrameReader,
    FrameResult, HostEvent, HostFrame, MAX_FRAME_BYTES, MAX_PREAUTH_FRAME_BYTES, PROTOCOL_VERSION,
    Topic, decode_line, setup_interaction_id, setup_option_id, setup_prompt,
};
use serde_json::Value;
use tokio::sync::watch;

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
use session::{
    DeferredReplay, Permissions, ReplayEmit, Session, SessionOptions, SessionPeer, ThreadReplay,
    spawn_job,
};
pub(crate) use transport::Transport;
use transport::{Incoming, NoiseInfo, Outgoing, spawn_blocking, spawn_task};

use super::PreAuth;

const MAX_TOPICS: usize = 1024;

fn expired() -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        "the pre-auth handshake deadline expired",
    )
}

async fn bounded<T>(
    deadline: tokio::time::Instant,
    future: impl Future<Output = io::Result<T>>,
) -> io::Result<T> {
    match tokio::time::timeout_at(deadline, future).await {
        Ok(result) => result,
        Err(_) => Err(expired()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Exposure {
    Local,
    Loopback,
    Remote,
}

struct Access {
    permissions: Permissions,
    peer: SessionPeer,
    scope: Option<DeviceScope>,
}

pub(crate) struct Connection<'a> {
    pub(crate) host: &'a Arc<dyn Host>,
    pub(crate) auth: Option<&'a Arc<HostAuth>>,
    pub(crate) exposure: Exposure,
    pub(crate) deadline: tokio::time::Instant,
    pub(crate) stopped: Option<watch::Receiver<bool>>,
}

pub(crate) async fn accept(
    mut transport: Transport,
    connection: Connection<'_>,
    preauth: PreAuth,
) -> io::Result<()> {
    let Connection {
        host,
        auth,
        exposure,
        deadline,
        stopped,
    } = connection;
    let mut frames = FrameReader::new(MAX_PREAUTH_FRAME_BYTES);
    let line = match bounded(deadline, transport.incoming.read_line(&mut frames)).await {
        Ok(line) => line,
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            let _ = bounded(deadline, refuse(&mut transport.outgoing, error.to_string())).await;
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    let Some(line) = line else {
        return Ok(());
    };
    if let Ok(hello) = decode_line::<ClientHello>(&line) {
        return serve(
            transport,
            &hello,
            Connection {
                host,
                auth,
                exposure,
                deadline,
                stopped,
            },
            preauth,
        )
        .await;
    }
    let frame = match decode_line::<ClientFrame>(&line) {
        Ok(frame) => frame,
        Err(error) => {
            return bounded(deadline, refuse(&mut transport.outgoing, error.to_string())).await;
        }
    };
    match frame {
        ClientFrame::PairRedeem {
            id,
            ticket,
            device_id,
            label,
            signature,
        } => {
            bounded(
                deadline,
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
                ),
            )
            .await?;
            Ok(())
        }
        _ => {
            bounded(
                deadline,
                refuse(&mut transport.outgoing, "expected a client hello".into()),
            )
            .await
        }
    }
}

async fn serve(
    transport: Transport,
    hello: &ClientHello,
    connection: Connection<'_>,
    preauth: PreAuth,
) -> io::Result<()> {
    let Connection {
        host,
        auth,
        exposure,
        deadline,
        stopped,
    } = connection;
    let Transport {
        incoming,
        mut outgoing,
        noise,
    } = transport;
    if hello.protocol != PROTOCOL_VERSION {
        return bounded(
            deadline,
            refuse(
                &mut outgoing,
                format!(
                    "unsupported protocol {}; this host speaks {PROTOCOL_VERSION}",
                    hello.protocol
                ),
            ),
        )
        .await;
    }
    let Some(access) = bounded(
        deadline,
        authorize(&mut outgoing, noise, hello, auth, exposure),
    )
    .await?
    else {
        return Ok(());
    };
    let Some(session_place) = preauth.into_session() else {
        bounded(
            deadline,
            refuse(&mut outgoing, "too many active sessions".into()),
        )
        .await?;
        return Ok(());
    };
    let _session_place = session_place;
    let (events, _hello_frame) = bounded(deadline, async {
        let subscriber = Arc::clone(host);
        let scope = access.scope;
        let (events, hello_frame) = spawn_blocking(move || {
            let events = subscriber.subscribe().map_err(|error| error.to_string())?;
            let mut hello = subscriber.hello();
            hello.scope = scope;
            Ok::<_, String>((events, hello))
        })
        .await
        .map_err(io::Error::other)?;
        outgoing.write_frame(&hello_frame).await?;
        Ok::<_, io::Error>((events, hello_frame))
    })
    .await?;
    let mut frames = FrameReader::new(MAX_FRAME_BYTES);
    let device_id = access.peer.device_id;
    let (session, event_stopped) = Session::open(
        outgoing,
        SessionOptions {
            permissions: access.permissions,
            capabilities: hello.capabilities.clone(),
            peer: access.peer,
            active: auth.map(|auth| Arc::clone(auth.active_sessions())),
            host: Some(Arc::clone(host)),
        },
    );
    let active_auth = auth.cloned();
    let active = spawn_blocking(move || {
        stopped.as_ref().is_none_or(|stop| !*stop.borrow())
            && match (active_auth.as_ref(), device_id) {
                (Some(auth), Some(device_id)) => auth.is_device_active(&device_id),
                _ => true,
            }
    })
    .await;
    if !active {
        session.disconnect();
    }
    spawn_events(
        Arc::clone(&session),
        Arc::clone(host),
        events,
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

struct OwnedRedeem {
    id: u64,
    ticket: String,
    device_id: String,
    label: String,
    signature: String,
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
    let owned = OwnedRedeem {
        id,
        ticket: redeem.ticket.to_owned(),
        device_id: redeem.device_id.to_owned(),
        label: redeem.label.to_owned(),
        signature: redeem.signature.to_owned(),
    };
    let result = spawn_blocking(move || redeem_result(noise, auth, &owned)).await;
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
    redeem: &OwnedRedeem,
) -> Result<HostFrame, String> {
    let Some(auth) = auth else {
        return Err("pairing is not available on this host".into());
    };
    let Some(noise) = noise else {
        return Err("pairing tickets are redeemed only over an encrypted connection".into());
    };
    let parsed_id = redeem
        .device_id
        .parse::<kg_protocol::DeviceId>()
        .map_err(|_| "invalid paired device id".to_owned())?;
    let expected_x25519 = kg_protocol::VerifyingPubkey::from_bytes(*parsed_id.as_pubkey_bytes())
        .x25519_public_bytes()
        .map_err(|error| error.to_string())?;
    if noise.remote_static != Some(expected_x25519) {
        return Err("pairing device key does not match the encrypted channel".into());
    }
    let device = auth
        .redeem_pairing(
            &redeem.ticket,
            &redeem.device_id,
            &redeem.label,
            &noise.handshake_hash,
            &redeem.signature,
        )
        .map_err(|error| error.to_string())?;
    Ok(HostFrame::PairRedeemed {
        id: redeem.id,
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
    let by_noise = match noise.and_then(|info| info.remote_static) {
        Some(key) => {
            let auth = Arc::clone(auth);
            spawn_blocking(move || auth.paired_device_for_x25519(&key)).await
        }
        None => None,
    };
    let handshake_hash = noise.map(|info| info.handshake_hash);
    if exposure == Exposure::Remote && (noise.is_none() || by_noise.is_none()) {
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
                let Some(device) = by_noise.as_ref() else {
                    refuse(
                        outgoing,
                        "non-loopback sessions require noise ik with a paired device".into(),
                    )
                    .await?;
                    return Ok(None);
                };
                let permissions = if device.scope == DeviceScope::Viewer {
                    Permissions::NONE
                } else {
                    let permissions = Permissions::MANAGE_PAIR.union(Permissions::DISPATCH_WRITE);
                    if device.scope == DeviceScope::Owner {
                        permissions.union(Permissions::OWNER)
                    } else {
                        permissions
                    }
                };
                return Ok(Some(Access {
                    permissions,
                    peer: peer_from(by_noise.as_ref(), handshake_hash),
                    scope: Some(device.scope),
                }));
            }
            let local = noise.is_none();
            let local_socket = exposure == Exposure::Local;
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
            let scope = by_noise.as_ref().map(|device| device.scope);
            let viewer = scope == Some(DeviceScope::Viewer);
            let owner = scope == Some(DeviceScope::Owner);
            let local_authority = local_socket && token_ok;
            let paired_operator = by_noise
                .as_ref()
                .is_some_and(|device| device.scope != DeviceScope::Viewer);
            let mut permissions = Permissions::NONE;
            if local_socket || !viewer {
                permissions = permissions.union(Permissions::DISPATCH_WRITE);
            }
            if local_authority {
                permissions = permissions
                    .union(Permissions::PAIR)
                    .union(Permissions::CONFIRM_PAIR)
                    .union(Permissions::MANAGE_PAIR)
                    .union(Permissions::OWNER);
            }
            if paired_operator {
                permissions = permissions.union(Permissions::MANAGE_PAIR);
            }
            if owner {
                permissions = permissions.union(Permissions::OWNER);
            }
            Ok(Some(Access {
                permissions,
                peer: peer_from(by_noise.as_ref(), handshake_hash),
                scope,
            }))
        }
        ClientRole::Ui => authorize_ui(outgoing, by_noise.as_ref(), handshake_hash).await,
    }
}

async fn authorize_ui(
    outgoing: &mut Outgoing,
    by_noise: Option<&super::pairing::PairedDevice>,
    handshake_hash: Option<[u8; 32]>,
) -> io::Result<Option<Access>> {
    let Some(paired) = by_noise.cloned() else {
        refuse(
            outgoing,
            format!("the ui role requires a paired device key; {WINDOW_ONLY}"),
        )
        .await?;
        return Ok(None);
    };
    let permissions = if paired.scope == DeviceScope::Viewer {
        Permissions::NONE
    } else {
        let permissions = Permissions::ANSWER
            .union(Permissions::DISPATCH_WRITE)
            .union(Permissions::MANAGE_PAIR);
        if paired.scope == DeviceScope::Owner {
            permissions.union(Permissions::OWNER)
        } else {
            permissions
        }
    };
    Ok(Some(Access {
        permissions,
        peer: peer_from(Some(&paired), handshake_hash),
        scope: Some(paired.scope),
    }))
}

async fn authorize_without_auth(
    outgoing: &mut Outgoing,
    hello: &ClientHello,
    exposure: Exposure,
) -> io::Result<Option<Access>> {
    match hello.role {
        ClientRole::Cli if exposure != Exposure::Remote => Ok(Some(Access {
            permissions: Permissions::DISPATCH_WRITE,
            peer: SessionPeer::default(),
            scope: None,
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
            person_answer(
                session,
                host,
                auth,
                PersonRequest {
                    id,
                    target,
                    option_id,
                    fields,
                    receipt,
                },
            )
            .await;
        }
        ClientFrame::CancelQuestion {
            id,
            thread_id,
            interaction_id,
            receipt,
        } => {
            cancel_question(
                session,
                host,
                auth,
                CancelRequest {
                    id,
                    thread_id,
                    interaction_id,
                    receipt,
                },
            )
            .await;
        }
        ClientFrame::ApproveSetup {
            id,
            project_id,
            hash,
            run,
            receipt,
        } => {
            approve_setup(
                session,
                host,
                auth,
                SetupRequest {
                    id,
                    project_id,
                    hash,
                    run,
                    receipt,
                },
            )
            .await;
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

struct PersonRequest {
    id: u64,
    target: AnswerTarget,
    option_id: String,
    fields: BTreeMap<String, Value>,
    receipt: Option<ApprovalReceipt>,
}

struct CancelRequest {
    id: u64,
    thread_id: ThreadId,
    interaction_id: PendingInteractionId,
    receipt: Option<ApprovalReceipt>,
}

struct SetupRequest {
    id: u64,
    project_id: kg_domain::ProjectId,
    hash: String,
    run: bool,
    receipt: Option<ApprovalReceipt>,
}

async fn person_answer(
    session: &Arc<Session>,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
    request: PersonRequest,
) {
    let PersonRequest {
        id,
        target,
        option_id,
        fields,
        receipt,
    } = request;
    let (thread_id, interaction_id) = match &target {
        AnswerTarget::Thread {
            thread_id,
            interaction_id,
        } => (Some(thread_id), interaction_id.0.as_str()),
        AnswerTarget::Standalone { interaction_id } => (None, interaction_id.0.as_str()),
    };
    let check = ReceiptCheck {
        receipt: receipt.as_ref(),
        thread_id,
        interaction_id,
        option_id: &option_id,
        prompt: None,
        fields: &fields,
        action: "answer",
    };
    if !allow_person_action(session, auth, host, id, check).await {
        return;
    }
    if !claim_if_present(session, id, receipt.as_ref()) {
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

async fn cancel_question(
    session: &Arc<Session>,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
    request: CancelRequest,
) {
    let CancelRequest {
        id,
        thread_id,
        interaction_id,
        receipt,
    } = request;
    let fields = BTreeMap::new();
    let check = ReceiptCheck {
        receipt: receipt.as_ref(),
        thread_id: Some(&thread_id),
        interaction_id: &interaction_id.0,
        option_id: InteractionOption::CANCEL,
        prompt: None,
        fields: &fields,
        action: "cancel",
    };
    if !allow_person_action(session, auth, host, id, check).await {
        return;
    }
    if !claim_if_present(session, id, receipt.as_ref()) {
        return;
    }
    let host = Arc::clone(host);
    spawn_reply(session, id, move || {
        host.cancel_question(&thread_id, interaction_id)
    });
}

async fn approve_setup(
    session: &Arc<Session>,
    host: &Arc<dyn Host>,
    auth: Option<&Arc<HostAuth>>,
    request: SetupRequest,
) {
    let SetupRequest {
        id,
        project_id,
        hash,
        run,
        receipt,
    } = request;
    let interaction_id = setup_interaction_id(&project_id, &hash);
    let option_id = setup_option_id(run);
    let prompt = setup_prompt(&project_id, &hash);
    let fields = BTreeMap::new();
    let check = ReceiptCheck {
        receipt: receipt.as_ref(),
        thread_id: None,
        interaction_id: &interaction_id,
        option_id,
        prompt: Some(&prompt),
        fields: &fields,
        action: "setup",
    };
    if !allow_person_action(session, auth, host, id, check).await {
        return;
    }
    let lookup_host = Arc::clone(host);
    let lookup = project_id.clone();
    let exists = spawn_blocking(move || {
        lookup_host.snapshot().map(|snapshot| {
            snapshot
                .workspace
                .projects
                .iter()
                .any(|project| project.id == lookup)
        })
    })
    .await;
    match exists {
        Ok(true) => {}
        Ok(false) => {
            let _ = session.send(&error_reply(
                id,
                OpError::NotFound(format!("no project {project_id}")),
            ));
            return;
        }
        Err(error) => {
            let _ = session.send(&error_reply(id, error));
            return;
        }
    }
    if !claim_if_present(session, id, receipt.as_ref()) {
        return;
    }
    let host = Arc::clone(host);
    spawn_reply(session, id, move || {
        host.approve_setup(project_id, hash, run)
    });
}

fn claim_if_present(session: &Session, id: u64, receipt: Option<&ApprovalReceipt>) -> bool {
    if let Some(receipt) = receipt
        && !session.claim_receipt(&receipt.signature)
    {
        let _ = session.send(&error_reply(
            id,
            OpError::Invalid("the approval receipt was already used".into()),
        ));
        return false;
    }
    true
}

async fn allow_person_action(
    session: &Arc<Session>,
    auth: Option<&Arc<HostAuth>>,
    host: &Arc<dyn Host>,
    id: u64,
    check: ReceiptCheck<'_>,
) -> bool {
    if !allow_person(session, id) {
        return false;
    }
    match check_receipt(session, auth, host, check).await {
        Ok(()) => true,
        Err(error) => {
            let _ = session.send(&error_reply(id, error));
            false
        }
    }
}

struct ReceiptCheck<'a> {
    receipt: Option<&'a ApprovalReceipt>,
    thread_id: Option<&'a ThreadId>,
    interaction_id: &'a str,
    option_id: &'a str,
    prompt: Option<&'a str>,
    fields: &'a BTreeMap<String, Value>,
    action: &'a str,
}

async fn check_receipt(
    session: &Session,
    auth: Option<&Arc<HostAuth>>,
    host: &Arc<dyn Host>,
    check: ReceiptCheck<'_>,
) -> Result<(), OpError> {
    let peer = session.peer().clone();
    let auth = auth.cloned();
    let host = Arc::clone(host);
    let receipt = check.receipt.cloned();
    let thread_id = check.thread_id.cloned();
    let interaction_id = check.interaction_id.to_owned();
    let option_id = check.option_id.to_owned();
    let prompt = check.prompt.map(str::to_owned);
    let fields = check.fields.clone();
    let action = check.action.to_owned();
    spawn_blocking(move || {
        let prompt = match prompt {
            Some(prompt) => Some(prompt),
            None if receipt.is_some() => host.interaction_title(
                thread_id.as_ref(),
                &PendingInteractionId(interaction_id.clone()),
            )?,
            None => None,
        };
        let detail = if action == "setup" || receipt.is_none() {
            None
        } else {
            host.interaction_detail(
                thread_id.as_ref(),
                &PendingInteractionId(interaction_id.clone()),
            )?
        };
        verify_receipt(&VerifyReceipt {
            peer: &peer,
            auth: auth.as_ref(),
            receipt: receipt.as_ref(),
            prompt: prompt.as_deref(),
            detail: detail.as_ref(),
            action: &action,
            thread_id: thread_id.as_ref(),
            interaction_id: &interaction_id,
            option_id: &option_id,
            fields: &fields,
        })
    })
    .await
}

struct VerifyReceipt<'a> {
    peer: &'a SessionPeer,
    auth: Option<&'a Arc<HostAuth>>,
    receipt: Option<&'a ApprovalReceipt>,
    prompt: Option<&'a str>,
    detail: Option<&'a ApprovalDetail>,
    action: &'a str,
    thread_id: Option<&'a ThreadId>,
    interaction_id: &'a str,
    option_id: &'a str,
    fields: &'a BTreeMap<String, Value>,
}

fn verify_receipt(check: &VerifyReceipt<'_>) -> Result<(), OpError> {
    let VerifyReceipt {
        peer,
        auth,
        receipt,
        prompt,
        detail,
        action,
        thread_id,
        interaction_id,
        option_id,
        fields,
    } = *check;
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
        .map_err(|error| OpError::Invalid(format!("approval receipt rejected: {error}")))?;
    let prompt = prompt.ok_or_else(|| {
        OpError::Invalid("the approval receipt has no prompt for this interaction".into())
    })?;
    receipt
        .check_scope(action, thread_id)
        .map_err(|error| OpError::Invalid(format!("approval receipt rejected: {error}")))?;
    receipt
        .check_digests(prompt, fields, detail)
        .map_err(|error| OpError::Invalid(format!("approval receipt rejected: {error}")))
}

async fn control_frame(session: &Arc<Session>, host: &Arc<dyn Host>, frame: ClientFrame) {
    match frame {
        ClientFrame::Subscribe { topics, since_seq } => {
            let includes_workspace = topics.contains(&Topic::Workspace);
            let thread_topics: Vec<ThreadId> = topics
                .iter()
                .filter_map(|topic| match topic {
                    Topic::ThreadEvents { thread_id } => Some(thread_id.clone()),
                    _ => None,
                })
                .collect();
            let base = since_seq.unwrap_or(0);
            let Some(jobs) =
                session.subscribe_topics(topics, &thread_topics, base, since_seq.is_some())
            else {
                session.disconnect();
                return;
            };
            if includes_workspace {
                events::send_snapshot(session, host).await;
            }
            if !jobs.is_empty() {
                let session = Arc::clone(session);
                let host = Arc::clone(host);
                spawn_task(async move {
                    replay_threads(session, host, jobs).await;
                });
            }
        }
        ClientFrame::Unsubscribe { topics } => {
            session.unsubscribe(topics);
        }
        _ => {}
    }
}

async fn replay_threads(session: Arc<Session>, host: Arc<dyn Host>, jobs: Vec<ThreadReplay>) {
    'jobs: for ThreadReplay {
        thread_id,
        after,
        generation,
    } in jobs
    {
        if session.is_closed() {
            return;
        }
        let subscriber = Arc::clone(&host);
        let requested = thread_id.clone();
        let replayed = spawn_blocking(move || subscriber.replay_events(&requested, after)).await;
        if let Ok(events) = replayed {
            for event in events {
                if !wait_for_replay_window(&session).await {
                    session.abort_replay(&thread_id, generation);
                    return;
                }
                if matches!(
                    session.emit_replay_event(&event, generation),
                    ReplayEmit::Stale
                ) {
                    continue 'jobs;
                }
            }
            loop {
                match session.take_deferred_replay(&thread_id, generation) {
                    DeferredReplay::Events(deferred) => {
                        for event in deferred {
                            if !wait_for_replay_window(&session).await {
                                session.abort_replay(&thread_id, generation);
                                return;
                            }
                            if matches!(
                                session.emit_replay_event(&event, generation),
                                ReplayEmit::Stale
                            ) {
                                continue 'jobs;
                            }
                        }
                    }
                    DeferredReplay::Done => break,
                    DeferredReplay::Stale => continue 'jobs,
                }
            }
        } else {
            session.abort_replay(&thread_id, generation);
            let _ = session.send(&HostFrame::Event(HostEvent::Lagged { skipped: 0 }));
        }
    }
}

async fn wait_for_replay_window(session: &Session) -> bool {
    const WINDOW: usize = 128;
    const STALL: Duration = Duration::from_secs(5);
    let started = tokio::time::Instant::now();
    while session.outbound_len() >= WINDOW {
        if session.is_closed() {
            return false;
        }
        if started.elapsed() >= STALL {
            session.disconnect();
            return false;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    !session.is_closed()
}

fn pairing_frame(session: &Arc<Session>, auth: Option<&Arc<HostAuth>>, frame: ClientFrame) {
    pairing_frame::run(session, auth, frame);
}

fn dispatch_job(session: &Arc<Session>, host: &Arc<dyn Host>, id: u64, op: Op) {
    if session.is_remote() && matches!(&op, Op::Window(WindowOp::Quit) | Op::Update(_)) {
        let _ = session.send(&error_reply(
            id,
            OpError::Invalid("remote sessions cannot quit or update the host".into()),
        ));
        return;
    }
    if !session.can_dispatch_write() && !op.is_read_only() {
        let _ = session.send(&error_reply(
            id,
            OpError::Invalid("this device is read-only".into()),
        ));
        return;
    }
    let host = Arc::clone(host);
    let gone = session.gone.clone();
    let waiting_session = Arc::clone(session);
    let remote = session.is_remote();
    spawn_reply(session, id, move || {
        let mut waiting = |question: &str| {
            let _ = waiting_session.send(&HostFrame::Waiting {
                id,
                question: question.to_owned(),
            });
        };
        host.dispatch(op, &gone, &mut waiting, remote)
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
