use std::{
    collections::{HashMap, HashSet, VecDeque},
    fmt,
    sync::{
        Arc, Mutex, Once, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use async_channel::{Receiver, Sender};
use kg_domain::ThreadId;
use kg_protocol::{
    Capabilities, DeviceId, HostEvent, HostFrame, Topic, VerifyingPubkey, encode_line,
};
use serde::Serialize;
use tokio::sync::watch;

use super::transport::Outgoing;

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

#[derive(Clone, Debug, Default)]
pub(super) struct SessionPeer {
    pub(super) device_id: Option<DeviceId>,
    pub(super) pubkey: Option<VerifyingPubkey>,
    pub(super) handshake_hash: Option<[u8; 32]>,
}

pub(super) struct SessionOptions {
    pub(super) can_answer: bool,
    pub(super) can_pair: bool,
    pub(super) can_confirm_pair: bool,
    pub(super) capabilities: Capabilities,
    pub(super) peer: SessionPeer,
    pub(super) active: Option<Arc<ActiveSessions>>,
}

impl SessionOptions {
    #[cfg(test)]
    pub(super) fn new(can_answer: bool) -> Self {
        Self {
            can_answer,
            can_pair: can_answer,
            can_confirm_pair: can_answer,
            capabilities: Capabilities::default(),
            peer: SessionPeer::default(),
            active: None,
        }
    }
}

#[derive(Default)]
pub(crate) struct ActiveSessions {
    sessions: Mutex<HashMap<DeviceId, Vec<Weak<Session>>>>,
}

impl fmt::Debug for ActiveSessions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let devices = kg_process::lock(&self.sessions).len();
        f.debug_struct("ActiveSessions")
            .field("devices", &devices)
            .finish()
    }
}

impl ActiveSessions {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn register(&self, device_id: DeviceId, session: &Arc<Session>) {
        kg_process::lock(&self.sessions)
            .entry(device_id)
            .or_default()
            .push(Arc::downgrade(session));
    }

    fn prune(&self, device_id: &DeviceId) {
        let mut sessions = kg_process::lock(&self.sessions);
        if let Some(entries) = sessions.get_mut(device_id) {
            entries.retain(|weak| weak.upgrade().is_some_and(|session| !session.is_closed()));
            if entries.is_empty() {
                sessions.remove(device_id);
            }
        }
    }

    pub(crate) fn disconnect_device(&self, device_id: &DeviceId) {
        let sessions: Vec<Arc<Session>> = {
            let mut map = kg_process::lock(&self.sessions);
            map.remove(device_id).map_or_default(|entries| {
                entries
                    .into_iter()
                    .filter_map(|weak| weak.upgrade())
                    .collect()
            })
        };
        for session in sessions {
            session.disconnect();
        }
    }
}

pub(super) struct Session {
    outbound: Mutex<Outbound>,
    wake: Sender<()>,
    cancel: watch::Sender<bool>,
    closed: AtomicBool,
    disconnect_once: Once,
    present: Mutex<Option<Sender<()>>>,
    event_stop: Mutex<Option<Sender<()>>>,
    pub(super) gone: Receiver<()>,
    pub(super) topics: Mutex<Topics>,
    dirty: Arc<DirtyScreens>,
    in_flight: AtomicUsize,
    can_answer: bool,
    can_pair: bool,
    can_confirm_pair: bool,
    capabilities: Capabilities,
    peer: SessionPeer,
    active: Option<Arc<ActiveSessions>>,
}

impl Session {
    #[cfg(test)]
    pub(super) fn open_with(outgoing: Outgoing, can_answer: bool) -> (Arc<Self>, Receiver<()>) {
        Self::open(outgoing, SessionOptions::new(can_answer))
    }

    pub(super) fn open(outgoing: Outgoing, options: SessionOptions) -> (Arc<Self>, Receiver<()>) {
        let (present, gone) = async_channel::bounded::<()>(1);
        let (event_stop, event_stopped) = async_channel::bounded::<()>(1);
        let (wake, wake_rx) = async_channel::bounded::<()>(1);
        let (cancel, cancel_rx) = watch::channel(false);
        let (dirty_signal, dirty_rx) = async_channel::bounded::<()>(1);
        let dirty = Arc::new(DirtyScreens::new(dirty_signal));
        let session = Arc::new(Self {
            outbound: Mutex::new(Outbound::default()),
            wake,
            cancel,
            closed: AtomicBool::new(false),
            disconnect_once: Once::new(),
            present: Mutex::new(Some(present)),
            event_stop: Mutex::new(Some(event_stop)),
            gone,
            topics: Mutex::new(Topics::default()),
            dirty: Arc::clone(&dirty),
            in_flight: AtomicUsize::new(0),
            can_answer: options.can_answer,
            can_pair: options.can_pair,
            can_confirm_pair: options.can_confirm_pair,
            capabilities: options.capabilities,
            peer: options.peer,
            active: options.active,
        });
        if let (Some(active), Some(device_id)) = (&session.active, session.peer.device_id) {
            active.register(device_id, &session);
        }
        spawn_writer(Arc::clone(&session), outgoing, wake_rx, cancel_rx);
        dirty.start(Arc::clone(&session), dirty_rx, session.cancel.subscribe());
        (session, event_stopped)
    }

    pub(super) fn can_answer(&self) -> bool {
        self.can_answer
    }

    pub(super) fn can_pair(&self) -> bool {
        self.can_pair
    }

    pub(super) fn can_confirm_pair(&self) -> bool {
        self.can_confirm_pair
    }

    pub(super) fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    pub(super) fn peer(&self) -> &SessionPeer {
        &self.peer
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

    pub(super) fn subscribe_cancel(&self) -> watch::Receiver<bool> {
        self.cancel.subscribe()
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
        drop(outbound);
        let _ = self.wake.try_send(());
        true
    }

    pub(super) fn disconnect(&self) {
        self.closed.store(true, Ordering::Release);
        self.disconnect_once.call_once(|| {
            kg_process::lock(&self.outbound).closed = true;
            self.cancel.send_replace(true);
            self.wake.close();
            drop(kg_process::lock(&self.present).take());
            drop(kg_process::lock(&self.event_stop).take());
            self.dirty.close();
        });
        if let (Some(active), Some(device_id)) = (&self.active, self.peer.device_id) {
            active.prune(&device_id);
        }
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
    signal: Sender<()>,
}

impl DirtyScreens {
    fn new(signal: Sender<()>) -> Self {
        Self {
            state: Mutex::new(DirtyState {
                threads: HashSet::new(),
                closed: false,
            }),
            signal,
        }
    }

    fn mark(&self, thread_id: ThreadId, terminal: Option<u32>) {
        {
            let mut state = kg_process::lock(&self.state);
            if state.closed {
                return;
            }
            state.threads.insert((thread_id, terminal));
        }
        let _ = self.signal.try_send(());
    }

    fn close(&self) {
        kg_process::lock(&self.state).closed = true;
        self.signal.close();
    }

    fn start(
        self: Arc<Self>,
        session: Arc<Session>,
        dirty: Receiver<()>,
        mut cancel: watch::Receiver<bool>,
    ) {
        super::transport::spawn_task(async move {
            loop {
                let stopped = tokio::select! {
                    biased;
                    changed = cancel.changed() => changed.is_err() || *cancel.borrow(),
                    result = dirty.recv() => {
                        if result.is_err() {
                            return;
                        }
                        false
                    }
                };
                if stopped {
                    return;
                }
                tokio::select! {
                    biased;
                    changed = cancel.changed() => {
                        if changed.is_err() || *cancel.borrow() {
                            return;
                        }
                    }
                    () = tokio::time::sleep(SCREEN_TICK) => {}
                }
                let batch = {
                    let mut state = kg_process::lock(&self.state);
                    if state.closed {
                        return;
                    }
                    std::mem::take(&mut state.threads)
                };
                if batch.is_empty() {
                    continue;
                }
                for (thread_id, terminal) in batch {
                    if session.is_closed() {
                        return;
                    }
                    if session.screen_subscribed(&thread_id) {
                        let _ = session.send_coalesced(
                            CoalesceKey::Screen(thread_id.clone(), terminal),
                            &HostFrame::Event(HostEvent::ScreenDirty {
                                thread_id: thread_id.clone(),
                                terminal,
                            }),
                        );
                    }
                }
            }
        });
    }
}

fn spawn_writer(
    session: Arc<Session>,
    mut outgoing: Outgoing,
    wake: Receiver<()>,
    mut cancel: watch::Receiver<bool>,
) {
    super::transport::spawn_task(async move {
        loop {
            if session.is_closed() {
                break;
            }
            let line = {
                let mut outbound = kg_process::lock(&session.outbound);
                if outbound.closed || session.is_closed() {
                    None
                } else {
                    outbound.queue.pop_front().map(|queued| queued.line)
                }
            };
            if let Some(line) = line {
                let written = tokio::select! {
                    biased;
                    changed = cancel.changed() => {
                        if changed.is_err() || *cancel.borrow() {
                            break;
                        }
                        Ok(())
                    }
                    result = outgoing.write_line(&line) => result,
                };
                if written.is_err() {
                    break;
                }
                continue;
            }
            let continue_waiting = tokio::select! {
                biased;
                changed = cancel.changed() => changed.is_ok() && !*cancel.borrow(),
                result = wake.recv() => result.is_ok(),
            };
            if !continue_waiting {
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
#[path = "session_test.rs"]
mod tests;
