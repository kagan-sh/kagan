use std::{
    collections::HashSet,
    io::{BufWriter, Write as _},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use async_channel::{Receiver, Sender, TrySendError};
use kg_domain::ThreadId;
use kg_protocol::{HostFrame, Topic, encode_line};
use serde::Serialize;

use super::transport::Conn;
use super::wire::{WireEvent, WireFrame};

const OUTBOUND: usize = 32;
const MAX_IN_FLIGHT: usize = 32;
const SCREEN_TICK: Duration = Duration::from_millis(33);

#[derive(Default)]
pub(super) struct Topics {
    events: HashSet<Topic>,
    screens: HashSet<ThreadId>,
}

impl Topics {
    pub(super) fn insert(&mut self, topic: Topic) {
        match topic {
            Topic::TerminalScreen { thread_id } => {
                self.screens.insert(thread_id);
            }
            topic => {
                self.events.insert(topic);
            }
        }
    }

    pub(super) fn remove(&mut self, topic: Topic) {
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

    pub(super) fn total(&self) -> usize {
        self.events.len() + self.screens.len()
    }
}

pub(super) struct Session {
    conn: Conn,
    frames_tx: Sender<String>,
    frames_rx: Receiver<String>,
    closed: AtomicBool,
    present: Mutex<Option<Sender<()>>>,
    event_stop: Mutex<Option<Sender<()>>>,
    pub(super) gone: Receiver<()>,
    pub(super) topics: Mutex<Topics>,
    dirty: Arc<DirtyScreens>,
    in_flight: AtomicUsize,
}

impl Session {
    pub(super) fn open(conn: Conn) -> (Arc<Self>, Receiver<()>) {
        let (present, gone) = async_channel::bounded::<()>(1);
        let (event_stop, event_stopped) = async_channel::bounded::<()>(1);
        let (frames_tx, frames_rx) = async_channel::bounded::<String>(OUTBOUND);
        let session = Arc::new(Self {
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
        spawn_writer(Arc::clone(&session), frames_rx);
        Arc::clone(&session.dirty).start(Arc::clone(&session));
        (session, event_stopped)
    }

    pub(super) fn subscribed(&self, topic: &Topic) -> bool {
        kg_process::lock(&self.topics).contains(topic)
    }

    pub(super) fn screen_dirty(&self, thread_id: &ThreadId) {
        if self.screen_subscribed(thread_id) {
            self.dirty.mark(thread_id.clone());
        }
    }

    fn screen_subscribed(&self, thread_id: &ThreadId) -> bool {
        kg_process::lock(&self.topics).screen(thread_id)
    }

    pub(super) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    pub(super) fn send(&self, frame: &impl Serialize) -> bool {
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

    pub(super) fn disconnect(&self) {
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
                    if session.screen_subscribed(&thread_id) {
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

pub(super) fn spawn_job(
    session: &Arc<Session>,
    job: impl FnOnce() -> HostFrame + Send + 'static,
) -> bool {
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
