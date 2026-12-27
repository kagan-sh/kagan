use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher as _, Hasher as _};
use std::io::{self, BufReader};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use kg_domain::OpError;
use kg_protocol::{
    Capabilities, ClientFrame, ClientHello, ClientRole, FrameReader, HostFrame, MAX_FRAME_BYTES,
    PROTOCOL_VERSION, decode_line, write_frame_line,
};

pub(super) use super::noise::OpenError;
use super::noise::{
    NoiseEvent, NoiseRunner, NoiseTransport, Stream, is_timeout, open_noise, parse_server_hello,
    spawn_named,
};
use super::types::{
    Connection, ConnectionState, OUTBOUND, RemoteConfig, RemoteInner, RemoteTarget, write_lock,
};

const PING_INTERVAL: Duration = Duration::from_secs(15);
const DEAD_PEER_TIMEOUT: Duration = Duration::from_secs(30);
const BACKOFF_START_MS: u64 = 100;
const BACKOFF_MAX_MS: u64 = 15_000;

pub(super) enum RawTransport {
    Plain {
        writer: Stream,
        reader: BufReader<Stream>,
        frames: FrameReader,
    },
    Noise(NoiseTransport),
}

pub(super) struct RawConnection {
    transport: RawTransport,
    shutdown: Stream,
    handshake_hash: Option<[u8; 32]>,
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
                Ok((noise, handshake_hash)) => Ok(RawConnection {
                    transport: RawTransport::Noise(noise),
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
            RawTransport::Noise(NoiseTransport {
                stream,
                events,
                events_tx,
                pending,
            }) => {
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
