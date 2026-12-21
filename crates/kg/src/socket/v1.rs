use std::{
    collections::{BTreeMap, HashSet},
    io::{self, BufReader, BufWriter, Write as _},
    net::TcpStream,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use async_channel::{Receiver, Sender, TrySendError};
use futures::{
    executor::block_on,
    future::{Either, select},
    pin_mut,
};
use kg_core::{CoreEvent, CoreEventItem, CoreEventSubscription, WorkspaceSnapshot};
use kg_domain::{Op, OpError, OpResult, PendingInteraction, ThreadId};
use kg_protocol::{
    AnswerTarget, ClientFrame, ClientHello, ClientRole, FrameResult, GridSnapshot, HostFrame,
    PROTOCOL_VERSION, ServerHello, Topic, decode_line, encode_line, read_frame_line,
    write_frame_line,
};
use serde::Serialize;
use serde_json::Value;

use super::host_listener::HostToken;

pub(crate) mod transport;
mod wire;
pub(crate) use transport::Conn;
use wire::{WireEvent, WireFrame};

const OUTBOUND: usize = 32;
const MAX_IN_FLIGHT: usize = 32;
const MAX_TOPICS: usize = 1024;
const SCREEN_TICK: Duration = Duration::from_millis(33);

#[derive(Clone, Debug)]
pub(crate) struct HostSnapshot {
    pub(crate) workspace: Arc<WorkspaceSnapshot>,
    pub(crate) pending: Vec<PendingInteraction>,
}

pub(crate) trait Host: Send + Sync + 'static {
    fn hello(&self) -> ServerHello;
    fn snapshot(&self) -> Result<HostSnapshot, OpError>;
    fn subscribe(&self) -> Result<CoreEventSubscription, OpError>;
    fn dispatch(
        &self,
        op: Op,
        gone: &Receiver<()>,
        waiting: &mut dyn FnMut(&str),
    ) -> Result<OpResult, OpError>;
    fn grid(&self, thread_id: &ThreadId) -> Option<GridSnapshot>;
    fn answer(
        &self,
        target: AnswerTarget,
        option_id: String,
        fields: BTreeMap<String, Value>,
    ) -> Result<OpResult, OpError>;
    fn ui_reply(&self, job_id: u64, result: FrameResult<Value>) -> Result<OpResult, OpError>;
}

pub(crate) fn serve(
    conn: Conn,
    mut reader: BufReader<Conn>,
    hello: &ClientHello,
    host: &Arc<dyn Host>,
    token: Option<&HostToken>,
) -> io::Result<()> {
    if hello.protocol != PROTOCOL_VERSION {
        return refuse(
            &conn,
            format!(
                "unsupported protocol {}; this host speaks {PROTOCOL_VERSION}",
                hello.protocol
            ),
        );
    }
    if let Some(token) = token
        && !token.matches(hello.token.as_deref())
    {
        return refuse(&conn, "invalid host token".into());
    }
    let events = host
        .subscribe()
        .map_err(|error| io::Error::other(error.to_string()))?;
    write_frame_line(&mut conn.clone(), &host.hello())?;
    let (present, gone) = async_channel::bounded::<()>(1);
    let (event_stop, event_stop_rx) = async_channel::bounded::<()>(1);
    let (frames_tx, frames_rx) = async_channel::bounded::<String>(OUTBOUND);
    let session = Arc::new(Session {
        conn,
        frames_tx,
        frames_rx: frames_rx.clone(),
        closed: AtomicBool::new(false),
        present: Mutex::new(Some(present)),
        event_stop: Mutex::new(Some(event_stop)),
        gone,
        topics: Mutex::new(Topics::default()),
        dirty: Arc::new(DirtyScreens::new()),
        in_flight: AtomicUsize::new(0),
    });
    spawn_writer(Arc::clone(&session), frames_rx.clone());
    session.dirty.clone().start(Arc::clone(&session));
    spawn_events(
        Arc::clone(&session),
        Arc::clone(host),
        events,
        event_stop_rx,
    );
    let result = read_frames(&session, &mut reader, host, hello);
    session.disconnect();
    result
}

pub(crate) fn accept(
    conn: Conn,
    host: &Arc<dyn Host>,
    token: Option<&HostToken>,
) -> io::Result<()> {
    let mut reader = BufReader::new(conn.clone());
    let line = match read_frame_line(&mut reader) {
        Ok(Some(line)) => line,
        Ok(None) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            return refuse(&conn, error.to_string());
        }
        Err(error) => return Err(error),
    };
    let hello = match decode_line::<ClientHello>(&line) {
        Ok(hello) => hello,
        Err(error) => return refuse(&conn, error.to_string()),
    };
    serve(conn, reader, &hello, host, token)
}

pub(crate) fn accept_tcp(
    stream: TcpStream,
    host: &Arc<dyn Host>,
    token: &HostToken,
) -> io::Result<()> {
    stream.set_nodelay(true)?;
    accept(Conn::tcp(stream), host, Some(token))
}

#[derive(Default)]
struct Topics {
    events: HashSet<Topic>,
    screens: HashSet<ThreadId>,
}

impl Topics {
    fn insert(&mut self, topic: Topic) {
        match topic {
            Topic::TerminalScreen { thread_id } => {
                self.screens.insert(thread_id);
            }
            topic => {
                self.events.insert(topic);
            }
        }
    }

    fn remove(&mut self, topic: Topic) {
        match topic {
            Topic::TerminalScreen { thread_id } => {
                self.screens.remove(&thread_id);
            }
            topic => {
                self.events.remove(&topic);
            }
        }
    }

    fn contains(&self, topic: &Topic) -> bool {
        match topic {
            Topic::TerminalScreen { thread_id } => self.screens.contains(thread_id),
            topic => self.events.contains(topic),
        }
    }

    fn screen(&self, thread_id: &ThreadId) -> bool {
        self.screens.contains(thread_id)
    }

    fn total(&self) -> usize {
        self.events.len() + self.screens.len()
    }
}

struct Session {
    conn: Conn,
    frames_tx: Sender<String>,
    frames_rx: Receiver<String>,
    closed: AtomicBool,
    present: Mutex<Option<Sender<()>>>,
    event_stop: Mutex<Option<Sender<()>>>,
    gone: Receiver<()>,
    topics: Mutex<Topics>,
    dirty: Arc<DirtyScreens>,
    in_flight: AtomicUsize,
}

impl Session {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    fn send(&self, frame: &impl Serialize) -> bool {
        if self.is_closed() {
            return false;
        }
        let Ok(mut line) = encode_line(frame) else {
            return false;
        };
        line.push('\n');
        match self.frames_tx.try_send(line) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.disconnect();
                false
            }
            Err(TrySendError::Closed(_)) => false,
        }
    }

    fn disconnect(&self) {
        if self.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.frames_rx.close();
        drop(kg_process::lock(&self.present).take());
        drop(kg_process::lock(&self.event_stop).take());
        self.conn.shutdown();
        self.dirty.close();
    }
}

struct JobGuard(Arc<Session>);

impl Drop for JobGuard {
    fn drop(&mut self) {
        self.0.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
}

struct DirtyState {
    threads: HashSet<ThreadId>,
    closed: bool,
}

struct DirtyScreens {
    state: Mutex<DirtyState>,
    ready: Condvar,
}

impl DirtyScreens {
    fn new() -> Self {
        Self {
            state: Mutex::new(DirtyState {
                threads: HashSet::new(),
                closed: false,
            }),
            ready: Condvar::new(),
        }
    }

    fn mark(&self, thread_id: ThreadId) {
        kg_process::lock(&self.state).threads.insert(thread_id);
        self.ready.notify_one();
    }

    fn close(&self) {
        kg_process::lock(&self.state).closed = true;
        self.ready.notify_all();
    }

    fn start(self: Arc<Self>, session: Arc<Session>) {
        thread::spawn(move || {
            loop {
                {
                    let mut state = kg_process::lock(&self.state);
                    while state.threads.is_empty() && !state.closed {
                        state = self
                            .ready
                            .wait(state)
                            .unwrap_or_else(|_| panic!("dirty screens lock poisoned"));
                    }
                    if state.closed {
                        return;
                    }
                }
                thread::sleep(SCREEN_TICK);
                let batch = {
                    let mut state = kg_process::lock(&self.state);
                    if state.closed {
                        return;
                    }
                    std::mem::take(&mut state.threads)
                };
                for thread_id in batch {
                    if session.is_closed() {
                        return;
                    }
                    if screen_subscribed(&session, &thread_id) {
                        let _ = session.send(&WireFrame::Event(WireEvent::ScreenDirty {
                            thread_id: &thread_id,
                        }));
                    }
                }
            }
        });
    }
}

fn spawn_writer(session: Arc<Session>, frames: Receiver<String>) {
    thread::spawn(move || {
        let mut writer = BufWriter::new(session.conn.clone());
        while let Ok(line) = frames.recv_blocking() {
            if session.is_closed() {
                break;
            }
            if writer
                .write_all(line.as_bytes())
                .and_then(|()| writer.flush())
                .is_err()
            {
                break;
            }
        }
        session.disconnect();
    });
}

fn spawn_events(
    session: Arc<Session>,
    host: Arc<dyn Host>,
    mut events: CoreEventSubscription,
    stop: Receiver<()>,
) {
    thread::spawn(move || {
        let mut last_pending: Option<Vec<PendingInteraction>> = None;
        loop {
            let event = events.recv();
            let stopped = stop.recv();
            pin_mut!(event, stopped);
            let next = block_on(select(event, stopped));
            let item = match next {
                Either::Left((item, _)) => item,
                Either::Right(_) => return,
            };
            if session.is_closed() {
                return;
            }
            match item {
                CoreEventItem::Event(event) => {
                    on_event(&session, &*host, &event, &mut last_pending);
                }
                CoreEventItem::Lagged(_) => {
                    if subscribed(&session, &Topic::Workspace)
                        || subscribed(&session, &Topic::Interactions)
                    {
                        send_snapshot(&session, &*host);
                    }
                }
                CoreEventItem::Closed => return,
            }
        }
    });
}

fn on_event(
    session: &Session,
    host: &dyn Host,
    event: &CoreEvent,
    last_pending: &mut Option<Vec<PendingInteraction>>,
) {
    match event {
        CoreEvent::WorkspaceChanged { .. } => {
            let workspace = subscribed(session, &Topic::Workspace);
            let interactions = subscribed(session, &Topic::Interactions);
            if !workspace && !interactions {
                return;
            }
            let Ok(snapshot) = host.snapshot() else {
                return;
            };
            if interactions && last_pending.as_ref() != Some(&snapshot.pending) {
                let _ = session.send(&WireFrame::Event(WireEvent::PendingChanged {
                    pending: &snapshot.pending,
                }));
                *last_pending = Some(snapshot.pending);
            }
            if workspace {
                let _ = session.send(&WireFrame::Event(WireEvent::WorkspaceChanged {
                    generation: snapshot.workspace.generation,
                    projects: &snapshot.workspace.projects,
                    threads: &snapshot.workspace.threads,
                    environments: &snapshot.workspace.environments,
                }));
            }
        }
        CoreEvent::ThreadEvent { event, .. } => {
            let topic = Topic::ThreadEvents {
                thread_id: event.thread_id.clone(),
            };
            if subscribed(session, &topic) {
                let _ = session.send(&WireFrame::Event(WireEvent::ThreadEvent {
                    thread_id: &event.thread_id,
                    event: event.as_ref(),
                }));
            }
        }
        CoreEvent::ScreenDirty { thread_id, .. } => {
            if screen_subscribed(session, thread_id) {
                session.dirty.mark(thread_id.clone());
            }
        }
    }
}

fn subscribed(session: &Session, topic: &Topic) -> bool {
    kg_process::lock(&session.topics).contains(topic)
}

fn screen_subscribed(session: &Session, thread_id: &ThreadId) -> bool {
    kg_process::lock(&session.topics).screen(thread_id)
}

fn send_snapshot(session: &Session, host: &dyn Host) {
    let Ok(snapshot) = host.snapshot() else {
        return;
    };
    let _ = session.send(&WireFrame::Snapshot {
        generation: snapshot.workspace.generation,
        projects: &snapshot.workspace.projects,
        threads: &snapshot.workspace.threads,
        environments: &snapshot.workspace.environments,
        pending: &snapshot.pending,
    });
}

fn read_frames(
    session: &Arc<Session>,
    reader: &mut BufReader<Conn>,
    host: &Arc<dyn Host>,
    hello: &ClientHello,
) -> io::Result<()> {
    loop {
        if session.is_closed() {
            return Ok(());
        }
        let Some(line) = read_frame_line(reader)? else {
            return Ok(());
        };
        let frame = decode_line::<ClientFrame>(&line)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
        if session.is_closed() {
            return Ok(());
        }
        handle_frame(session, host, hello, frame);
    }
}

fn handle_frame(
    session: &Arc<Session>,
    host: &Arc<dyn Host>,
    hello: &ClientHello,
    frame: ClientFrame,
) {
    match frame {
        ClientFrame::Dispatch { id, op } => {
            dispatch_job(session, host, id, *op);
        }
        ClientFrame::Subscribe { topics, .. } => {
            let non_empty = !topics.is_empty();
            let allowed = {
                let mut set = kg_process::lock(&session.topics);
                let mut allowed = true;
                for topic in topics {
                    set.insert(topic);
                    if set.total() > MAX_TOPICS {
                        allowed = false;
                        break;
                    }
                }
                allowed
            };
            if !allowed {
                session.disconnect();
                return;
            }
            if non_empty {
                send_snapshot(session, &**host);
            }
        }
        ClientFrame::Unsubscribe { topics } => {
            let mut set = kg_process::lock(&session.topics);
            for topic in topics {
                set.remove(topic);
            }
        }
        ClientFrame::Grid { id, thread_id } => {
            let host = Arc::clone(host);
            let started = spawn_job(session, move || HostFrame::Grid {
                id,
                grid: host.grid(&thread_id),
            });
            if !started {
                let _ = session.send(&HostFrame::Grid { id, grid: None });
            }
        }
        ClientFrame::PersonAnswer {
            id,
            target,
            option_id,
            fields,
        } => {
            if hello.role == ClientRole::Ui {
                let host = Arc::clone(host);
                spawn_reply(session, id, move || host.answer(target, option_id, fields));
            } else {
                let _ = session.send(&error_reply(
                    id,
                    OpError::Invalid("person answers require the ui role".into()),
                ));
            }
        }
        ClientFrame::UiDriverReply { job_id, result } => {
            if hello.role == ClientRole::Ui {
                if let Err(error) = host.ui_reply(job_id, result) {
                    kg_process::log::error(format_args!("ui driver reply refused: {error}"));
                }
            } else {
                kg_process::log::error(format_args!(
                    "ui driver reply refused: the ui role is required"
                ));
            }
        }
    }
}

fn dispatch_job(session: &Arc<Session>, host: &Arc<dyn Host>, id: u64, op: Op) {
    let host = Arc::clone(host);
    let gone = session.gone.clone();
    let waiting_session = Arc::clone(session);
    spawn_reply(session, id, move || {
        let mut waiting = |question: &str| {
            let _ = waiting_session.send(&HostFrame::Waiting {
                id,
                question: question.to_owned(),
            });
        };
        host.dispatch(op, &gone, &mut waiting)
    });
}

fn spawn_reply(
    session: &Arc<Session>,
    id: u64,
    job: impl FnOnce() -> Result<OpResult, OpError> + Send + 'static,
) {
    let started = spawn_job(session, move || HostFrame::Reply {
        id,
        result: FrameResult::from(job().map(Box::new)),
    });
    if !started {
        let _ = session.send(&error_reply(
            id,
            OpError::Full("too many requests are in flight".into()),
        ));
    }
}

fn error_reply(id: u64, error: OpError) -> HostFrame {
    HostFrame::Reply {
        id,
        result: FrameResult::Err(error),
    }
}

fn spawn_job(session: &Arc<Session>, job: impl FnOnce() -> HostFrame + Send + 'static) -> bool {
    if session.in_flight.fetch_add(1, Ordering::AcqRel) >= MAX_IN_FLIGHT {
        session.in_flight.fetch_sub(1, Ordering::AcqRel);
        return false;
    }
    let worker = Arc::clone(session);
    let spawned = thread::Builder::new()
        .name("kg-socket-v1-job".into())
        .spawn(move || {
            let _guard = JobGuard(Arc::clone(&worker));
            let frame = job();
            if !worker.is_closed() {
                let _ = worker.send(&frame);
            }
        });
    if spawned.is_err() {
        session.in_flight.fetch_sub(1, Ordering::AcqRel);
        return false;
    }
    true
}

fn refuse(conn: &Conn, message: String) -> io::Result<()> {
    write_frame_line(&mut conn.clone(), &OpError::Invalid(message))
}
