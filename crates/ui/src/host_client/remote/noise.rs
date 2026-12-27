use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver as StdReceiver, Sender as StdSender};
use std::thread;
use std::time::{Duration, Instant};

use kg_domain::OpError;
use kg_protocol::{
    ClientFrame, ClientHello, HostFrame, HostId, NoiseStream, PROTOCOL_VERSION, ServerHello,
    SigningKeypair, VerifyingPubkey, decode_line,
};

use super::types::{RemoteInner, RemoteTarget};

const IO_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) enum Stream {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(std::os::unix::net::UnixStream),
}

impl Stream {
    pub(super) fn connect(target: RemoteTarget) -> Result<(Self, Option<String>), OpError> {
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

    pub(super) fn try_clone(&self) -> io::Result<Self> {
        match self {
            Self::Tcp(stream) => stream.try_clone().map(Self::Tcp),
            #[cfg(unix)]
            Self::Unix(stream) => stream.try_clone().map(Self::Unix),
        }
    }

    pub(super) fn shutdown(&self) {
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
    deadline: Instant,
    handshaking: Arc<AtomicBool>,
}

impl NoiseIo {
    fn handshake_timeout() -> io::Error {
        io::Error::new(io::ErrorKind::TimedOut, "the host handshake timed out")
    }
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
            let received = if self.handshaking.load(Ordering::Acquire) {
                let remaining = self
                    .deadline
                    .checked_duration_since(Instant::now())
                    .ok_or_else(Self::handshake_timeout)?;
                match self.frames.recv_timeout(remaining) {
                    Ok(frame) => Ok(frame),
                    Err(mpsc::RecvTimeoutError::Timeout) => return Err(Self::handshake_timeout()),
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(0),
                }
            } else {
                self.frames.recv().map_err(|_| ())
            };
            match received {
                Ok(Ok(frame)) => {
                    self.pending.fetch_sub(1, Ordering::AcqRel);
                    self.current = frame;
                    self.offset = 0;
                }
                Ok(Err(error)) => {
                    self.pending.fetch_sub(1, Ordering::AcqRel);
                    return Err(error);
                }
                Err(()) => return Ok(0),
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

pub(super) struct NoiseTransport {
    pub(super) stream: Box<NoiseStream<NoiseIo>>,
    pub(super) events: StdReceiver<NoiseEvent>,
    pub(super) events_tx: StdSender<NoiseEvent>,
    pub(super) pending: Arc<AtomicUsize>,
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

pub(super) fn parse_server_hello(line: &str) -> Result<ServerHello, OpenError> {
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

pub(super) fn open_noise(
    stream: Stream,
    reader_stream: Stream,
    hello: &ClientHello,
    subscribe: &ClientFrame,
    keypair: &SigningKeypair,
    host_id: HostId,
) -> Result<(NoiseTransport, [u8; 32]), OpenError> {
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
    let handshaking = Arc::new(AtomicBool::new(true));
    let io = NoiseIo {
        writer: stream,
        frames: frames_rx,
        pending: Arc::clone(&pending),
        current: Vec::new(),
        offset: 0,
        deadline: Instant::now() + IO_TIMEOUT,
        handshaking: Arc::clone(&handshaking),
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
    handshaking.store(false, Ordering::Release);
    let handshake_hash = noise.handshake_hash();
    Ok((
        NoiseTransport {
            stream: Box::new(noise),
            events: events_rx,
            events_tx,
            pending,
        },
        handshake_hash,
    ))
}

pub(super) fn spawn_named(name: &str, run: impl FnOnce() + Send + 'static) -> io::Result<()> {
    thread::Builder::new()
        .name(name.into())
        .spawn(run)
        .map(|_| ())
}

pub(super) fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

pub(super) struct NoiseRunner {
    pub(super) inner: Arc<RemoteInner>,
    pub(super) link: u64,
    pub(super) stream: Box<NoiseStream<NoiseIo>>,
    pub(super) events: StdReceiver<NoiseEvent>,
    pub(super) pending: Arc<AtomicUsize>,
}

impl NoiseRunner {
    pub(super) fn run(mut self) {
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

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use kg_protocol::{
        Capabilities, ClientFrame, ClientHello, ClientRole, PROTOCOL_VERSION, SigningKeypair,
    };

    use super::{IO_TIMEOUT, OpenError, Stream, open_noise};

    #[test]
    fn noise_handshake_times_out_on_a_stalled_peer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let peer = std::thread::spawn(move || {
            let _stalled = listener.accept().unwrap();
            let _ = release_rx.recv();
        });
        let tcp = std::net::TcpStream::connect(addr).unwrap();
        tcp.set_nodelay(true).unwrap();
        tcp.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
        tcp.set_write_timeout(Some(IO_TIMEOUT)).unwrap();
        let reader = Stream::Tcp(tcp.try_clone().unwrap());
        let shutdown = Stream::Tcp(tcp.try_clone().unwrap());
        let stream = Stream::Tcp(tcp);
        let hello = ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Ui,
            token: None,
            client: "kg-ui".into(),
            capabilities: Capabilities::default(),
        };
        let subscribe = ClientFrame::Subscribe {
            topics: Vec::new(),
            since_seq: None,
        };
        let device = SigningKeypair::from_seed([31u8; 32]);
        let host = SigningKeypair::from_seed([32u8; 32])
            .verifying_key()
            .host_id();
        let started = Instant::now();
        let result = open_noise(stream, reader, &hello, &subscribe, &device, host);
        let elapsed = started.elapsed();
        shutdown.shutdown();
        release_tx.send(()).unwrap();
        peer.join().unwrap();
        assert!(matches!(result, Err(OpenError::Transient(_))));
        assert!(elapsed >= Duration::from_secs(4));
        assert!(elapsed < IO_TIMEOUT + Duration::from_secs(2));
    }
}
