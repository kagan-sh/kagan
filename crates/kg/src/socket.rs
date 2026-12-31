use std::{
    collections::HashMap,
    future::Future,
    io,
    net::IpAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[cfg(test)]
use async_channel::Receiver;

use kg_domain::OpError;

#[cfg(test)]
use kg_core::CoreEventSubscription;
#[cfg(test)]
use kg_domain::Op;
#[cfg(test)]
use kg_domain::OpResult;
#[cfg(test)]
use kg_domain::ThreadId;
#[cfg(test)]
use kg_protocol::{GridSnapshot, PROTOCOL_VERSION, ServerHello};

use crate::local_socket::Listener;
#[cfg(test)]
pub(crate) use crate::local_socket::bind;

mod client;
pub(crate) mod host_listener;
pub(crate) mod host_token;
pub(crate) mod hosts;
pub(crate) mod identity;
mod location;
pub(crate) mod pairing;
pub(crate) mod start;
pub(crate) mod v1;
pub(crate) use client::Client;

#[cfg(all(test, unix))]
pub(crate) use location::location_in;
#[cfg(not(unix))]
pub(crate) use location::name;
#[cfg(unix)]
pub(crate) use location::{before_connect, effective_uid, name};
pub(crate) use location::{location, open};

pub(crate) const CONNECTIONS: usize = 64;
pub(crate) const PREAUTH_CONNECTIONS: usize = 64;
pub(crate) const PER_IP_CONNECTIONS: usize = 8;
pub(crate) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) struct ConnectionLimits {
    preauth: AtomicUsize,
    sessions: AtomicUsize,
    per_ip: Mutex<HashMap<IpAddr, usize>>,
}

impl ConnectionLimits {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            preauth: AtomicUsize::new(0),
            sessions: AtomicUsize::new(0),
            per_ip: Mutex::new(HashMap::new()),
        })
    }

    pub(crate) fn admit_preauth(self: &Arc<Self>, ip: Option<IpAddr>) -> Option<PreAuth> {
        if self.preauth.fetch_add(1, Ordering::AcqRel) >= PREAUTH_CONNECTIONS {
            self.preauth.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        if let Some(ip) = ip {
            let mut per_ip = kg_process::lock(&self.per_ip);
            let count = per_ip.get(&ip).copied().unwrap_or(0);
            if count >= PER_IP_CONNECTIONS {
                drop(per_ip);
                self.preauth.fetch_sub(1, Ordering::AcqRel);
                return None;
            }
            per_ip.insert(ip, count + 1);
        }
        Some(PreAuth {
            limits: Arc::clone(self),
            ip,
        })
    }

    fn admit_session(self: &Arc<Self>) -> Option<SessionPlace> {
        if self.sessions.fetch_add(1, Ordering::AcqRel) >= CONNECTIONS {
            self.sessions.fetch_sub(1, Ordering::AcqRel);
            return None;
        }
        Some(SessionPlace {
            limits: Arc::clone(self),
        })
    }
}

pub(crate) struct PreAuth {
    limits: Arc<ConnectionLimits>,
    ip: Option<IpAddr>,
}

impl PreAuth {
    pub(crate) fn into_session(self) -> Option<SessionPlace> {
        self.limits.admit_session()
    }
}

impl Drop for PreAuth {
    fn drop(&mut self) {
        if let Some(ip) = self.ip {
            let mut per_ip = kg_process::lock(&self.limits.per_ip);
            if let Some(count) = per_ip.get_mut(&ip) {
                *count = count.saturating_sub(1);
                if *count == 0 {
                    per_ip.remove(&ip);
                }
            }
        }
        self.limits.preauth.fetch_sub(1, Ordering::AcqRel);
    }
}

pub(crate) struct SessionPlace {
    limits: Arc<ConnectionLimits>,
}

impl Drop for SessionPlace {
    fn drop(&mut self) {
        self.limits.sessions.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
struct DispatchHost<F>(F);

#[cfg(test)]
impl<F> v1::Host for DispatchHost<F>
where
    F: Fn(Op, &Receiver<()>, &mut dyn FnMut(&str)) -> Result<OpResult, OpError>
        + Send
        + Sync
        + 'static,
{
    fn hello(&self) -> ServerHello {
        ServerHello {
            protocol: PROTOCOL_VERSION,
            host_id: "kagan".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            capabilities: Vec::new(),
            scope: None,
        }
    }

    fn snapshot(&self) -> Result<v1::HostSnapshot, OpError> {
        Err(OpError::Failed(
            "workspace snapshots are not available on this host".into(),
        ))
    }

    fn subscribe(&self) -> Result<CoreEventSubscription, OpError> {
        Ok(kg_core::CoreEventBus::new(1).subscribe())
    }

    fn dispatch(
        &self,
        op: Op,
        gone: &Receiver<()>,
        waiting: &mut dyn FnMut(&str),
        _remote: bool,
    ) -> Result<OpResult, OpError> {
        (self.0)(op, gone, waiting)
    }

    fn grid(&self, _thread_id: &ThreadId) -> Option<GridSnapshot> {
        None
    }
}

/// `handle` gets each op, a channel that closes when its connection does, and a way to tell the
/// client that the op waits for the person, with the question.
#[cfg(test)]
pub(crate) fn serve(
    listener: Listener,
    handle: impl Fn(Op, &Receiver<()>, &mut dyn FnMut(&str)) -> Result<OpResult, OpError>
    + Send
    + Sync
    + 'static,
) {
    serve_host(listener, Arc::new(DispatchHost(handle)));
}

#[cfg(test)]
pub(crate) fn serve_host(listener: Listener, host: Arc<dyn v1::Host>) {
    serve_host_with_auth(listener, host, None);
}

pub(crate) fn spawn_task<F>(future: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    kg_core::tokio_runtime().spawn(future).detach();
}

pub(crate) fn serve_host_with_auth(
    listener: Listener,
    host: Arc<dyn v1::Host>,
    auth: Option<Arc<v1::HostAuth>>,
) {
    let limits = ConnectionLimits::new();
    spawn_task(async move {
        let mut listener = listener;
        loop {
            let stream = match listener.accept().await {
                Ok(stream) => stream,
                Err(error) => {
                    eprintln!("kg: accept failed: {error}");
                    continue;
                }
            };
            #[cfg(unix)]
            if !peer_is_owner(&stream) {
                continue;
            }
            let Some(preauth) = limits.admit_preauth(None) else {
                let mut stream = stream;
                spawn_task(async move {
                    let _ = refuse_stream(&mut stream).await;
                });
                continue;
            };
            let host = Arc::clone(&host);
            let auth = auth.clone();
            spawn_task(async move {
                if let Err(error) = answer(stream, &host, auth.as_ref(), preauth).await {
                    eprintln!("kg: connection failed: {error}");
                }
            });
        }
    });
}

// The peer's effective user id must be ours: modes alone cannot keep another local user out.
#[cfg(unix)]
pub(crate) fn peer_is_owner(stream: &tokio::net::UnixStream) -> bool {
    stream
        .peer_cred()
        .is_ok_and(|creds| creds.uid() == effective_uid())
}

async fn refuse_stream<S>(stream: &mut S) -> io::Result<()>
where
    S: tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::AsyncWriteExt as _;
    let mut line = serde_json::to_vec(&OpError::Failed(format!(
        "kagan is handling {CONNECTIONS} connections already; try again"
    )))?;
    line.push(b'\n');
    stream.write_all(&line).await?;
    stream.flush().await
}

async fn answer<S>(
    stream: S,
    host: &Arc<dyn v1::Host>,
    auth: Option<&Arc<v1::HostAuth>>,
    preauth: PreAuth,
) -> io::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin + 'static,
{
    let deadline = tokio::time::Instant::now() + HANDSHAKE_TIMEOUT;
    v1::accept(
        v1::Transport::plain(stream),
        v1::Connection {
            host,
            auth,
            exposure: v1::Exposure::Local,
            deadline,
            stopped: None,
        },
        preauth,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::{CONNECTIONS, ConnectionLimits, Ordering, PREAUTH_CONNECTIONS};

    #[test]
    fn preauth_and_session_slots_are_capped_separately() {
        let limits = ConnectionLimits::new();
        let preauth: Vec<_> = (0..PREAUTH_CONNECTIONS)
            .filter_map(|_| limits.admit_preauth(None))
            .collect();
        assert_eq!(preauth.len(), PREAUTH_CONNECTIONS);
        assert!(limits.admit_preauth(None).is_none());
        let sessions: Vec<_> = (0..CONNECTIONS)
            .filter_map(|_| limits.admit_session())
            .collect();
        assert_eq!(sessions.len(), CONNECTIONS);
        assert!(limits.admit_session().is_none());
        drop(preauth);
        assert!(limits.admit_preauth(None).is_some());
        drop(sessions);
        assert_eq!(limits.sessions.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn per_ip_cap_refuses_one_peer_without_blocking_another() {
        let limits = ConnectionLimits::new();
        let first: std::net::IpAddr = "192.0.2.1".parse().unwrap();
        let second: std::net::IpAddr = "192.0.2.2".parse().unwrap();
        let held: Vec<_> = (0..super::PER_IP_CONNECTIONS)
            .filter_map(|_| limits.admit_preauth(Some(first)))
            .collect();
        assert_eq!(held.len(), super::PER_IP_CONNECTIONS);
        assert!(limits.admit_preauth(Some(first)).is_none());
        assert!(limits.admit_preauth(Some(second)).is_some());
    }
}
