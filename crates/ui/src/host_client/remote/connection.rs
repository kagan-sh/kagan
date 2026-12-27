use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher as _, Hasher as _};
use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver as StdReceiver, Sender as StdSender};
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use kg_domain::OpError;
use kg_protocol::{
    Capabilities, ClientFrame, ClientHello, ClientRole, FrameReader, HostFrame, HostId,
    MAX_FRAME_BYTES, NoiseStream, PROTOCOL_VERSION, ServerHello, SigningKeypair, VerifyingPubkey,
    decode_line, write_frame_line,
};

use super::types::{
    Connection, ConnectionState, OUTBOUND, RemoteConfig, RemoteInner, RemoteTarget, write_lock,
};

const IO_TIMEOUT: Duration = Duration::from_secs(5);
const PING_INTERVAL: Duration = Duration::from_secs(15);
const DEAD_PEER_TIMEOUT: Duration = Duration::from_secs(30);
const BACKOFF_START_MS: u64 = 100;
const BACKOFF_MAX_MS: u64 = 15_000;

pub(super) enum Stream {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(std::os::unix::net::UnixStream),
}

impl Stream {
    fn connect(target: RemoteTarget) -> Result<(Self, Option<String>), OpError> {
        match target {
            RemoteTarget::Loopback { addr, token } => {
                if !addr.ip().is_loopback() {
                    return Err(OpError::Invalid(format!(
                        "the remote host must be a loopback address, got {addr}"
                    )));
                }
                let stream = TcpStream::connect_timeout(&addr, IO_TIMEOUT).map_err(|error| {
                    OpError::Failed(format!("cannot connect to the host at {addr}: {error}"))
                })?;
                stream.set_nodelay(true)?;
                stream.set_read_timeout(Some(IO_TIMEOUT))?;
                stream.set_write_timeout(Some(IO_TIMEOUT))?;
                Ok((Self::Tcp(stream), token))
            }
            #[cfg(unix)]
            RemoteTarget::UnixSocket(path) => {
                let stream = std::os::unix::net::UnixStream::connect(&path).map_err(|error| {
                    OpError::Failed(format!(
                        "cannot connect to the host at {}: {error}",
                        path.display()
                    ))
                })?;
                stream.set_read_timeout(Some(IO_TIMEOUT))?;
                stream.set_write_timeout(Some(IO_TIMEOUT))?;
                Ok((Self::Unix(stream), None))
            }
        }
    }

    fn try_clone(&self) -> io::Result<Self> {
        match self {
            Self::Tcp(stream) => stream.try_clone().map(Self::Tcp),
            #[cfg(unix)]
            Self::Unix(stream) => stream.try_clone().map(Self::Unix),
        }
    }

    fn shutdown(&self) {
        match self {
            Self::Tcp(stream) => {
                let _ = stream.shutdown(Shutdown::Both);
            }
            #[cfg(unix)]
            Self::Unix(stream) => {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.read(buf),
            #[cfg(unix)]
            Self::Unix(stream) => stream.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Tcp(stream) => stream.write(buf),
            #[cfg(unix)]
            Self::Unix(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Tcp(stream) => stream.flush(),
            #[cfg(unix)]
            Self::Unix(stream) => stream.flush(),
        }
    }
}

pub(super) struct NoiseIo {
    writer: Stream,
    frames: StdReceiver<Result<Vec<u8>, io::Error>>,
    pending: Arc<AtomicUsize>,
    current: Vec<u8>,
    offset: usize,
}

impl Read for NoiseIo {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.offset < self.current.len() {
                let available = &self.current[self.offset..];
                let count = available.len().min(buf.len());
                buf[..count].copy_from_slice(&available[..count]);
                self.offset += count;
                return Ok(count);
            }
            match self.frames.recv() {
                Ok(Ok(frame)) => {
                    self.pending.fetch_sub(1, Ordering::AcqRel);
                    self.current = frame;
                    self.offset = 0;
                }
                Ok(Err(error)) => {
                    self.pending.fetch_sub(1, Ordering::AcqRel);
                    return Err(error);
                }
                Err(_) => return Ok(0),
            }
        }
    }
}

impl Write for NoiseIo {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.writer.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

pub(super) enum NoiseEvent {
    Frame(Box<ClientFrame>),
    Wake,
}

pub(super) enum RawTransport {
    Plain {
        writer: Stream,
        reader: BufReader<Stream>,
        frames: FrameReader,
    },
    Noise {
        stream: Box<NoiseStream<NoiseIo>>,
        events: StdReceiver<NoiseEvent>,
        events_tx: StdSender<NoiseEvent>,
        pending: Arc<AtomicUsize>,
    },
}

pub(super) struct RawConnection {
    transport: RawTransport,
    shutdown: Stream,
    handshake_hash: Option<[u8; 32]>,
}

pub(super) enum OpenError {
    Auth(OpError),
    Transient(OpError),
}

impl OpenError {
    pub(super) fn is_terminal(&self) -> bool {
        matches!(self, Self::Auth(_))
    }

    pub(super) fn into_inner(self) -> OpError {
        match self {
            Self::Auth(error) | Self::Transient(error) => error,
        }
    }
}

fn is_auth_error(error: &OpError) -> bool {
    let (OpError::Invalid(message) | OpError::Failed(message)) = error else {
        return false;
    };
    let message = message.to_ascii_lowercase();
    ["token", "nonce", "paired", "revok", "unauthor", "auth"]
        .into_iter()
        .any(|needle| message.contains(needle))
}

fn classify_error(error: OpError) -> OpenError {
    if is_auth_error(&error) {
        OpenError::Auth(error)
    } else {
        OpenError::Transient(error)
    }
}

fn parse_server_hello(line: &str) -> Result<ServerHello, OpenError> {
    match decode_line::<ServerHello>(line) {
        Ok(hello) => {
            if hello.protocol != PROTOCOL_VERSION {
                return Err(OpenError::Transient(OpError::Invalid(format!(
                    "the host speaks protocol {}, expected {PROTOCOL_VERSION}",
                    hello.protocol
                ))));
            }
            Ok(hello)
        }
        Err(_) => match decode_line::<OpError>(line) {
            Ok(error) => Err(classify_error(error)),
            Err(_) => Err(OpenError::Transient(OpError::Failed(format!(
                "the host refused the session: {}",
                line.trim_end()
            )))),
        },
    }
}

fn read_noise_frame(stream: &mut Stream, buffer: &mut Vec<u8>) -> io::Result<Option<Vec<u8>>> {
    loop {
        if buffer.len() >= 2 {
            let length = usize::from(u16::from_be_bytes([buffer[0], buffer[1]]));
            let total = 2usize.saturating_add(length);
            if buffer.len() >= total {
                return Ok(Some(buffer.drain(..total).collect()));
            }
        }
        let mut chunk = [0u8; 4096];
        match stream.read(&mut chunk) {
            Ok(0) if buffer.is_empty() => return Ok(None),
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the host closed the connection inside a frame",
                ));
            }
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if is_timeout(&error) => {}
            Err(error) => return Err(error),
        }
    }
}

fn noise_reader_loop(
    mut reader: Stream,
    frames: &StdSender<Result<Vec<u8>, io::Error>>,
    events: &StdSender<NoiseEvent>,
    pending: &AtomicUsize,
) {
    let mut buffer = Vec::new();
    loop {
        let result = read_noise_frame(&mut reader, &mut buffer);
        let terminal = !matches!(result, Ok(Some(_)));
        let payload = match result {
            Ok(Some(frame)) => Ok(frame),
            Ok(None) => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the host closed the connection inside a frame",
            )),
            Err(error) => Err(error),
        };
        pending.fetch_add(1, Ordering::SeqCst);
        let sent = frames.send(payload);
        let _ = events.send(NoiseEvent::Wake);
        if sent.is_err() || terminal {
            return;
        }
    }
}

fn open_noise(
    stream: Stream,
    reader_stream: Stream,
    hello: &ClientHello,
    subscribe: &ClientFrame,
    keypair: &SigningKeypair,
    host_id: HostId,
) -> Result<(RawTransport, [u8; 32]), OpenError> {
    let (frames_tx, frames_rx) = mpsc::channel();
    let (events_tx, events_rx) = mpsc::channel();
    let pending = Arc::new(AtomicUsize::new(0));
    let frames_reader = frames_tx.clone();
    let events_reader = events_tx.clone();
    let pending_reader = Arc::clone(&pending);
    spawn_named("kg-ui-host-noise-reader", move || {
        noise_reader_loop(
            reader_stream,
            &frames_reader,
            &events_reader,
            &pending_reader,
        );
    })
    .map_err(|error| OpenError::Transient(error.into()))?;
    let io = NoiseIo {
        writer: stream,
        frames: frames_rx,
        pending: Arc::clone(&pending),
        current: Vec::new(),
        offset: 0,
    };
    let verifying = VerifyingPubkey::from_bytes(*host_id.as_pubkey_bytes());
    let expected_static = verifying.x25519_public_bytes().map_err(|error| {
        OpenError::Auth(OpError::Invalid(format!(
            "invalid pinned host key: {error}"
        )))
    })?;
    let mut noise = NoiseStream::connect_ik(io, keypair, &verifying).map_err(|error| {
        if error.kind() == io::ErrorKind::InvalidData {
            OpenError::Auth(OpError::Failed(format!("noise handshake failed: {error}")))
        } else {
            OpenError::Transient(error.into())
        }
    })?;
    if noise.remote_static() != Some(expected_static) {
        return Err(OpenError::Auth(OpError::Invalid(
            "the host key does not match the pinned host".into(),
        )));
    }
    noise
        .write_frame_line(hello)
        .map_err(|error| OpenError::Transient(error.into()))?;
    let line = noise
        .read_frame_line()
        .map_err(|error| OpenError::Transient(error.into()))?
        .ok_or_else(|| {
            OpenError::Transient(OpError::Failed(
                "the host closed the connection during the handshake".into(),
            ))
        })?;
    parse_server_hello(&line)?;
    noise
        .write_frame_line(subscribe)
        .map_err(|error| OpenError::Transient(error.into()))?;
    let handshake_hash = noise.handshake_hash();
    Ok((
        RawTransport::Noise {
            stream: Box::new(noise),
            events: events_rx,
            events_tx,
            pending,
        },
        handshake_hash,
    ))
}

pub(super) fn open(
    target: &RemoteTarget,
    config: &RemoteConfig,
) -> Result<RawConnection, OpenError> {
    let (stream, token) = Stream::connect(target.clone()).map_err(OpenError::Transient)?;
    let shutdown = stream
        .try_clone()
        .map_err(|error| OpenError::Transient(error.into()))?;
    let hello = ClientHello {
        protocol: PROTOCOL_VERSION,
        role: ClientRole::Ui,
        token,
        client: "kg-ui".into(),
        capabilities: Capabilities::default(),
    };
    let subscribe = ClientFrame::Subscribe {
        topics: config.topics.topics().to_vec(),
        since_seq: None,
    };
    match (config.signing_keypair.as_deref(), config.pinned_host) {
        (Some(keypair), Some(host_id)) => {
            let reader_stream = stream
                .try_clone()
                .map_err(|error| OpenError::Transient(error.into()))?;
            match open_noise(stream, reader_stream, &hello, &subscribe, keypair, host_id) {
                Ok((transport, handshake_hash)) => Ok(RawConnection {
                    transport,
                    shutdown,
                    handshake_hash: Some(handshake_hash),
                }),
                Err(error) => {
                    shutdown.shutdown();
                    Err(error)
                }
            }
        }
        (None, None) => {
            let reader_stream = stream
                .try_clone()
                .map_err(|error| OpenError::Transient(error.into()))?;
            let mut writer = stream;
            let mut reader = BufReader::new(reader_stream);
            let mut frames = FrameReader::new(MAX_FRAME_BYTES);
            write_frame_line(&mut writer, &hello)
                .map_err(|error| OpenError::Transient(error.into()))?;
            let line = frames
                .read_line(&mut reader)
                .map_err(|error| OpenError::Transient(error.into()))?
                .ok_or_else(|| {
                    OpenError::Transient(OpError::Failed(
                        "the host closed the connection during the handshake".into(),
                    ))
                })?;
            parse_server_hello(&line)?;
            write_frame_line(&mut writer, &subscribe)
                .map_err(|error| OpenError::Transient(error.into()))?;
            Ok(RawConnection {
                transport: RawTransport::Plain {
                    writer,
                    reader,
                    frames,
                },
                shutdown,
                handshake_hash: None,
            })
        }
        _ => Err(OpenError::Transient(OpError::Invalid(
            "remote identity needs both a signing keypair and a pinned host id".into(),
        ))),
    }
}

pub(crate) fn backoff_delay(attempt: u32, entropy: u64) -> Duration {
    let shift = attempt.min(20);
    let base = BACKOFF_START_MS
        .saturating_mul(1u64 << shift)
        .min(BACKOFF_MAX_MS);
    let low = base * 3 / 4;
    let high = (base + base / 4).min(BACKOFF_MAX_MS);
    let span = high.saturating_sub(low);
    let offset = if span == 0 {
        0
    } else {
        entropy % span.saturating_add(1)
    };
    Duration::from_millis(low.saturating_add(offset))
}

impl RemoteInner {
    pub(super) fn install_connection(self: &Arc<Self>, raw: RawConnection) -> Result<(), OpError> {
        let RawConnection {
            transport,
            shutdown,
            handshake_hash,
        } = raw;
        let link = self.link.fetch_add(1, Ordering::Relaxed);
        let (frames, receiver) = async_channel::bounded(OUTBOUND);
        let shutdown = Arc::new(shutdown);
        let connection = Connection::new(link, frames, {
            let shutdown = Arc::clone(&shutdown);
            move || shutdown.shutdown()
        });
        {
            let mut current = write_lock(&self.connection);
            if self.closed.load(Ordering::Acquire) {
                drop(current);
                connection.shutdown();
                return Err(OpError::Failed("the host connection is closed".into()));
            }
            if let Some(previous) = current.replace(connection) {
                previous.shutdown();
            }
        }
        *write_lock(&self.handshake_hash) = handshake_hash;
        self.set_connection_state(ConnectionState::Connected);
        self.touch_pong();
        self.reconnecting.store(false, Ordering::Release);
        if let Err(error) = self.spawn_transport(link, transport, receiver) {
            self.drop_connection(link, "could not start the host transport");
            self.reconnecting.store(true, Ordering::Release);
            return Err(OpError::Failed(format!(
                "could not start the host transport: {error}"
            )));
        }
        let keepalive_inner = Arc::clone(self);
        if let Err(error) = spawn_named("kg-ui-host-keepalive", move || {
            Keepalive {
                inner: keepalive_inner,
                link,
            }
            .run();
        }) {
            self.drop_connection(link, "could not start host keepalive");
            self.reconnecting.store(true, Ordering::Release);
            return Err(OpError::Failed(format!(
                "could not start host keepalive: {error}"
            )));
        }
        Ok(())
    }

    fn spawn_transport(
        self: &Arc<Self>,
        link: u64,
        transport: RawTransport,
        receiver: Receiver<ClientFrame>,
    ) -> io::Result<()> {
        match transport {
            RawTransport::Plain {
                writer: writer_stream,
                reader: reader_stream,
                frames: frame_reader,
            } => {
                let writer_inner = Arc::clone(self);
                spawn_named("kg-ui-host-writer", move || {
                    Writer {
                        inner: writer_inner,
                        link,
                        sink: writer_stream,
                        frames: receiver,
                    }
                    .run();
                })?;
                let reader_inner = Arc::clone(self);
                spawn_named("kg-ui-host-reader", move || {
                    Reader {
                        inner: reader_inner,
                        link,
                        source: reader_stream,
                        frames: frame_reader,
                    }
                    .run();
                })
            }
            RawTransport::Noise {
                stream,
                events,
                events_tx,
                pending,
            } => {
                spawn_named("kg-ui-host-noise-writer", move || {
                    while let Ok(frame) = receiver.recv_blocking() {
                        if events_tx.send(NoiseEvent::Frame(Box::new(frame))).is_err() {
                            return;
                        }
                    }
                })?;
                let runner_inner = Arc::clone(self);
                spawn_named("kg-ui-host-noise-reader", move || {
                    NoiseRunner {
                        inner: runner_inner,
                        link,
                        stream,
                        events,
                        pending,
                    }
                    .run();
                })
            }
        }
    }

    fn drop_connection(&self, link: u64, reason: &str) {
        let connection = {
            let mut current = write_lock(&self.connection);
            if current
                .as_ref()
                .is_some_and(|connection| connection.id == link)
            {
                current.take()
            } else {
                None
            }
        };
        let Some(connection) = connection else {
            return;
        };
        connection.shutdown();
        drop(connection);
        self.fail_pending(reason);
    }

    pub(super) fn disconnected(self: &Arc<Self>, link: u64, reason: &str) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        let connection = {
            let mut current = write_lock(&self.connection);
            if current
                .as_ref()
                .is_some_and(|connection| connection.id == link)
            {
                current.take()
            } else {
                return;
            }
        };
        let Some(connection) = connection else {
            return;
        };
        connection.shutdown();
        drop(connection);
        self.fail_pending(reason);
        self.mark_all_grids_dirty();
        self.reconnect_pending.store(true, Ordering::Release);
        self.clear_handshake_hash();
        self.set_connection_state(ConnectionState::Reconnecting);
        self.schedule_reconnect();
    }

    pub(super) fn close(&self, reason: &str) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        let connection = write_lock(&self.connection).take();
        if let Some(connection) = connection {
            connection.shutdown();
        }
        self.fail_pending(reason);
        self.clear_handshake_hash();
        self.set_connection_state(ConnectionState::Closed);
    }

    fn fail_pending(&self, reason: &str) {
        let replies: HashMap<u64, super::types::ReplySender> = {
            let mut pending = write_lock(&self.replies);
            std::mem::take(&mut *pending)
        };
        for (_, sender) in replies {
            let _ = sender.try_send(Err(OpError::Failed(reason.to_owned())));
        }
        let grids = {
            let mut pending = write_lock(&self.grids);
            std::mem::take(&mut *pending)
        };
        for (_, request) in grids {
            let _ = request
                .sender
                .try_send(Err(OpError::Failed(reason.to_owned())));
        }
    }

    fn schedule_reconnect(self: &Arc<Self>) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        if *super::types::read_lock(&self.connection_state) == ConnectionState::AuthFailed {
            return;
        }
        if self.reconnecting.swap(true, Ordering::AcqRel) {
            return;
        }
        let inner = Arc::clone(self);
        if spawn_named("kg-ui-host-reconnect", move || inner.reconnect_loop()).is_err() {
            self.reconnecting.store(false, Ordering::Release);
        }
    }

    fn reconnect_loop(self: Arc<Self>) {
        let mut attempt: u32 = 0;
        while !self.closed.load(Ordering::Acquire) {
            if *super::types::read_lock(&self.connection_state) == ConnectionState::AuthFailed {
                break;
            }
            let entropy = RandomState::new().build_hasher().finish();
            thread::sleep(backoff_delay(attempt, entropy));
            if self.closed.load(Ordering::Acquire) {
                break;
            }
            if *super::types::read_lock(&self.connection_state) == ConnectionState::AuthFailed {
                break;
            }
            match open(&self.target, &self.config) {
                Ok(raw) => {
                    if self.install_connection(raw).is_ok() {
                        return;
                    }
                }
                Err(error) if error.is_terminal() => {
                    self.reconnecting.store(false, Ordering::Release);
                    self.set_connection_state(ConnectionState::AuthFailed);
                    return;
                }
                Err(_) => {}
            }
            self.reconnecting.store(true, Ordering::Release);
            attempt = attempt.saturating_add(1);
        }
        self.reconnecting.store(false, Ordering::Release);
    }

    pub(super) fn link_is_current(&self, link: u64) -> bool {
        !self.closed.load(Ordering::Acquire)
            && super::types::read_lock(&self.connection)
                .as_ref()
                .is_some_and(|connection| connection.id == link)
    }

    pub(super) fn last_pong_elapsed(&self) -> Duration {
        super::types::read_lock(&self.last_pong).elapsed()
    }

    pub(super) fn try_send_on_link(&self, link: u64, frame: ClientFrame) -> bool {
        let current = super::types::read_lock(&self.connection);
        let Some(connection) = current.as_ref().filter(|connection| connection.id == link) else {
            return false;
        };
        match connection.frames.try_send(frame) {
            Ok(()) | Err(async_channel::TrySendError::Full(_)) => true,
            Err(async_channel::TrySendError::Closed(_)) => false,
        }
    }
}

fn spawn_named(name: &str, run: impl FnOnce() + Send + 'static) -> io::Result<()> {
    thread::Builder::new()
        .name(name.into())
        .spawn(run)
        .map(|_| ())
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

struct Writer {
    inner: Arc<RemoteInner>,
    link: u64,
    sink: Stream,
    frames: Receiver<ClientFrame>,
}

impl Writer {
    fn run(mut self) {
        while let Ok(frame) = self.frames.recv_blocking() {
            if let Err(error) = write_frame_line(&mut self.sink, &frame) {
                self.inner
                    .disconnected(self.link, &format!("could not write to the host: {error}"));
                return;
            }
        }
    }
}

struct Reader {
    inner: Arc<RemoteInner>,
    link: u64,
    source: BufReader<Stream>,
    frames: FrameReader,
}

impl Reader {
    fn run(mut self) {
        loop {
            if !self.inner.link_is_current(self.link) {
                return;
            }
            match self.frames.read_line(&mut self.source) {
                Ok(Some(line)) => match decode_line::<HostFrame>(&line) {
                    Ok(frame) => self.inner.handle_frame(frame),
                    Err(error) => {
                        self.inner.disconnected(
                            self.link,
                            &format!("the host sent an invalid frame: {error}"),
                        );
                        return;
                    }
                },
                Ok(None) => {
                    self.inner
                        .disconnected(self.link, "the host closed the connection");
                    return;
                }
                Err(error) if is_timeout(&error) => {
                    if self.inner.closed.load(Ordering::Acquire) {
                        return;
                    }
                }
                Err(error) => {
                    self.inner
                        .disconnected(self.link, &format!("could not read from the host: {error}"));
                    return;
                }
            }
        }
    }
}

struct NoiseRunner {
    inner: Arc<RemoteInner>,
    link: u64,
    stream: Box<NoiseStream<NoiseIo>>,
    events: StdReceiver<NoiseEvent>,
    pending: Arc<AtomicUsize>,
}

impl NoiseRunner {
    fn run(mut self) {
        loop {
            if !self.inner.link_is_current(self.link) {
                return;
            }
            match self.events.recv() {
                Ok(NoiseEvent::Frame(frame)) => {
                    if let Err(error) = self.stream.write_frame_line(frame.as_ref()) {
                        self.inner.disconnected(
                            self.link,
                            &format!("could not write to the host: {error}"),
                        );
                        return;
                    }
                }
                Ok(NoiseEvent::Wake) => {
                    if self.pending.load(Ordering::Acquire) == 0 {
                        continue;
                    }
                    match self.stream.read_frame_line() {
                        Ok(Some(line)) => match decode_line::<HostFrame>(&line) {
                            Ok(frame) => self.inner.handle_frame(frame),
                            Err(error) => {
                                self.inner.disconnected(
                                    self.link,
                                    &format!("the host sent an invalid frame: {error}"),
                                );
                                return;
                            }
                        },
                        Ok(None) => {
                            self.inner
                                .disconnected(self.link, "the host closed the connection");
                            return;
                        }
                        Err(error) if is_timeout(&error) => {}
                        Err(error) => {
                            self.inner.disconnected(
                                self.link,
                                &format!("could not read from the host: {error}"),
                            );
                            return;
                        }
                    }
                }
                Err(_) => return,
            }
        }
    }
}

struct Keepalive {
    inner: Arc<RemoteInner>,
    link: u64,
}

impl Keepalive {
    fn run(self) {
        let mut seq: u64 = 1;
        let mut next_ping = Instant::now() + PING_INTERVAL;
        loop {
            if !self.inner.link_is_current(self.link) {
                return;
            }
            if self.inner.last_pong_elapsed() >= DEAD_PEER_TIMEOUT {
                self.inner
                    .disconnected(self.link, "the host stopped answering keepalive pings");
                return;
            }
            let now = Instant::now();
            if now >= next_ping {
                if !self
                    .inner
                    .try_send_on_link(self.link, ClientFrame::Ping { seq })
                {
                    return;
                }
                seq = seq.saturating_add(1);
                next_ping = now + PING_INTERVAL;
            }
            thread::sleep(Duration::from_millis(200));
        }
    }
}
