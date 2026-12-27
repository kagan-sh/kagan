use std::{
    collections::{HashSet, VecDeque},
    io::{BufWriter, Write as _},
    sync::{
        Arc, Condvar, Mutex, Once,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

use async_channel::{Receiver, Sender};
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CoalesceKey {
    Workspace,
    Pending,
    Screen(ThreadId, Option<u32>),
}

struct Queued {
    key: Option<CoalesceKey>,
    line: String,
}

#[derive(Default)]
struct Outbound {
    queue: VecDeque<Queued>,
    closed: bool,
}

pub(super) struct Session {
    conn: Conn,
    outbound: Mutex<Outbound>,
    ready: Condvar,
    closed: AtomicBool,
    disconnect_once: Once,
    present: Mutex<Option<Sender<()>>>,
    event_stop: Mutex<Option<Sender<()>>>,
    pub(super) gone: Receiver<()>,
    pub(super) topics: Mutex<Topics>,
    dirty: Arc<DirtyScreens>,
    in_flight: AtomicUsize,
    can_answer: bool,
}

impl Session {
    pub(super) fn open_with(conn: Conn, can_answer: bool) -> (Arc<Self>, Receiver<()>) {
        let (present, gone) = async_channel::bounded::<()>(1);
        let (event_stop, event_stopped) = async_channel::bounded::<()>(1);
        let session = Arc::new(Self {
            conn,
            outbound: Mutex::new(Outbound::default()),
            ready: Condvar::new(),
            closed: AtomicBool::new(false),
            disconnect_once: Once::new(),
            present: Mutex::new(Some(present)),
            event_stop: Mutex::new(Some(event_stop)),
            gone,
            topics: Mutex::new(Topics::default()),
            dirty: Arc::new(DirtyScreens::new()),
            in_flight: AtomicUsize::new(0),
            can_answer,
        });
        spawn_writer(Arc::clone(&session));
        Arc::clone(&session.dirty).start(Arc::clone(&session));
        (session, event_stopped)
    }

    pub(super) fn can_answer(&self) -> bool {
        self.can_answer
    }

    pub(super) fn subscribed(&self, topic: &Topic) -> bool {
        kg_process::lock(&self.topics).contains(topic)
    }

    pub(super) fn screen_dirty(&self, thread_id: &ThreadId, terminal: Option<u32>) {
        if self.screen_subscribed(thread_id) {
            self.dirty.mark(thread_id.clone(), terminal);
        }
    }

    fn screen_subscribed(&self, thread_id: &ThreadId) -> bool {
        kg_process::lock(&self.topics).screen(thread_id)
    }

    pub(super) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    pub(super) fn send(&self, frame: &impl Serialize) -> bool {
        self.send_keyed(None, frame)
    }

    pub(super) fn send_coalesced(&self, key: CoalesceKey, frame: &impl Serialize) -> bool {
        self.send_keyed(Some(key), frame)
    }

    fn send_keyed(&self, key: Option<CoalesceKey>, frame: &impl Serialize) -> bool {
        if self.is_closed() {
            return false;
        }
        let Ok(mut line) = encode_line(frame) else {
            return false;
        };
        line.push('\n');
        let mut outbound = kg_process::lock(&self.outbound);
        if outbound.closed {
            return false;
        }
        if let Some(key) = &key
            && let Some(queued) = outbound
                .queue
                .iter_mut()
                .find(|queued| queued.key.as_ref() == Some(key))
        {
            queued.line = line;
            return true;
        }
        if outbound.queue.len() >= OUTBOUND {
            drop(outbound);
            self.disconnect();
            return false;
        }
        outbound.queue.push_back(Queued { key, line });
        self.ready.notify_one();
        true
    }

    pub(super) fn disconnect(&self) {
        self.closed.store(true, Ordering::Release);
        self.disconnect_once.call_once(|| {
            kg_process::lock(&self.outbound).closed = true;
            self.ready.notify_all();
            drop(kg_process::lock(&self.present).take());
            drop(kg_process::lock(&self.event_stop).take());
            self.conn.shutdown();
            self.dirty.close();
        });
    }
}

struct JobGuard(Arc<Session>);

impl Drop for JobGuard {
    fn drop(&mut self) {
        self.0.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
}

struct DirtyState {
    threads: HashSet<(ThreadId, Option<u32>)>,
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

    fn mark(&self, thread_id: ThreadId, terminal: Option<u32>) {
        kg_process::lock(&self.state)
            .threads
            .insert((thread_id, terminal));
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
                for (thread_id, terminal) in batch {
                    if session.is_closed() {
                        return;
                    }
                    if session.screen_subscribed(&thread_id) {
                        let _ = session.send_coalesced(
                            CoalesceKey::Screen(thread_id.clone(), terminal),
                            &WireFrame::Event(WireEvent::ScreenDirty {
                                thread_id: &thread_id,
                                terminal,
                            }),
                        );
                    }
                }
            }
        });
    }
}

fn spawn_writer(session: Arc<Session>) {
    thread::spawn(move || {
        let mut writer = BufWriter::new(session.conn.clone());
        loop {
            let line = {
                let mut outbound = kg_process::lock(&session.outbound);
                while outbound.queue.is_empty() && !outbound.closed {
                    outbound = session
                        .ready
                        .wait(outbound)
                        .unwrap_or_else(|_| panic!("outbound queue lock poisoned"));
                }
                if outbound.closed || session.is_closed() {
                    break;
                }
                let Some(queued) = outbound.queue.pop_front() else {
                    break;
                };
                queued.line
            };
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
    kg_core::tokio_runtime()
        .spawn_blocking(move || {
            let _guard = JobGuard(Arc::clone(&worker));
            let frame = job();
            if !worker.is_closed() {
                let _ = worker.send(&frame);
            }
        })
        .detach();
    true
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::mpsc;

    use super::*;
    use crate::socket::v1::transport::Transport;

    struct PausedShutdown {
        entered: Mutex<Option<mpsc::Sender<()>>>,
        release: Mutex<Option<mpsc::Receiver<()>>>,
        shut: Arc<AtomicBool>,
    }

    impl Transport for PausedShutdown {
        fn read(&self, _buf: &mut [u8]) -> io::Result<usize> {
            Ok(0)
        }

        fn write(&self, buf: &[u8]) -> io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&self) -> io::Result<()> {
            Ok(())
        }

        fn shutdown(&self) {
            if let Some(entered) = kg_process::lock(&self.entered).take() {
                let _ = entered.send(());
            }
            if let Some(release) = kg_process::lock(&self.release).take() {
                let _ = release.recv();
            }
            self.shut.store(true, Ordering::Release);
        }
    }

    #[test]
    fn concurrent_disconnect_waits_for_transport_shutdown() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let shut = Arc::new(AtomicBool::new(false));
        let conn = Conn::new(PausedShutdown {
            entered: Mutex::new(Some(entered_tx)),
            release: Mutex::new(Some(release_rx)),
            shut: Arc::clone(&shut),
        });
        let (session, _stopped) = Session::open_with(conn, false);
        let first = Arc::clone(&session);
        let first_handle = thread::spawn(move || first.disconnect());
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("first disconnect entered shutdown");

        let second = Arc::clone(&session);
        let (second_done_tx, second_done_rx) = mpsc::channel();
        let second_handle = thread::spawn(move || {
            second.disconnect();
            let _ = second_done_tx.send(());
        });

        assert!(
            second_done_rx
                .recv_timeout(Duration::from_millis(50))
                .is_err(),
            "second disconnect returned before transport shutdown finished"
        );
        let _ = release_tx.send(());
        second_done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("second disconnect completed");
        assert!(shut.load(Ordering::Acquire));
        first_handle.join().expect("first disconnect joined");
        second_handle.join().expect("second disconnect joined");
    }

    struct BlockedWrite {
        entered: Mutex<Option<mpsc::Sender<()>>>,
    }

    impl Transport for BlockedWrite {
        fn read(&self, _buf: &mut [u8]) -> io::Result<usize> {
            Ok(0)
        }

        fn write(&self, buf: &[u8]) -> io::Result<usize> {
            if let Some(entered) = kg_process::lock(&self.entered).take() {
                let _ = entered.send(());
                thread::sleep(Duration::from_millis(100));
            }
            Ok(buf.len())
        }

        fn flush(&self) -> io::Result<()> {
            Ok(())
        }

        fn shutdown(&self) {}
    }

    #[test]
    fn coalesced_events_replace_queued_entries_in_place() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, _release_rx) = mpsc::channel::<()>();
        let conn = Conn::new(BlockedWrite {
            entered: Mutex::new(Some(entered_tx)),
        });
        let (session, _stopped) = Session::open_with(conn, false);
        let key = CoalesceKey::Workspace;
        assert!(session.send_coalesced(
            key.clone(),
            &WireFrame::Event(WireEvent::WorkspaceChanged {
                generation: 1,
                projects: &[],
                threads: &[],
                environments: &[],
            }),
        ));
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("writer entered its first write");
        for generation in 2..=10 {
            assert!(session.send_coalesced(
                key.clone(),
                &WireFrame::Event(WireEvent::WorkspaceChanged {
                    generation,
                    projects: &[],
                    threads: &[],
                    environments: &[],
                }),
            ));
        }
        let outbound = kg_process::lock(&session.outbound);
        assert_eq!(outbound.queue.len(), 1);
        assert!(outbound.queue[0].line.contains("\"generation\":10"));
        drop(outbound);
        let _ = release_tx.send(());
        session.disconnect();
    }

    #[test]
    fn spawn_job_runs_off_the_session_thread_on_tokio() {
        let (entered_tx, entered_rx) = mpsc::channel();
        let conn = Conn::new(PausedShutdown {
            entered: Mutex::new(None),
            release: Mutex::new(None),
            shut: Arc::new(AtomicBool::new(false)),
        });
        let (session, _stopped) = Session::open_with(conn, false);
        let started = spawn_job(&session, move || {
            let name = thread::current().name().map(str::to_owned);
            let _ = entered_tx.send(name);
            HostFrame::Grid { id: 1, grid: None }
        });
        assert!(started);
        let name = entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("job ran");
        assert_ne!(name.as_deref(), Some("kg-socket-v1-job"));
        session.disconnect();
    }
}
