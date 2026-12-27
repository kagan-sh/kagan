use std::collections::HashMap;
use std::future::Future;
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use futures::future::Either;
use kg_domain::hex;
use kg_protocol::{Domain, HostId, MAX_PREAUTH_FRAME_BYTES, SigningKeypair, VerifyingPubkey};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

const DEFAULT_MAX_SLOTS: usize = 1024;
const DEFAULT_MAX_ACTIVE_SPLICES: usize = 1024;
const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(120);
const ACCEPT_POLL: Duration = Duration::from_millis(10);
const SPLICE_POLL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RelayHello {
    HostBind { host_id: HostId },
    ClientConnect { host_id: HostId },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelayChallenge {
    pub nonce: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelayBindProof {
    pub signature: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RelayAck {
    Bound,
    Connected,
}

#[derive(Clone, Copy, Debug)]
pub struct RelayConfig {
    pub max_slots: usize,
    pub max_active_splices: usize,
    pub handshake_timeout: Duration,
    pub idle_timeout: Duration,
}

impl Default for RelayConfig {
    fn default() -> Self {
        Self {
            max_slots: DEFAULT_MAX_SLOTS,
            max_active_splices: DEFAULT_MAX_ACTIVE_SPLICES,
            handshake_timeout: DEFAULT_HANDSHAKE_TIMEOUT,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
        }
    }
}

#[derive(Debug)]
pub struct RelayServer {
    listener: Option<TcpListener>,
    addr: SocketAddr,
    config: RelayConfig,
}

#[derive(Debug)]
struct Shared {
    config: RelayConfig,
    slots: Mutex<HashMap<HostId, mpsc::Receiver<TcpStream>>>,
    active_splices: AtomicUsize,
    stop: Arc<AtomicBool>,
}

impl Shared {
    fn new(config: RelayConfig) -> Self {
        Self {
            config,
            slots: Mutex::new(HashMap::new()),
            active_splices: AtomicUsize::new(0),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }
}

struct SpliceGuard {
    shared: Arc<Shared>,
}

impl SpliceGuard {
    fn acquire(shared: &Arc<Shared>) -> Option<Self> {
        shared
            .active_splices
            .try_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                (current < shared.config.max_active_splices).then_some(current.saturating_add(1))
            })
            .ok()?;
        Some(Self {
            shared: Arc::clone(shared),
        })
    }
}

impl Drop for SpliceGuard {
    fn drop(&mut self) {
        self.shared.active_splices.fetch_sub(1, Ordering::AcqRel);
    }
}

impl RelayServer {
    #[doc = "# Errors\n\nReturns an error when the listening socket cannot be created."]
    pub fn bind(addr: impl ToSocketAddrs, config: RelayConfig) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        let addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener: Some(listener),
            addr,
            config,
        })
    }

    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    #[doc = "# Errors\n\nReturns an error when accepting a connection fails or a relay task cannot be joined."]
    pub async fn run(mut self, shutdown: impl Future<Output = ()>) -> io::Result<()> {
        let listener = self
            .listener
            .take()
            .ok_or_else(|| io::Error::other("relay server is already running"))?;
        let shared = Arc::new(Shared::new(self.config));
        let (accepted_tx, accepted_rx) = async_channel::unbounded::<io::Result<TcpStream>>();
        let accept_shared = Arc::clone(&shared);
        let accept_thread = thread::Builder::new()
            .name("relay-accept".into())
            .spawn(move || accept_loop(&listener, &accept_shared, &accepted_tx))?;
        let mut handles = Vec::new();
        let mut shutdown = std::pin::pin!(shutdown);
        let outcome = loop {
            reap_finished(&mut handles);
            let received = accepted_rx.recv();
            match futures::future::select(shutdown.as_mut(), std::pin::pin!(received)).await {
                Either::Left(((), _)) | Either::Right((Err(_), _)) => break Ok(()),
                Either::Right((Ok(Ok(stream)), _)) => {
                    spawn_connection(stream, &shared, &mut handles);
                }
                Either::Right((Ok(Err(error)), _)) => break Err(error),
            }
        };
        shared.stop.store(true, Ordering::Release);
        let _ = accept_thread.join();
        for handle in handles {
            let _ = handle.join();
        }
        outcome
    }
}

fn spawn_connection(
    stream: TcpStream,
    shared: &Arc<Shared>,
    handles: &mut Vec<thread::JoinHandle<()>>,
) {
    let shared = Arc::clone(shared);
    let spawned = thread::Builder::new()
        .name("relay-conn".into())
        .spawn(move || {
            let _ = handle_connection(stream, &shared);
        });
    if let Ok(handle) = spawned {
        handles.push(handle);
    }
}

fn reap_finished(handles: &mut Vec<thread::JoinHandle<()>>) {
    let mut index = 0;
    while index < handles.len() {
        if handles[index].is_finished() {
            let handle = handles.swap_remove(index);
            let _ = handle.join();
        } else {
            index += 1;
        }
    }
}

fn accept_loop(
    listener: &TcpListener,
    shared: &Shared,
    sender: &async_channel::Sender<io::Result<TcpStream>>,
) {
    loop {
        if shared.stop.load(Ordering::Acquire) {
            return;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if shared.stop.load(Ordering::Acquire) {
                    return;
                }
                if stream.set_nonblocking(false).is_err() {
                    continue;
                }
                if sender.try_send(Ok(stream)).is_err() {
                    return;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(ACCEPT_POLL),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                let _ = sender.try_send(Err(error));
                return;
            }
        }
    }
}

fn handle_connection(mut stream: TcpStream, shared: &Arc<Shared>) -> io::Result<()> {
    stream.set_nodelay(true)?;
    let timeout = shared.config.handshake_timeout;
    stream.set_write_timeout((!timeout.is_zero()).then_some(timeout))?;
    let deadline = Instant::now().checked_add(timeout).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "relay handshake timeout is too large",
        )
    })?;
    let hello = {
        let mut reader = DeadlineStream {
            stream: &mut stream,
            deadline,
            stop: shared.stop.as_ref(),
        };
        match read_json_line::<RelayHello>(&mut reader)? {
            Some(hello) => hello,
            None => return Ok(()),
        }
    };
    match hello {
        RelayHello::HostBind { host_id } => handle_host_bind(stream, host_id, shared, deadline),
        RelayHello::ClientConnect { host_id } => handle_client_connect(stream, host_id, shared),
    }
}

fn handle_host_bind(
    mut stream: TcpStream,
    host_id: HostId,
    shared: &Arc<Shared>,
    deadline: Instant,
) -> io::Result<()> {
    if !has_slot_capacity(shared, &host_id)? {
        return Ok(());
    }
    let mut nonce = [0u8; 32];
    getrandom::fill(&mut nonce).map_err(|error| io::Error::other(error.to_string()))?;
    let challenge = RelayChallenge {
        nonce: hex::encode(&nonce),
    };
    write_json_line(&mut stream, &challenge)?;
    let proof = {
        let mut reader = DeadlineStream {
            stream: &mut stream,
            deadline,
            stop: shared.stop.as_ref(),
        };
        match read_json_line::<RelayBindProof>(&mut reader)? {
            Some(proof) => proof,
            None => return Ok(()),
        }
    };
    if !verify_proof(&host_id, &nonce, &proof) {
        return Ok(());
    }
    write_json_line(&mut stream, &RelayAck::Bound)?;
    let (sender, receiver) = mpsc::channel();
    sender
        .send(stream)
        .map_err(|_| io::Error::other("relay slot channel closed"))?;
    drop(sender);
    let _ = insert_slot(shared, host_id, receiver)?;
    Ok(())
}

fn verify_proof(host_id: &HostId, nonce: &[u8; 32], proof: &RelayBindProof) -> bool {
    let Ok(bytes) = hex::decode(&proof.signature) else {
        return false;
    };
    let signature: [u8; 64] = match bytes.try_into() {
        Ok(signature) => signature,
        Err(_) => return false,
    };
    let key = VerifyingPubkey::from_bytes(*host_id.as_pubkey_bytes());
    key.verify_strict(Domain::RelayBind, nonce, &signature)
        .is_ok()
}

fn has_slot_capacity(shared: &Shared, host_id: &HostId) -> io::Result<bool> {
    let slots = shared
        .slots
        .lock()
        .map_err(|_| io::Error::other("relay slot table poisoned"))?;
    Ok(slots.contains_key(host_id) || slots.len() < shared.config.max_slots)
}

fn insert_slot(
    shared: &Shared,
    host_id: HostId,
    receiver: mpsc::Receiver<TcpStream>,
) -> io::Result<bool> {
    let mut slots = shared
        .slots
        .lock()
        .map_err(|_| io::Error::other("relay slot table poisoned"))?;
    if !slots.contains_key(&host_id) && slots.len() >= shared.config.max_slots {
        return Ok(false);
    }
    let _replaced = slots.insert(host_id, receiver);
    Ok(true)
}

fn handle_client_connect(
    mut stream: TcpStream,
    host_id: HostId,
    shared: &Arc<Shared>,
) -> io::Result<()> {
    let Some(_splice_guard) = SpliceGuard::acquire(shared) else {
        return Ok(());
    };
    let slot = {
        let mut slots = shared
            .slots
            .lock()
            .map_err(|_| io::Error::other("relay slot table poisoned"))?;
        slots.remove(&host_id)
    };
    let Some(slot) = slot else {
        return Ok(());
    };
    let Ok(mut host) = slot.try_recv() else {
        return Ok(());
    };
    write_json_line(&mut host, &RelayAck::Connected)?;
    write_json_line(&mut stream, &RelayAck::Connected)?;
    splice(stream, &host, shared)
}

fn splice(client: TcpStream, host: &TcpStream, shared: &Arc<Shared>) -> io::Result<()> {
    let idle = shared.config.idle_timeout;
    let stop = Arc::clone(&shared.stop);
    let base = Instant::now();
    let last = Arc::new(AtomicU64::new(0));
    let host_for_client = host.try_clone()?;
    let client_for_host = client.try_clone()?;
    let worker_stop = Arc::clone(&stop);
    let worker_last = Arc::clone(&last);
    let worker = thread::Builder::new()
        .name("relay-splice".into())
        .spawn(move || {
            let _ = pump(
                &client,
                &host_for_client,
                idle,
                base,
                &worker_last,
                &worker_stop,
            );
        })?;
    let result = pump(host, &client_for_host, idle, base, &last, &stop);
    let _ = worker.join();
    result
}

fn pump(
    from: &TcpStream,
    to: &TcpStream,
    idle: Duration,
    base: Instant,
    last: &AtomicU64,
    stop: &AtomicBool,
) -> io::Result<()> {
    let poll = idle.min(SPLICE_POLL).max(Duration::from_millis(1));
    from.set_read_timeout(Some(poll))?;
    to.set_write_timeout(Some(idle.max(Duration::from_millis(1))))?;
    let mut reader = from;
    let mut writer = to;
    let mut buf = [0u8; 16 * 1024];
    loop {
        if stop.load(Ordering::Acquire) {
            shutdown_pair(from, to);
            return Ok(());
        }
        match reader.read(&mut buf) {
            Ok(0) => {
                let _ = to.shutdown(Shutdown::Write);
                return Ok(());
            }
            Ok(read) => {
                if let Err(error) = writer.write_all(&buf[..read]) {
                    shutdown_pair(from, to);
                    return Err(error);
                }
                touch(base, last);
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if idle_expired(base, last, idle) {
                    shutdown_pair(from, to);
                    return Ok(());
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                shutdown_pair(from, to);
                return Err(error);
            }
        }
    }
}

fn touch(base: Instant, last: &AtomicU64) {
    let elapsed = u64::try_from(base.elapsed().as_millis()).unwrap_or(u64::MAX);
    last.store(elapsed, Ordering::Release);
}

fn idle_expired(base: Instant, last: &AtomicU64, idle: Duration) -> bool {
    let elapsed = u64::try_from(base.elapsed().as_millis()).unwrap_or(u64::MAX);
    let last = last.load(Ordering::Acquire);
    Duration::from_millis(elapsed.saturating_sub(last)) >= idle
}

fn shutdown_pair(from: &TcpStream, to: &TcpStream) {
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}

#[doc = "# Errors\n\nReturns an error when the relay rejects the bind or closes the connection."]
pub fn bind_host_slot<S: Read + Write>(mut stream: S, keypair: &SigningKeypair) -> io::Result<S> {
    let host_id = keypair.verifying_key().host_id();
    write_json_line(&mut stream, &RelayHello::HostBind { host_id })?;
    let challenge = read_required_json::<RelayChallenge>(&mut stream)?;
    let nonce = parse_nonce(&challenge.nonce)?;
    let signature = hex::encode(&keypair.sign(Domain::RelayBind, &nonce));
    write_json_line(&mut stream, &RelayBindProof { signature })?;
    expect_ack(&mut stream, RelayAck::Bound)?;
    expect_ack(&mut stream, RelayAck::Connected)?;
    Ok(stream)
}

#[doc = "# Errors\n\nReturns an error when no host is bound or the relay rejects the connection."]
pub fn connect_via_relay<S: Read + Write>(mut stream: S, host_id: &HostId) -> io::Result<S> {
    write_json_line(
        &mut stream,
        &RelayHello::ClientConnect { host_id: *host_id },
    )?;
    expect_ack(&mut stream, RelayAck::Connected)?;
    Ok(stream)
}

fn parse_nonce(nonce: &str) -> io::Result<[u8; 32]> {
    let bytes = hex::decode(nonce).map_err(|_| invalid("relay challenge nonce is not hex"))?;
    bytes
        .try_into()
        .map_err(|_| invalid("relay challenge nonce must be 32 bytes"))
}

fn expect_ack(stream: &mut impl Read, expected: RelayAck) -> io::Result<()> {
    let ack = read_required_json::<RelayAck>(stream)?;
    if ack == expected {
        Ok(())
    } else {
        Err(invalid("unexpected relay acknowledgement"))
    }
}

fn read_required_json<T: DeserializeOwned>(stream: &mut impl Read) -> io::Result<T> {
    read_json_line(stream)?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "relay closed the connection during the handshake",
        )
    })
}

fn read_json_line<T: DeserializeOwned>(stream: &mut impl Read) -> io::Result<Option<T>> {
    let Some(line) = read_line(stream)? else {
        return Ok(None);
    };
    serde_json::from_str(&line)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn read_line(reader: &mut impl Read) -> io::Result<Option<String>> {
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match reader.read(&mut byte) {
            Ok(0) if bytes.is_empty() => return Ok(None),
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "unexpected end of relay handshake line",
                ));
            }
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) => {
                if byte[0] == b'\r' {
                    return Err(invalid("relay handshake line contains a carriage return"));
                }
                if bytes.len() >= MAX_PREAUTH_FRAME_BYTES {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "relay handshake line exceeds the pre-auth size limit",
                    ));
                }
                bytes.push(byte[0]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn write_json_line(writer: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_string(value)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if line.len() >= MAX_PREAUTH_FRAME_BYTES {
        return Err(invalid(
            "relay handshake line exceeds the pre-auth size limit",
        ));
    }
    line.push('\n');
    writer.write_all(line.as_bytes())?;
    writer.flush()
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

struct DeadlineStream<'a> {
    stream: &'a mut TcpStream,
    deadline: Instant,
    stop: &'a AtomicBool,
}

impl Read for DeadlineStream<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.stop.load(Ordering::Acquire) {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "relay is shutting down",
                ));
            }
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "relay handshake timed out",
                ));
            }
            self.stream
                .set_read_timeout(Some(remaining.min(SPLICE_POLL)))?;
            match self.stream.read(buf) {
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) => {}
                result => return result,
            }
        }
    }
}
