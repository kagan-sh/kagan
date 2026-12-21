use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;

use async_channel::{Receiver, Sender, TrySendError};
use gpui::{App, AppContext as _, Task};
use kg_core::{CoreEvent, CoreEventBus, CoreEventSubscription, WorkspaceSnapshot};
use kg_domain::{
    Environment, Op, OpError, OpResult, PendingInteractionId, Project, Thread, ThreadId,
};
use kg_protocol::{
    AnswerTarget, ClientFrame, ClientHello, ClientRole, GridSnapshot, HostEvent, HostFrame,
    MAX_FRAME_BYTES, PROTOCOL_VERSION, ServerHello, Topic, decode_line, encode_line,
};
use serde::Serialize;
use serde_json::Value;

const OUTBOUND: usize = 64;

type ReplySender = Sender<Result<OpResult, OpError>>;
type ReplyMap = RwLock<HashMap<u64, ReplySender>>;
type GridSender = Sender<Result<Option<GridSnapshot>, OpError>>;
type GridMap = RwLock<HashMap<u64, GridSender>>;

#[derive(Clone, PartialEq, Eq)]
pub enum RemoteTarget {
    Loopback {
        addr: SocketAddr,
        token: Option<String>,
    },
    #[cfg(unix)]
    UnixSocket(std::path::PathBuf),
}

impl fmt::Debug for RemoteTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Loopback { addr, token } => f
                .debug_struct("Loopback")
                .field("addr", addr)
                .field("token", &token.as_ref().map(|_| "<redacted>"))
                .finish(),
            #[cfg(unix)]
            Self::UnixSocket(path) => f.debug_tuple("UnixSocket").field(path).finish(),
        }
    }
}

enum Stream {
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
                let stream = TcpStream::connect(addr).map_err(|error| {
                    OpError::Failed(format!("cannot connect to the host at {addr}: {error}"))
                })?;
                stream.set_nodelay(true)?;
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

fn read_lock<T>(lock: &RwLock<T>) -> std::sync::RwLockReadGuard<'_, T> {
    let Ok(guard) = lock.read() else {
        panic!("remote host client read lock poisoned");
    };
    guard
}

fn write_lock<T>(lock: &RwLock<T>) -> std::sync::RwLockWriteGuard<'_, T> {
    let Ok(guard) = lock.write() else {
        panic!("remote host client write lock poisoned");
    };
    guard
}

pub(super) fn read_frame_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    let limit = MAX_FRAME_BYTES + 2;
    let mut bytes = Vec::new();
    loop {
        let buf = match reader.fill_buf() {
            Ok(buf) => buf,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if buf.is_empty() {
            if bytes.is_empty() {
                return Ok(None);
            }
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the host closed the connection inside a frame",
            ));
        }
        let (take, ended) = match buf.iter().position(|byte| *byte == b'\n') {
            Some(index) => (index + 1, true),
            None => (buf.len(), false),
        };
        if bytes.len() + take > limit {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the host frame is over the size limit",
            ));
        }
        bytes.extend_from_slice(&buf[..take]);
        reader.consume(take);
        if ended {
            return String::from_utf8(bytes)
                .map(Some)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error));
        }
    }
}

fn write_json_line(writer: &mut impl Write, frame: &impl Serialize) -> io::Result<()> {
    let mut line = encode_line(frame)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    line.push('\n');
    writer.write_all(line.as_bytes())?;
    writer.flush()
}

struct RemoteInner {
    snapshot: RwLock<Arc<WorkspaceSnapshot>>,
    bus: CoreEventBus,
    writer: Sender<ClientFrame>,
    next_id: AtomicU64,
    replies: ReplyMap,
    grids: GridMap,
    stream: Stream,
}

impl RemoteInner {
    fn snapshot(&self) -> Arc<WorkspaceSnapshot> {
        Arc::clone(&read_lock(&self.snapshot))
    }

    fn apply_snapshot(
        &self,
        generation: u64,
        projects: Vec<Project>,
        threads: Vec<Thread>,
        environments: Vec<Environment>,
    ) {
        *write_lock(&self.snapshot) = Arc::new(WorkspaceSnapshot {
            generation,
            projects,
            environments,
            threads,
            sections: Vec::new(),
            saved_programs: Vec::new(),
        });
        let _ = self.bus.publish(CoreEvent::WorkspaceChanged { generation });
    }

    fn send_request<T: Send + 'static>(
        &self,
        pending: &RwLock<HashMap<u64, Sender<Result<T, OpError>>>>,
        frame: impl FnOnce(u64) -> ClientFrame,
    ) -> Result<Receiver<Result<T, OpError>>, OpError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = async_channel::bounded(1);
        write_lock(pending).insert(id, sender);
        if let Err(error) = self.writer.try_send(frame(id)) {
            write_lock(pending).remove(&id);
            return Err(match error {
                TrySendError::Full(_) => {
                    OpError::Full("too many host requests are in flight".into())
                }
                TrySendError::Closed(_) => OpError::Failed("the host connection is closed".into()),
            });
        }
        Ok(receiver)
    }

    fn close(&self, reason: &str) {
        self.stream.shutdown();
        self.writer.close();
        let replies = {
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
        for (_, sender) in grids {
            let _ = sender.try_send(Err(OpError::Failed(reason.to_owned())));
        }
    }

    fn handle_frame(&self, frame: HostFrame) {
        match frame {
            HostFrame::Reply { id, result } => {
                if let Some(sender) = write_lock(&self.replies).remove(&id) {
                    let result: Result<Box<OpResult>, OpError> = result.into();
                    let _ = sender.try_send(result.map(|result| *result));
                }
            }
            HostFrame::Grid { id, grid } => {
                if let Some(sender) = write_lock(&self.grids).remove(&id) {
                    let _ = sender.try_send(Ok(grid));
                }
            }
            HostFrame::Snapshot {
                generation,
                projects,
                threads,
                environments,
                pending: _,
            } => self.apply_snapshot(generation, projects, threads, environments),
            HostFrame::Event(event) => self.handle_event(event),
            HostFrame::Waiting { .. } => {}
        }
    }

    fn handle_event(&self, event: HostEvent) {
        match event {
            HostEvent::WorkspaceChanged {
                generation,
                projects,
                threads,
                environments,
            } => self.apply_snapshot(generation, projects, threads, environments),
            HostEvent::ThreadEvent { thread_id, event } => {
                let project_id = read_lock(&self.snapshot)
                    .threads
                    .iter()
                    .find(|thread| thread.id == thread_id)
                    .map(|thread| thread.project_id.clone());
                if let Some(project_id) = project_id {
                    let _ = self
                        .bus
                        .publish(CoreEvent::ThreadEvent { project_id, event });
                }
            }
            HostEvent::ScreenDirty { thread_id } => {
                let _ = self.bus.publish(CoreEvent::ScreenDirty {
                    thread_id,
                    extra: None,
                });
            }
            HostEvent::PendingChanged { pending: _ } => {
                let generation = read_lock(&self.snapshot).generation;
                let _ = self.bus.publish(CoreEvent::WorkspaceChanged { generation });
            }
            HostEvent::UiJob { .. } => {}
        }
    }
}

struct Writer {
    inner: Arc<RemoteInner>,
    stream: Stream,
    frames: Receiver<ClientFrame>,
}

impl Writer {
    fn run(mut self) {
        while let Ok(frame) = self.frames.recv_blocking() {
            if let Err(error) = write_json_line(&mut self.stream, &frame) {
                self.inner
                    .close(&format!("could not write to the host: {error}"));
                return;
            }
        }
        self.stream.shutdown();
    }
}

struct Reader {
    inner: Arc<RemoteInner>,
    stream: BufReader<Stream>,
}

impl Reader {
    fn run(mut self) {
        loop {
            match read_frame_line(&mut self.stream) {
                Ok(Some(line)) => match decode_line::<HostFrame>(&line) {
                    Ok(frame) => self.inner.handle_frame(frame),
                    Err(error) => {
                        self.inner
                            .close(&format!("the host sent an invalid frame: {error}"));
                        return;
                    }
                },
                Ok(None) => {
                    self.inner.close("the host closed the connection");
                    return;
                }
                Err(error) => {
                    self.inner
                        .close(&format!("could not read from the host: {error}"));
                    return;
                }
            }
        }
    }
}

async fn wait_for<T>(receiver: Receiver<Result<T, OpError>>) -> Result<T, OpError> {
    match receiver.recv().await {
        Ok(result) => result,
        Err(_) => Err(OpError::Failed("the host connection is closed".into())),
    }
}

struct RemoteHandle {
    inner: Arc<RemoteInner>,
}

impl Drop for RemoteHandle {
    fn drop(&mut self) {
        self.inner.close("the host connection was closed");
    }
}

#[derive(Clone)]
pub struct RemoteHostClient {
    handle: Arc<RemoteHandle>,
}

impl fmt::Debug for RemoteHostClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteHostClient").finish_non_exhaustive()
    }
}

impl RemoteHostClient {
    #[doc = "# Errors\n\nReturns an error when the target is not loopback, the connection fails, or the handshake fails."]
    pub fn connect(target: RemoteTarget) -> Result<Self, OpError> {
        let (stream, token) = Stream::connect(target)?;
        let mut writer_stream = stream.try_clone()?;
        let mut reader = BufReader::new(stream.try_clone()?);
        write_json_line(
            &mut writer_stream,
            &ClientHello {
                protocol: PROTOCOL_VERSION,
                role: ClientRole::Ui,
                token,
                client: "kg-ui".into(),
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
        write_json_line(
            &mut writer_stream,
            &ClientFrame::Subscribe {
                topics: vec![Topic::Workspace, Topic::Interactions],
                since_seq: None,
            },
        )?;
        let (frames, receiver) = async_channel::bounded(OUTBOUND);
        let inner = Arc::new(RemoteInner {
            snapshot: RwLock::new(Arc::new(WorkspaceSnapshot {
                generation: 0,
                projects: Vec::new(),
                environments: Vec::new(),
                threads: Vec::new(),
                sections: Vec::new(),
                saved_programs: Vec::new(),
            })),
            bus: CoreEventBus::default(),
            writer: frames,
            next_id: AtomicU64::new(1),
            replies: RwLock::new(HashMap::new()),
            grids: RwLock::new(HashMap::new()),
            stream,
        });
        let writer_inner = Arc::clone(&inner);
        thread::Builder::new()
            .name("kg-ui-host-writer".into())
            .spawn(move || {
                Writer {
                    inner: writer_inner,
                    stream: writer_stream,
                    frames: receiver,
                }
                .run();
            })
            .map_err(|error| {
                OpError::Failed(format!("could not start the host writer: {error}"))
            })?;
        let reader_inner = Arc::clone(&inner);
        if let Err(error) = thread::Builder::new()
            .name("kg-ui-host-reader".into())
            .spawn(move || {
                Reader {
                    inner: reader_inner,
                    stream: reader,
                }
                .run();
            })
        {
            inner.close("could not start the host reader");
            return Err(OpError::Failed(format!(
                "could not start the host reader: {error}"
            )));
        }
        Ok(Self {
            handle: Arc::new(RemoteHandle { inner }),
        })
    }

    #[must_use]
    pub fn snapshot(&self) -> Arc<WorkspaceSnapshot> {
        self.handle.inner.snapshot()
    }

    #[must_use]
    pub fn subscribe_events(&self) -> CoreEventSubscription {
        self.handle.inner.bus.subscribe()
    }

    pub fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        let receiver: Receiver<Result<OpResult, OpError>> =
            match self
                .handle
                .inner
                .send_request(&self.handle.inner.replies, |id| ClientFrame::Dispatch {
                    id,
                    op: Box::new(op),
                }) {
                Ok(receiver) => receiver,
                Err(error) => return Task::ready(Err(error)),
            };
        cx.background_spawn(wait_for(receiver))
    }

    pub fn answer(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: BTreeMap<String, Value>,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        self.person_answer(
            AnswerTarget::Thread {
                thread_id: thread_id.clone(),
                interaction_id,
            },
            option_id,
            fields,
            cx,
        )
    }

    pub fn answer_standalone(
        &self,
        interaction_id: PendingInteractionId,
        option_id: String,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        self.person_answer(
            AnswerTarget::Standalone { interaction_id },
            option_id,
            BTreeMap::new(),
            cx,
        )
    }

    fn person_answer(
        &self,
        target: AnswerTarget,
        option_id: String,
        fields: BTreeMap<String, Value>,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        let receiver: Receiver<Result<OpResult, OpError>> =
            match self
                .handle
                .inner
                .send_request(&self.handle.inner.replies, |id| ClientFrame::PersonAnswer {
                    id,
                    target,
                    option_id,
                    fields,
                }) {
                Ok(receiver) => receiver,
                Err(error) => return Task::ready(Err(error)),
            };
        cx.background_spawn(wait_for(receiver))
    }

    pub fn grid_snapshot(
        &self,
        thread_id: &ThreadId,
        cx: &mut App,
    ) -> Task<Result<Option<GridSnapshot>, OpError>> {
        let thread_id = thread_id.clone();
        let receiver: Receiver<Result<Option<GridSnapshot>, OpError>> = match self
            .handle
            .inner
            .send_request(&self.handle.inner.grids, |id| ClientFrame::Grid {
                id,
                thread_id,
            }) {
            Ok(receiver) => receiver,
            Err(error) => return Task::ready(Err(error)),
        };
        cx.background_spawn(wait_for(receiver))
    }
}
