use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    fmt,
    sync::{
        Arc, Mutex, MutexGuard, Once, Weak,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use async_channel::{Receiver, Sender};
use kg_domain::{Event, ThreadId};
use kg_protocol::{
    Capabilities, CompactGrid, DeviceId, HostEvent, HostFrame, Topic, VerifyingPubkey,
    WorkspaceState, encode_line,
};
use serde::Serialize;
use tokio::sync::watch;

use super::transport::Outgoing;

mod dirty;
mod writer;

use dirty::DirtyScreens;

const OUTBOUND: usize = 256;
const MAX_IN_FLIGHT: usize = 128;
const MAX_USED_RECEIPTS: usize = 4096;
const MAX_DEFERRED_EVENTS: usize = 512;

#[derive(Default)]
struct ThreadDelivery {
    cursors: HashMap<ThreadId, u64>,
    replaying: HashMap<ThreadId, u64>,
    deferred: HashMap<ThreadId, Vec<Event>>,
    next_generation: u64,
}

pub(super) struct ThreadReplay {
    pub(super) thread_id: ThreadId,
    pub(super) after: u64,
    pub(super) generation: u64,
}

pub(super) enum ReplayEmit {
    Sent,
    Skipped,
    Stale,
}

pub(super) enum DeferredReplay {
    Events(Vec<Event>),
    Done,
    Stale,
}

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

    pub(super) fn screen(&self, thread_id: &ThreadId) -> bool {
        self.screens.contains(thread_id)
    }

    pub(super) fn total(&self) -> usize {
        self.events.len() + self.screens.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CoalesceKey {
    Pending,
    Screen(ThreadId, Option<u32>),
}

struct Queued {
    key: Option<CoalesceKey>,
    line: String,
    workspace: Option<WorkspaceState>,
}

#[derive(Default)]
struct Outbound {
    queue: VecDeque<Queued>,
    closed: bool,
}

pub(super) type GridKey = (ThreadId, Option<u32>);

#[derive(Default)]
struct PendingSync {
    workspace: Option<WorkspaceState>,
    grids: BTreeMap<GridKey, CompactGrid>,
    forgotten: HashSet<ThreadId>,
}

#[derive(Default)]
struct SessionState {
    outbound: Outbound,
    present: Option<Sender<()>>,
    event_stop: Option<Sender<()>>,
    topics: Topics,
    sync: PendingSync,
    threads: ThreadDelivery,
    used_receipts: HashSet<[u8; 64]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Enqueue {
    Queued,
    Coalesced,
    Rejected,
    Overflow,
}

impl SessionState {
    fn queue(
        &mut self,
        key: Option<CoalesceKey>,
        frame: &impl Serialize,
        workspace: Option<WorkspaceState>,
    ) -> Enqueue {
        let Ok(mut line) = encode_line(frame) else {
            return Enqueue::Rejected;
        };
        line.push('\n');
        if self.outbound.closed {
            return Enqueue::Rejected;
        }
        if let Some(key) = &key
            && let Some(queued) = self
                .outbound
                .queue
                .iter_mut()
                .find(|queued| queued.key.as_ref() == Some(key))
        {
            queued.line = line;
            return Enqueue::Coalesced;
        }
        if self.outbound.queue.len() >= OUTBOUND {
            return Enqueue::Overflow;
        }
        self.outbound.queue.push_back(Queued {
            key,
            line,
            workspace,
        });
        Enqueue::Queued
    }
}

fn send_thread_event(state: &mut SessionState, event: &Event) -> Enqueue {
    if let Some(last) = state.threads.cursors.get_mut(&event.thread_id)
        && event.seq <= *last
    {
        return Enqueue::Rejected;
    }
    let frame = HostFrame::Event(HostEvent::ThreadEvent {
        thread_id: event.thread_id.clone(),
        event: Box::new(event.clone()),
    });
    let outcome = state.queue(None, &frame, None);
    if matches!(outcome, Enqueue::Queued | Enqueue::Coalesced) {
        state
            .threads
            .cursors
            .insert(event.thread_id.clone(), event.seq);
    }
    outcome
}

#[derive(Clone, Debug, Default)]
pub(super) struct SessionPeer {
    pub(super) device_id: Option<DeviceId>,
    pub(super) pubkey: Option<VerifyingPubkey>,
    pub(super) handshake_hash: Option<[u8; 32]>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Permissions(u8);

impl Permissions {
    pub(super) const NONE: Self = Self(0);
    pub(super) const ANSWER: Self = Self(1);
    pub(super) const PAIR: Self = Self(2);
    pub(super) const CONFIRM_PAIR: Self = Self(4);
    pub(super) const MANAGE_PAIR: Self = Self(8);
    pub(super) const DISPATCH_WRITE: Self = Self(16);
    pub(super) const OWNER: Self = Self(32);
    #[cfg(test)]
    pub(super) const ALL: Self = Self(63);

    pub(super) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    const fn has(self, permission: Self) -> bool {
        self.0 & permission.0 != 0
    }

    pub(super) const fn answer(self) -> bool {
        self.has(Self::ANSWER)
    }

    pub(super) const fn pair(self) -> bool {
        self.has(Self::PAIR)
    }

    pub(super) const fn confirm_pair(self) -> bool {
        self.has(Self::CONFIRM_PAIR)
    }

    pub(super) const fn manage_pair(self) -> bool {
        self.has(Self::MANAGE_PAIR)
    }

    pub(super) const fn revoke_any_pair(self) -> bool {
        self.has(Self::OWNER)
    }

    pub(super) const fn dispatch_write(self) -> bool {
        self.has(Self::DISPATCH_WRITE)
    }
}

pub(super) struct SessionOptions {
    pub(super) permissions: Permissions,
    pub(super) capabilities: Capabilities,
    pub(super) peer: SessionPeer,
    pub(super) active: Option<Arc<ActiveSessions>>,
    pub(super) host: Option<Arc<dyn super::Host>>,
}

impl SessionOptions {
    #[cfg(test)]
    pub(super) fn new(can_answer: bool) -> Self {
        Self {
            permissions: if can_answer {
                Permissions::ALL
            } else {
                Permissions::NONE
            },
            capabilities: Capabilities::default(),
            peer: SessionPeer::default(),
            active: None,
            host: None,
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

    #[cfg(feature = "desktop")]
    pub(crate) fn disconnect_all(&self) {
        let sessions: Vec<Arc<Session>> = {
            let mut map = kg_process::lock(&self.sessions);
            map.drain()
                .flat_map(|(_, entries)| entries)
                .filter_map(|weak| weak.upgrade())
                .collect()
        };
        for session in sessions {
            session.disconnect();
        }
    }
}

pub(super) struct Session {
    state: Mutex<SessionState>,
    wake: Sender<()>,
    cancel: watch::Sender<bool>,
    closed: AtomicBool,
    disconnect_once: Once,
    pub(super) gone: Receiver<()>,
    dirty: Arc<DirtyScreens>,
    in_flight: AtomicUsize,
    permissions: Permissions,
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
            state: Mutex::new(SessionState {
                present: Some(present),
                event_stop: Some(event_stop),
                ..SessionState::default()
            }),
            wake,
            cancel,
            closed: AtomicBool::new(false),
            disconnect_once: Once::new(),
            gone,
            dirty: Arc::clone(&dirty),
            in_flight: AtomicUsize::new(0),
            permissions: options.permissions,
            capabilities: options.capabilities,
            peer: options.peer,
            active: options.active,
        });
        if let (Some(active), Some(device_id)) = (&session.active, session.peer.device_id) {
            active.register(device_id, &session);
        }
        writer::spawn_writer(Arc::clone(&session), outgoing, wake_rx, cancel_rx);
        let delivery = Arc::clone(&session);
        let host = options.host;
        dirty.start(
            dirty_rx,
            session.cancel.subscribe(),
            move |thread_id, terminal| {
                let delivery = Arc::clone(&delivery);
                let host = host.clone();
                async move {
                    if delivery.is_closed() || !delivery.screen_subscribed(&thread_id) {
                        return;
                    }
                    if delivery.capabilities().compact_grid
                        && let Some(host) = host
                    {
                        let requested = thread_id.clone();
                        let Some(mut grid) = super::transport::spawn_blocking(move || {
                            host.compact_grid(&requested, terminal)
                        })
                        .await
                        else {
                            return;
                        };
                        if delivery.is_closed() || !delivery.screen_subscribed(&thread_id) {
                            return;
                        }
                        grid.terminal = terminal;
                        delivery.set_grid(thread_id, terminal, grid);
                        return;
                    }
                    let _ = delivery.send_coalesced(
                        CoalesceKey::Screen(thread_id.clone(), terminal),
                        &HostFrame::Event(HostEvent::ScreenDirty {
                            thread_id,
                            terminal,
                        }),
                    );
                }
            },
        );
        (session, event_stopped)
    }

    pub(super) fn can_answer(&self) -> bool {
        self.permissions.answer()
    }

    pub(super) fn can_pair(&self) -> bool {
        self.permissions.pair()
    }

    pub(super) fn can_confirm_pair(&self) -> bool {
        self.permissions.confirm_pair()
    }

    pub(super) fn can_manage_pair(&self) -> bool {
        self.permissions.manage_pair()
    }

    pub(super) fn can_revoke_any_pair(&self) -> bool {
        self.permissions.revoke_any_pair()
    }

    pub(super) fn can_dispatch_write(&self) -> bool {
        self.permissions.dispatch_write()
    }

    pub(super) fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    pub(super) fn peer(&self) -> &SessionPeer {
        &self.peer
    }

    pub(super) fn is_remote(&self) -> bool {
        self.peer.device_id.is_some()
    }

    fn lock_state(&self) -> MutexGuard<'_, SessionState> {
        kg_process::lock(&self.state)
    }

    fn finish_enqueue(&self, outcome: Enqueue) -> bool {
        match outcome {
            Enqueue::Queued => {
                let _ = self.wake.try_send(());
                true
            }
            Enqueue::Coalesced => true,
            Enqueue::Rejected => false,
            Enqueue::Overflow => {
                self.disconnect();
                false
            }
        }
    }

    pub(super) fn subscribed(&self, topic: &Topic) -> bool {
        self.lock_state().topics.contains(topic)
    }

    pub(super) fn has_topics(&self) -> bool {
        self.lock_state().topics.total() > 0
    }

    pub(super) fn outbound_len(&self) -> usize {
        self.lock_state().outbound.queue.len()
    }

    pub(super) fn screen_dirty(&self, thread_id: &ThreadId, terminal: Option<u32>) {
        if self.screen_subscribed(thread_id) {
            self.dirty.mark(thread_id.clone(), terminal);
        }
    }

    pub(super) fn set_workspace(&self, workspace: WorkspaceState) {
        if self.is_closed() {
            return;
        }
        self.lock_state().sync.workspace = Some(workspace);
        let _ = self.wake.try_send(());
    }

    pub(super) fn set_grid(&self, thread_id: ThreadId, terminal: Option<u32>, grid: CompactGrid) {
        if self.is_closed() {
            return;
        }
        self.lock_state()
            .sync
            .grids
            .insert((thread_id, terminal), grid);
        let _ = self.wake.try_send(());
    }

    pub(super) fn subscribe_topics(
        &self,
        topics: Vec<Topic>,
        thread_ids: &[ThreadId],
        base: u64,
        replay: bool,
    ) -> Option<Vec<ThreadReplay>> {
        let mut state = self.lock_state();
        for topic in topics {
            state.topics.insert(topic);
            if state.topics.total() > super::MAX_TOPICS {
                return None;
            }
        }
        let mut jobs = Vec::new();
        for id in thread_ids {
            state
                .threads
                .cursors
                .entry(id.clone())
                .and_modify(|cursor| *cursor = (*cursor).max(base))
                .or_insert(base);
            if replay {
                state.threads.next_generation = state.threads.next_generation.wrapping_add(1);
                let generation = state.threads.next_generation;
                state.threads.replaying.insert(id.clone(), generation);
                state.threads.deferred.remove(id);
                jobs.push(ThreadReplay {
                    thread_id: id.clone(),
                    after: state.threads.cursors.get(id).copied().unwrap_or(base),
                    generation,
                });
            } else {
                state.threads.replaying.remove(id);
                state.threads.deferred.remove(id);
            }
        }
        Some(jobs)
    }

    pub(super) fn unsubscribe(&self, topics: Vec<Topic>) {
        let mut wake = false;
        {
            let mut state = self.lock_state();
            for topic in topics {
                match &topic {
                    Topic::TerminalScreen { thread_id } => {
                        if state.topics.screen(thread_id) {
                            state
                                .sync
                                .grids
                                .retain(|(thread, _), _| thread != thread_id);
                            state.sync.forgotten.insert(thread_id.clone());
                            wake = true;
                        }
                    }
                    Topic::ThreadEvents { thread_id } => {
                        state.threads.cursors.remove(thread_id);
                        state.threads.replaying.remove(thread_id);
                        state.threads.deferred.remove(thread_id);
                    }
                    _ => {}
                }
                state.topics.remove(topic);
            }
        }
        if wake {
            let _ = self.wake.try_send(());
        }
    }

    pub(super) fn deliver_thread_event(&self, event: &Event) -> bool {
        let outcome = {
            let mut state = self.lock_state();
            let topic = Topic::ThreadEvents {
                thread_id: event.thread_id.clone(),
            };
            if !state.topics.contains(&topic) {
                return false;
            }
            if state.threads.replaying.contains_key(&event.thread_id) {
                let deferred = state
                    .threads
                    .deferred
                    .entry(event.thread_id.clone())
                    .or_default();
                if deferred.len() >= MAX_DEFERRED_EVENTS {
                    Enqueue::Overflow
                } else {
                    deferred.push(event.clone());
                    return true;
                }
            } else {
                send_thread_event(&mut state, event)
            }
        };
        self.finish_enqueue(outcome)
    }

    pub(super) fn emit_replay_event(&self, event: &Event, generation: u64) -> ReplayEmit {
        let outcome = {
            let mut state = self.lock_state();
            let topic = Topic::ThreadEvents {
                thread_id: event.thread_id.clone(),
            };
            if !state.topics.contains(&topic)
                || state.threads.replaying.get(&event.thread_id).copied() != Some(generation)
            {
                return ReplayEmit::Stale;
            }
            send_thread_event(&mut state, event)
        };
        match outcome {
            Enqueue::Queued | Enqueue::Coalesced => {
                self.finish_enqueue(outcome);
                ReplayEmit::Sent
            }
            Enqueue::Rejected => ReplayEmit::Skipped,
            Enqueue::Overflow => {
                self.finish_enqueue(outcome);
                ReplayEmit::Skipped
            }
        }
    }

    pub(super) fn take_deferred_replay(&self, id: &ThreadId, generation: u64) -> DeferredReplay {
        let mut state = self.lock_state();
        if state.threads.replaying.get(id).copied() != Some(generation) {
            return DeferredReplay::Stale;
        }
        if let Some(deferred) = state.threads.deferred.remove(id)
            && !deferred.is_empty()
        {
            return DeferredReplay::Events(deferred);
        }
        state.threads.replaying.remove(id);
        DeferredReplay::Done
    }

    pub(super) fn abort_replay(&self, id: &ThreadId, generation: u64) {
        let mut state = self.lock_state();
        if state.threads.replaying.get(id).copied() == Some(generation) {
            state.threads.replaying.remove(id);
            state.threads.deferred.remove(id);
        }
    }

    pub(super) fn screen_subscribed(&self, thread_id: &ThreadId) -> bool {
        self.lock_state().topics.screen(thread_id)
    }

    pub(super) fn claim_receipt(&self, signature: &str) -> bool {
        let Ok(bytes) = kg_domain::hex::decode(signature) else {
            return false;
        };
        let Ok(signature) = <[u8; 64]>::try_from(bytes.as_slice()) else {
            return false;
        };
        let mut state = self.lock_state();
        if state.used_receipts.len() >= MAX_USED_RECEIPTS {
            return false;
        }
        state.used_receipts.insert(signature)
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

    pub(super) fn send_snapshot(&self, frame: &impl Serialize, workspace: WorkspaceState) -> bool {
        if self.is_closed() {
            return false;
        }
        self.send_keyed_with(None, frame, Some(workspace))
    }

    fn send_keyed(&self, key: Option<CoalesceKey>, frame: &impl Serialize) -> bool {
        self.send_keyed_with(key, frame, None)
    }

    fn send_keyed_with(
        &self,
        key: Option<CoalesceKey>,
        frame: &impl Serialize,
        workspace: Option<WorkspaceState>,
    ) -> bool {
        if self.is_closed() {
            return false;
        }
        let outcome = self.lock_state().queue(key, frame, workspace);
        self.finish_enqueue(outcome)
    }

    pub(super) fn disconnect(&self) {
        self.closed.store(true, Ordering::Release);
        self.disconnect_once.call_once(|| {
            let (present, event_stop) = {
                let mut state = self.lock_state();
                state.outbound.closed = true;
                (state.present.take(), state.event_stop.take())
            };
            drop(present);
            drop(event_stop);
            self.cancel.send_replace(true);
            self.wake.close();
            self.dirty.close();
        });
        if let (Some(active), Some(device_id)) = (&self.active, self.peer.device_id) {
            active.prune(&device_id);
        }
    }
}

impl writer::WriterSession for Session {
    fn writer_closed(&self) -> bool {
        self.is_closed()
    }

    fn writer_capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn writer_next(&self) -> Option<writer::WriteItem> {
        let mut state = self.lock_state();
        if let Some(queued) = state.outbound.queue.pop_front() {
            return Some(writer::WriteItem::Frame {
                line: queued.line,
                workspace: queued.workspace,
            });
        }
        if let Some(thread_id) = state.sync.forgotten.iter().next().cloned() {
            state.sync.forgotten.remove(&thread_id);
            return Some(writer::WriteItem::ForgetTerminal(thread_id));
        }
        if let Some(workspace) = state.sync.workspace.take() {
            return Some(writer::WriteItem::Workspace(workspace));
        }
        let key = state.sync.grids.keys().next().cloned()?;
        let grid = state.sync.grids.remove(&key)?;
        Some(writer::WriteItem::Grid {
            thread_id: key.0,
            terminal: key.1,
            grid,
        })
    }

    fn writer_disconnect(&self) {
        self.disconnect();
    }
}

struct JobGuard(Arc<Session>);

impl Drop for JobGuard {
    fn drop(&mut self) {
        self.0.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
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
