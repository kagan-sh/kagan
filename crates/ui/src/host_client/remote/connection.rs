use std::collections::HashMap;
use std::io::{self, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use kg_domain::OpError;
use kg_protocol::{
    Capabilities, ClientFrame, ClientHello, ClientRole, HostFrame, PROTOCOL_VERSION, ServerHello,
    Topic, decode_line, read_frame_line, write_frame_line,
};

use super::{OUTBOUND, RemoteInner, RemoteTarget, write_lock};

const IO_TIMEOUT: Duration = Duration::from_secs(5);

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

pub(super) struct RawConnection {
    pub(super) writer: Stream,
    pub(super) reader: BufReader<Stream>,
    pub(super) shutdown: Stream,
}

pub(super) fn open(target: &RemoteTarget) -> Result<RawConnection, OpError> {
    let (mut writer, token) = Stream::connect(target.clone())?;
    let mut reader = BufReader::new(writer.try_clone()?);
    let shutdown = writer.try_clone()?;
    write_frame_line(
        &mut writer,
        &ClientHello {
            protocol: PROTOCOL_VERSION,
            role: ClientRole::Ui,
            token,
            client: "kg-ui".into(),
            capabilities: Capabilities::default(),
        },
    )?;
    let line = read_frame_line(&mut reader)?.ok_or_else(|| {
        OpError::Failed("the host closed the connection during the handshake".into())
    })?;
    let hello: ServerHello = match decode_line(&line) {
        Ok(hello) => hello,
        Err(_) => match decode_line::<OpError>(&line) {
            Ok(error) => return Err(error),
            Err(_) => {
                return Err(OpError::Failed(format!(
                    "the host refused the session: {}",
                    line.trim_end()
                )));
            }
        },
    };
    if hello.protocol != PROTOCOL_VERSION {
        return Err(OpError::Invalid(format!(
            "the host speaks protocol {}, expected {PROTOCOL_VERSION}",
            hello.protocol
        )));
    }
    write_frame_line(
        &mut writer,
        &ClientFrame::Subscribe {
            topics: vec![Topic::Workspace, Topic::Interactions],
            since_seq: None,
        },
    )?;
    Ok(RawConnection {
        writer,
        reader,
        shutdown,
    })
}

pub(super) struct Connection {
    pub(super) id: u64,
    stream: Stream,
    pub(super) frames: Sender<ClientFrame>,
}

impl Connection {
    pub(super) fn shutdown(&self) {
        self.stream.shutdown();
    }
}

impl RemoteInner {
    pub(super) fn install_connection(self: &Arc<Self>, raw: RawConnection) -> Result<(), OpError> {
        let RawConnection {
            writer,
            reader,
            shutdown,
        } = raw;
        let link = self.link.fetch_add(1, Ordering::Relaxed);
        let (frames, receiver) = async_channel::bounded(OUTBOUND);
        {
            let mut connection = write_lock(&self.connection);
            if self.closed.load(Ordering::Acquire) {
                shutdown.shutdown();
                return Err(OpError::Failed("the host connection is closed".into()));
            }
            *connection = Some(Connection {
                id: link,
                stream: shutdown,
                frames,
            });
        }
        self.reconnecting.store(false, Ordering::Release);
        let writer_inner = Arc::clone(self);
        if let Err(error) = spawn_named("kg-ui-host-writer", move || {
            Writer {
                inner: writer_inner,
                link,
                stream: writer,
                frames: receiver,
            }
            .run();
        }) {
            self.drop_connection(link, "could not start the host writer");
            self.reconnecting.store(true, Ordering::Release);
            return Err(OpError::Failed(format!(
                "could not start the host writer: {error}"
            )));
        }
        let reader_inner = Arc::clone(self);
        if let Err(error) = spawn_named("kg-ui-host-reader", move || {
            Reader {
                inner: reader_inner,
                link,
                stream: reader,
            }
            .run();
        }) {
            self.drop_connection(link, "could not start the host reader");
            self.reconnecting.store(true, Ordering::Release);
            return Err(OpError::Failed(format!(
                "could not start the host reader: {error}"
            )));
        }
        Ok(())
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
    }

    fn fail_pending(&self, reason: &str) {
        let replies: HashMap<u64, Sender<Result<kg_domain::OpResult, OpError>>> = {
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
        if self.reconnecting.swap(true, Ordering::AcqRel) {
            return;
        }
        let inner = Arc::clone(self);
        if spawn_named("kg-ui-host-reconnect", move || inner.reconnect_loop()).is_err() {
            self.reconnecting.store(false, Ordering::Release);
        }
    }

    fn reconnect_loop(self: Arc<Self>) {
        let mut delay = Duration::from_millis(100);
        while !self.closed.load(Ordering::Acquire) {
            thread::sleep(delay);
            if self.closed.load(Ordering::Acquire) {
                break;
            }
            if open(&self.target)
                .and_then(|raw| self.install_connection(raw))
                .is_ok()
            {
                return;
            }
            self.reconnecting.store(true, Ordering::Release);
            delay = (delay * 2).min(Duration::from_millis(1000));
        }
        self.reconnecting.store(false, Ordering::Release);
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
    stream: Stream,
    frames: Receiver<ClientFrame>,
}

impl Writer {
    fn run(mut self) {
        while let Ok(frame) = self.frames.recv_blocking() {
            if let Err(error) = write_frame_line(&mut self.stream, &frame) {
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
    stream: BufReader<Stream>,
}

impl Reader {
    fn run(mut self) {
        loop {
            match read_frame_line(&mut self.stream) {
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
