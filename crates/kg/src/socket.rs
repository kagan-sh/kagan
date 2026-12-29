use std::{
    future::Future,
    io,
    sync::{
        Arc,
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

const CONNECTIONS: usize = 64;
pub(crate) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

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
    let serving = Arc::new(AtomicUsize::new(0));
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
            if !admit(&serving) {
                let mut stream = stream;
                spawn_task(async move {
                    let _ = refuse_stream(&mut stream).await;
                });
                continue;
            }
            let serving = Arc::clone(&serving);
            let host = Arc::clone(&host);
            let auth = auth.clone();
            spawn_task(async move {
                let _place = Place(serving);
                if let Err(error) = answer(stream, &host, auth.as_ref()).await {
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

// Takes a place when one is free, so a client past the cap is refused instead of served.
pub(crate) fn admit(serving: &AtomicUsize) -> bool {
    if serving.fetch_add(1, Ordering::AcqRel) < CONNECTIONS {
        true
    } else {
        serving.fetch_sub(1, Ordering::AcqRel);
        false
    }
}

pub(crate) struct Place(pub(crate) Arc<AtomicUsize>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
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
) -> io::Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin + 'static,
{
    v1::accept(
        v1::Transport::plain(stream),
        host,
        auth,
        v1::Exposure::Local,
        HANDSHAKE_TIMEOUT,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::{AtomicUsize, CONNECTIONS, Ordering, admit};

    #[test]
    fn a_connection_past_the_cap_is_refused() {
        let serving = AtomicUsize::new(0);
        for _ in 0..CONNECTIONS {
            assert!(admit(&serving));
        }
        assert!(!admit(&serving), "the next one waits");
        assert_eq!(
            serving.load(Ordering::Relaxed),
            CONNECTIONS,
            "a refusal gives its place back"
        );
    }
}
