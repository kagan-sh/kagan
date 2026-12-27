use std::{
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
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

#[cfg(test)]
pub(crate) use crate::local_socket::bind;
use crate::local_socket::{Listener, Stream};

mod client;
pub(crate) mod host_listener;
pub(crate) mod host_token;
pub(crate) mod hosts;
pub(crate) mod identity;
pub(crate) mod local_auth;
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
            capabilities_v2: None,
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

pub(crate) fn serve_host_with_auth(
    listener: Listener,
    host: Arc<dyn v1::Host>,
    auth: Option<Arc<v1::HostAuth>>,
) {
    let serving = Arc::new(AtomicUsize::new(0));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let host = Arc::clone(&host);
            match stream {
                Ok(stream) => {
                    #[cfg(unix)]
                    if !peer_is_owner(&stream) {
                        continue;
                    }
                    if !admit(&serving) {
                        let _ = refuse(stream);
                        continue;
                    }
                    let serving = serving.clone();
                    let auth = auth.clone();
                    thread::spawn(move || {
                        let _place = Place(serving);
                        if let Err(error) = answer(stream, &host, auth.as_ref()) {
                            eprintln!("kg: connection failed: {error}");
                        }
                    });
                }
                Err(error) => eprintln!("kg: accept failed: {error}"),
            }
        }
    });
}

// The peer's effective user id must be ours: modes alone cannot keep another local user out.
#[cfg(unix)]
pub(crate) fn peer_is_owner(stream: &Stream) -> bool {
    stream
        .peer_creds()
        .ok()
        .and_then(|creds| creds.euid())
        .is_some_and(|uid| uid == effective_uid())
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

fn refuse(mut stream: Stream) -> io::Result<()> {
    let mut line = serde_json::to_vec(&OpError::Failed(format!(
        "kagan is handling {CONNECTIONS} connections already; try again"
    )))?;
    line.push(b'\n');
    stream.write_all(&line)
}

fn answer(
    stream: Stream,
    host: &Arc<dyn v1::Host>,
    auth: Option<&Arc<v1::HostAuth>>,
) -> io::Result<()> {
    v1::accept(v1::Conn::local(stream), host, auth)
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
