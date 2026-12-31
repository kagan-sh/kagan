use std::{
    io,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use kg_domain::{OpError, OpResult};
use kg_protocol::{ClientFrame, FrameResult, HostFrame, PairingUri};
use serde_json::{Value, json};

use crate::socket::host_listener::Advertise;
use crate::socket::pairing::PAIRING_TTL;
use crate::socket::v1::auth::HostAuth;
use crate::socket::v1::replies::{allow_pair, allow_pair_confirm, allow_pair_manage, error_reply};
use crate::socket::v1::session::{Session, spawn_job};

pub(super) fn run(session: &Arc<Session>, auth: Option<&Arc<HostAuth>>, frame: ClientFrame) {
    match frame {
        ClientFrame::PairStart {
            id,
            label,
            advertise,
            auto_confirm,
        } => {
            if auto_confirm && !allow_pair_confirm(session, id) {
                return;
            }
            pairing_job(session, auth, id, move |auth| {
                let advertised = advertise
                    .map(|text| {
                        text.parse::<Advertise>()
                            .map(|advertise| advertise.as_str().to_owned())
                            .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))
                    })
                    .transpose()?;
                let challenge = auth.start_pairing_with(&label, auto_confirm)?;
                let endpoints =
                    advertised.map_or_else(|| auth.endpoints(), |endpoint| vec![endpoint]);
                let uri = PairingUri {
                    host_id: auth.host_id(),
                    ticket: challenge.ticket.clone(),
                    endpoints: endpoints.clone(),
                }
                .encode();
                Ok(json!({
                    "ticket": challenge.ticket,
                    "code": challenge.code,
                    "label": challenge.label,
                    "expires_at": millis(SystemTime::now() + PAIRING_TTL),
                    "expires_in_ms": u64::try_from(PAIRING_TTL.as_millis()).unwrap_or(u64::MAX),
                    "host_id": auth.host_id().to_string(),
                    "endpoints": endpoints,
                    "uri": uri,
                    "auto_confirm": auto_confirm,
                }))
            });
        }
        ClientFrame::PairConfirm { id, code } => {
            if !allow_pair_confirm(session, id) {
                return;
            }
            pairing_job(session, auth, id, move |auth| {
                let device = auth.confirm_pending(&code)?;
                Ok(json!({
                    "id": device.id.to_string(),
                    "label": device.label,
                    "scope": device.scope,
                    "created_at": millis(device.created_at),
                }))
            });
        }
        ClientFrame::PairRevoke { id, device_id } => {
            if !allow_pair_manage(session, id) {
                return;
            }
            let target = device_id.parse::<kg_protocol::DeviceId>().ok();
            if !(session.can_revoke_any_pair()
                || (target.is_some() && session.peer().device_id == target))
            {
                let _ = session.send(&error_reply(
                    id,
                    OpError::Invalid(
                        "only the local host or an owner device may revoke another device".into(),
                    ),
                ));
                return;
            }
            pairing_job_unchecked(session, auth, id, move |auth| {
                Ok(json!({ "revoked": auth.revoke_pairing(&device_id)? }))
            });
        }
        ClientFrame::PairList { id } => {
            if !allow_pair_manage(session, id) {
                return;
            }
            pairing_job_unchecked(session, auth, id, move |auth| {
                let devices: Vec<Value> = auth
                    .paired_devices()
                    .into_iter()
                    .map(|device| {
                        json!({
                            "id": device.id.to_string(),
                            "label": device.label,
                            "scope": device.scope,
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
    if !allow_pair(session, id) {
        return;
    }
    pairing_job_unchecked(session, auth, id, job);
}

fn pairing_job_unchecked(
    session: &Arc<Session>,
    auth: Option<&Arc<HostAuth>>,
    id: u64,
    job: impl FnOnce(&HostAuth) -> io::Result<Value> + Send + 'static,
) {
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
