use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
    sync::{Arc, atomic::Ordering},
};

use kg_domain::{Event, HostProjection, OpResult, PendingInteraction, ThreadId};
use kg_protocol::{
    ClientFrame, FrameResult, GridSnapshot, HostEvent, HostFrame, NotificationEvent, Topic,
};
use serde_json::Value;
use tokio::{
    sync::{broadcast, mpsc, oneshot, watch},
    task::JoinHandle,
};

use crate::{
    client::{ClientInner, SessionAuth},
    error::ClientError,
    noise::{ConnEvent, ConnectionParts, open_connection, reader_task, writer_task},
};

#[derive(Clone, Debug, PartialEq)]
pub enum ClientEvent {
    Connected {
        host_id: String,
        generation: u64,
    },
    Disconnected {
        reason: String,
    },
    Snapshot {
        generation: u64,
    },
    Workspace {
        generation: u64,
        delta: bool,
    },
    Resynced {
        generation: u64,
    },
    Lagged {
        skipped: u64,
    },
    StreamLagged {
        skipped: u64,
    },
    ThreadEvent {
        thread_id: ThreadId,
        event: Box<Event>,
    },
    Terminal {
        thread_id: ThreadId,
        terminal: Option<u32>,
        version: u64,
        full: bool,
    },
    ScreenDirty {
        thread_id: ThreadId,
        terminal: Option<u32>,
    },
    Pending {
        pending: Vec<PendingInteraction>,
    },
    Notification(NotificationEvent),
    Preference {
        key: String,
        value: Value,
    },
    Waiting {
        id: u64,
        question: String,
    },
}

#[derive(Debug)]
pub struct EventStream {
    receiver: broadcast::Receiver<ClientEvent>,
}

impl EventStream {
    pub(crate) fn new(receiver: broadcast::Receiver<ClientEvent>) -> Self {
        Self { receiver }
    }

    #[must_use]
    pub async fn recv(&mut self) -> Option<ClientEvent> {
        match self.receiver.recv().await {
            Ok(event) => Some(event),
            Err(broadcast::error::RecvError::Lagged(skipped)) => {
                Some(ClientEvent::StreamLagged { skipped })
            }
            Err(broadcast::error::RecvError::Closed) => None,
        }
    }
}

impl fmt::Display for ClientEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{self:?}")
    }
}

pub(crate) enum Command {
    Request {
        id: u64,
        frame: Box<ClientFrame>,
        reply: oneshot::Sender<Result<OpResult, ClientError>>,
    },
    GridRequest {
        id: u64,
        thread_id: ThreadId,
        terminal: Option<u32>,
        reply: oneshot::Sender<Result<Option<GridSnapshot>, ClientError>>,
    },
    SubscribeThread {
        thread_id: ThreadId,
        since_seq: Option<u64>,
    },
    SubscribeTerminal {
        thread_id: ThreadId,
        terminal: Option<u32>,
    },
    #[cfg(any(test, feature = "test"))]
    Reconnect,
}

#[derive(Clone, Copy)]
enum Failure {
    Disconnected,
    Closed,
}

impl Failure {
    fn error(self) -> ClientError {
        match self {
            Self::Disconnected => ClientError::Disconnected,
            Self::Closed => ClientError::Closed,
        }
    }
}

enum Outstanding {
    Op {
        reply: oneshot::Sender<Result<OpResult, ClientError>>,
        sent: bool,
    },
    Grid {
        thread_id: ThreadId,
        terminal: Option<u32>,
        reply: Option<oneshot::Sender<Result<Option<GridSnapshot>, ClientError>>>,
        sent: bool,
    },
}

impl Outstanding {
    fn sent(&self) -> bool {
        match self {
            Self::Op { sent, .. } | Self::Grid { sent, .. } => *sent,
        }
    }

    fn mark_sent(&mut self) {
        match self {
            Self::Op { sent, .. } | Self::Grid { sent, .. } => *sent = true,
        }
    }

    fn fail(self, failure: Failure) {
        match self {
            Self::Op { reply, .. } => {
                let _ = reply.send(Err(failure.error()));
            }
            Self::Grid { reply, .. } => {
                if let Some(reply) = reply {
                    let _ = reply.send(Err(failure.error()));
                }
            }
        }
    }
}

struct Connection {
    writer: mpsc::UnboundedSender<ClientFrame>,
    events: mpsc::UnboundedReceiver<ConnEvent>,
    reader: JoinHandle<()>,
    writer_task: JoinHandle<()>,
}

#[derive(Default)]
struct Subscriptions {
    threads: BTreeMap<ThreadId, u64>,
    terminals: BTreeSet<(ThreadId, Option<u32>)>,
}

struct Supervisor {
    inner: Arc<ClientInner>,
    connection: Option<Connection>,
    subscriptions: Subscriptions,
    pending: BTreeMap<u64, Outstanding>,
    outbox: VecDeque<(u64, ClientFrame)>,
    pending_subscribe: BTreeMap<Option<u64>, Vec<Topic>>,
    reconnect_at: Option<tokio::time::Instant>,
    reconnect_attempt: u32,
}

enum Wake {
    Shutdown,
    Command(Option<Command>),
    Connection(Option<ConnEvent>),
    Reconnect,
}

impl Supervisor {
    fn new(inner: Arc<ClientInner>) -> Self {
        Self {
            inner,
            connection: None,
            subscriptions: Subscriptions::default(),
            pending: BTreeMap::new(),
            outbox: VecDeque::new(),
            pending_subscribe: BTreeMap::new(),
            reconnect_at: None,
            reconnect_attempt: 0,
        }
    }

    fn queue_subscribe(&mut self, since_seq: Option<u64>, topic: Topic) {
        let topics = self.pending_subscribe.entry(since_seq).or_default();
        if !topics.contains(&topic) {
            topics.push(topic);
        }
    }

    fn flush_subscribes(&mut self) {
        let grouped = std::mem::take(&mut self.pending_subscribe);
        for (since_seq, topics) in grouped {
            let frame = ClientFrame::Subscribe { topics, since_seq };
            if self.connection.is_some() && !self.try_send(frame) {
                self.drop_connection("connection closed".into());
                return;
            }
        }
    }

    fn schedule_reconnect(&mut self) {
        let delay = backoff_delay(self.inner.config.reconnect_delay, self.reconnect_attempt);
        self.reconnect_attempt = self.reconnect_attempt.saturating_add(1);
        self.reconnect_at = Some(tokio::time::Instant::now() + delay);
    }

    fn publish(&self, event: ClientEvent) {
        let _ = self.inner.events.send(event);
    }

    fn try_send(&self, frame: ClientFrame) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|connection| connection.writer.send(frame).is_ok())
    }

    fn mark_sent(&mut self, id: u64) {
        if let Some(pending) = self.pending.get_mut(&id) {
            pending.mark_sent();
        }
    }

    fn queue(&mut self, id: u64, frame: ClientFrame, pending: Outstanding) {
        self.pending.insert(id, pending);
        let sender = self
            .connection
            .as_ref()
            .map(|connection| connection.writer.clone());
        let mut unsent = Some(frame);
        if let Some(sender) = sender
            && let Some(frame) = unsent.take()
        {
            match sender.send(frame) {
                Ok(()) => {
                    self.mark_sent(id);
                    return;
                }
                Err(error) => unsent = Some(error.0),
            }
        }
        if let Some(frame) = unsent {
            self.outbox.push_back((id, frame));
        }
        if self.connection.is_some() {
            self.drop_connection("connection closed".into());
        }
    }

    async fn connect(&mut self, shutdown: &mut watch::Receiver<bool>) -> Result<(), ClientError> {
        let parts = tokio::select! {
            biased;
            changed = shutdown.changed() => {
                let _ = changed;
                return Err(ClientError::Closed);
            }
            result = open_connection(&self.inner.config) => result?,
        };
        if *shutdown.borrow() {
            return Err(ClientError::Closed);
        }
        self.install(parts);
        Ok(())
    }

    fn install(&mut self, parts: ConnectionParts) {
        let ConnectionParts {
            receiver,
            write,
            writer,
            handshake_hash,
            host_id,
        } = parts;
        let (event_tx, events) = mpsc::unbounded_channel();
        let (writer_tx, writer_rx) = mpsc::unbounded_channel();
        let reader = tokio::spawn(reader_task(receiver, event_tx.clone()));
        let writer_task = tokio::spawn(writer_task(write, writer, writer_rx, event_tx));
        self.connection = Some(Connection {
            writer: writer_tx,
            events,
            reader,
            writer_task,
        });
        *self.inner.lock_session() = Some(SessionAuth {
            host_id,
            handshake_hash,
        });
        self.inner.connected.store(true, Ordering::Release);
        self.reconnect_at = None;
        self.reconnect_attempt = 0;
        let generation = self.inner.lock_state().host.generation;
        self.publish(ClientEvent::Connected {
            host_id: host_id.to_string(),
            generation,
        });
        let frames = self.subscription_frames();
        let sender = self
            .connection
            .as_ref()
            .map(|connection| connection.writer.clone());
        if let Some(sender) = sender {
            for frame in frames {
                if sender.send(frame).is_err() {
                    break;
                }
            }
        }
        self.flush_outbox();
    }

    fn flush_outbox(&mut self) {
        let Some(sender) = self
            .connection
            .as_ref()
            .map(|connection| connection.writer.clone())
        else {
            return;
        };
        while let Some((id, frame)) = self.outbox.pop_front() {
            if has_stale_receipt(&frame) {
                if let Some(pending) = self.pending.remove(&id) {
                    pending.fail(Failure::Disconnected);
                }
                continue;
            }
            match sender.send(frame) {
                Ok(()) => self.mark_sent(id),
                Err(error) => {
                    self.outbox.push_front((id, error.0));
                    self.drop_connection("connection closed".into());
                    return;
                }
            }
        }
    }

    fn handle_command(&mut self, command: Command) {
        match command {
            Command::Request { id, frame, reply } => {
                self.flush_subscribes();
                self.queue(id, *frame, Outstanding::Op { reply, sent: false });
            }
            Command::GridRequest {
                id,
                thread_id,
                terminal,
                reply,
            } => {
                self.flush_subscribes();
                let frame = ClientFrame::Grid {
                    id,
                    thread_id: thread_id.clone(),
                    terminal,
                };
                self.queue(
                    id,
                    frame,
                    Outstanding::Grid {
                        thread_id,
                        terminal,
                        reply: Some(reply),
                        sent: false,
                    },
                );
            }
            Command::SubscribeThread {
                thread_id,
                since_seq,
            } => {
                let cursor = self
                    .subscriptions
                    .threads
                    .entry(thread_id.clone())
                    .or_insert(0);
                if let Some(seq) = since_seq
                    && seq > *cursor
                {
                    *cursor = seq;
                }
                if self.connection.is_some() {
                    self.queue_subscribe(since_seq, Topic::ThreadEvents { thread_id });
                }
            }
            Command::SubscribeTerminal {
                thread_id,
                terminal,
            } => {
                self.subscriptions
                    .terminals
                    .insert((thread_id.clone(), terminal));
                if self.connection.is_some() {
                    self.queue_subscribe(None, Topic::TerminalScreen { thread_id });
                }
            }
            #[cfg(any(test, feature = "test"))]
            Command::Reconnect => {
                self.pending_subscribe.clear();
                self.drop_connection("reconnect requested".into());
            }
        }
    }

    fn drop_connection(&mut self, reason: String) {
        if let Some(connection) = self.connection.take() {
            connection.reader.abort();
            connection.writer_task.abort();
        }
        self.inner.connected.store(false, Ordering::Release);
        *self.inner.lock_session() = None;
        self.inner.lock_state().prefs.clear();
        self.pending_subscribe.clear();
        let stale: BTreeSet<u64> = self
            .outbox
            .iter()
            .filter(|(_, frame)| has_stale_receipt(frame))
            .map(|(id, _)| *id)
            .collect();
        self.outbox.retain(|(id, _)| !stale.contains(id));
        let pending = std::mem::take(&mut self.pending);
        for (id, pending) in pending {
            if pending.sent() || stale.contains(&id) {
                pending.fail(Failure::Disconnected);
            } else {
                self.pending.insert(id, pending);
            }
        }
        self.publish(ClientEvent::Disconnected { reason });
        self.schedule_reconnect();
    }

    fn shutdown(&mut self) {
        if let Some(connection) = self.connection.take() {
            connection.reader.abort();
            connection.writer_task.abort();
        }
        self.inner.connected.store(false, Ordering::Release);
        *self.inner.lock_session() = None;
        for (_, pending) in std::mem::take(&mut self.pending) {
            pending.fail(Failure::Closed);
        }
        self.outbox.clear();
        self.pending_subscribe.clear();
    }

    fn handle_frame(
        &mut self,
        frame: HostFrame,
        ready: &mut Option<oneshot::Sender<Result<(), ClientError>>>,
    ) {
        match frame {
            HostFrame::Reply { id, result } => {
                if let Some(Outstanding::Op { reply, .. }) = self.pending.remove(&id) {
                    let mapped = match result {
                        FrameResult::Ok(value) => Ok(*value),
                        FrameResult::Err(error) => Err(ClientError::Host(error)),
                    };
                    let _ = reply.send(mapped);
                }
            }
            HostFrame::Grid { id, grid } => {
                if let Some(Outstanding::Grid {
                    thread_id,
                    terminal,
                    reply,
                    ..
                }) = self.pending.remove(&id)
                {
                    let version = grid.as_ref().map(|snapshot| {
                        self.inner
                            .lock_state()
                            .apply_grid_snapshot(&thread_id, terminal, snapshot)
                    });
                    if let Some(version) = version {
                        self.publish(ClientEvent::Terminal {
                            thread_id,
                            terminal,
                            version,
                            full: true,
                        });
                    }
                    if let Some(reply) = reply {
                        let _ = reply.send(Ok(grid));
                    }
                }
            }
            HostFrame::Snapshot {
                generation,
                projects,
                threads,
                environments,
                sections,
                saved_programs,
                thread_runtimes,
                queued,
                pending_interactions,
                standalone_approvals,
                pending,
            } => {
                {
                    let mut state = self.inner.lock_state();
                    state.prefs.clear();
                    state.host = Arc::new(HostProjection {
                        generation,
                        projects,
                        threads,
                        environments,
                        sections,
                        saved_programs,
                        thread_runtimes,
                        queued,
                        pending_interactions,
                        standalone_approvals,
                        pending,
                    });
                }
                self.publish(ClientEvent::Snapshot { generation });
                if let Some(ready) = ready.take() {
                    let _ = ready.send(Ok(()));
                }
            }
            HostFrame::Event(event) => self.handle_event(event),
            HostFrame::Waiting { id, question } => {
                self.publish(ClientEvent::Waiting { id, question });
            }
            HostFrame::Pong { .. } | HostFrame::PairRedeemed { .. } => {}
        }
    }

    fn handle_event(&mut self, event: HostEvent) {
        match event {
            HostEvent::WorkspaceChanged {
                generation,
                projects,
                threads,
                environments,
                sections,
                saved_programs,
                thread_runtimes,
                queued,
            } => {
                {
                    let mut state = self.inner.lock_state();
                    let host = Arc::make_mut(&mut state.host);
                    host.generation = generation;
                    host.projects = projects;
                    host.threads = threads;
                    host.environments = environments;
                    host.sections = sections;
                    host.saved_programs = saved_programs;
                    host.thread_runtimes = thread_runtimes;
                    host.queued = queued;
                }
                self.publish(ClientEvent::Workspace {
                    generation,
                    delta: false,
                });
            }
            HostEvent::WorkspaceDelta(delta) => {
                let generation = delta.generation;
                let applied = self.inner.lock_state().apply_delta(&delta);
                if applied {
                    self.publish(ClientEvent::Workspace {
                        generation,
                        delta: true,
                    });
                }
            }
            HostEvent::ThreadEvent { thread_id, event } => {
                let cursor = self
                    .subscriptions
                    .threads
                    .entry(thread_id.clone())
                    .or_insert(0);
                if event.seq > *cursor {
                    *cursor = event.seq;
                }
                self.publish(ClientEvent::ThreadEvent { thread_id, event });
            }
            HostEvent::ScreenDirty {
                thread_id,
                terminal,
            } => {
                self.publish(ClientEvent::ScreenDirty {
                    thread_id,
                    terminal,
                });
            }
            HostEvent::PendingChanged { pending } => {
                self.inner.lock_state().apply_pending(pending.clone());
                self.publish(ClientEvent::Pending { pending });
            }
            HostEvent::Notification(notification) => {
                self.publish(ClientEvent::Notification(notification));
            }
            HostEvent::PreferenceChanged(delta) => {
                if kg_domain::prefs::scope(&delta.key) == kg_domain::PreferenceScope::Shared {
                    self.inner
                        .lock_state()
                        .prefs
                        .set(delta.key.clone(), delta.value.clone());
                }
                self.publish(ClientEvent::Preference {
                    key: delta.key,
                    value: delta.value,
                });
            }
            HostEvent::GridUpdate(update) => self.handle_grid_update(&update),
            HostEvent::Lagged { skipped } => {
                self.inner.lock_state().prefs.clear();
                self.publish(ClientEvent::Lagged { skipped });
                self.resubscribe();
            }
            HostEvent::Resync { generation } => {
                self.inner.lock_state().prefs.clear();
                self.publish(ClientEvent::Resynced { generation });
            }
        }
    }

    fn handle_grid_update(&mut self, update: &kg_protocol::GridUpdate) {
        match self.inner.lock_state().apply_grid_update(update) {
            crate::state::GridApply::Applied {
                thread_id,
                terminal,
                version,
                full,
            } => {
                self.publish(ClientEvent::Terminal {
                    thread_id,
                    terminal,
                    version,
                    full,
                });
            }
            crate::state::GridApply::NeedFull {
                thread_id,
                terminal,
            } => {
                let already_requested = self.pending.values().any(|item| {
                    matches!(
                        item,
                        Outstanding::Grid {
                            thread_id: pending_thread,
                            terminal: pending_terminal,
                            ..
                        } if pending_thread == &thread_id && *pending_terminal == terminal
                    )
                });
                if already_requested {
                    return;
                }
                let id = self.inner.next_id();
                if self.try_send(ClientFrame::Grid {
                    id,
                    thread_id: thread_id.clone(),
                    terminal,
                }) {
                    self.pending.insert(
                        id,
                        Outstanding::Grid {
                            thread_id,
                            terminal,
                            reply: None,
                            sent: true,
                        },
                    );
                }
            }
            crate::state::GridApply::Ignored => {}
        }
    }

    fn subscription_frames(&mut self) -> Vec<ClientFrame> {
        let mut grouped: BTreeMap<Option<u64>, Vec<Topic>> = BTreeMap::new();
        let mut add = |since_seq: Option<u64>, topic: Topic| {
            let topics = grouped.entry(since_seq).or_default();
            if !topics.contains(&topic) {
                topics.push(topic);
            }
        };
        for topic in base_topics() {
            add(None, topic);
        }
        for (thread_id, cursor) in &self.subscriptions.threads {
            add(
                Some(*cursor),
                Topic::ThreadEvents {
                    thread_id: thread_id.clone(),
                },
            );
        }
        for (thread_id, _) in &self.subscriptions.terminals {
            add(
                None,
                Topic::TerminalScreen {
                    thread_id: thread_id.clone(),
                },
            );
        }
        let mut frames: Vec<ClientFrame> = grouped
            .into_iter()
            .map(|(since_seq, topics)| ClientFrame::Subscribe { topics, since_seq })
            .collect();
        let terminals: Vec<_> = self.subscriptions.terminals.iter().cloned().collect();
        for (thread_id, terminal) in terminals {
            let id = self.inner.next_id();
            frames.push(ClientFrame::Grid {
                id,
                thread_id: thread_id.clone(),
                terminal,
            });
            self.pending.insert(
                id,
                Outstanding::Grid {
                    thread_id,
                    terminal,
                    reply: None,
                    sent: true,
                },
            );
        }
        frames
    }

    fn resubscribe(&mut self) {
        let frames = self.subscription_frames();
        let sent =
            self.connection.is_some() && frames.into_iter().all(|frame| self.try_send(frame));
        if !sent && self.connection.is_some() {
            self.drop_connection("connection closed".into());
        }
    }
}

fn has_stale_receipt(frame: &ClientFrame) -> bool {
    matches!(
        frame,
        ClientFrame::PersonAnswer {
            receipt: Some(_),
            ..
        } | ClientFrame::CancelQuestion {
            receipt: Some(_),
            ..
        } | ClientFrame::ApproveSetup {
            receipt: Some(_),
            ..
        }
    )
}

pub(crate) fn backoff_delay(base: std::time::Duration, attempt: u32) -> std::time::Duration {
    const MAX_DELAY: std::time::Duration = std::time::Duration::from_secs(30);
    let exponent = attempt.min(6);
    let scaled = base.saturating_mul(1_u32 << exponent).min(MAX_DELAY);
    let nanos = base.as_nanos();
    let span = u64::try_from(nanos / 2).unwrap_or(u64::MAX).max(1);
    let jitter = if nanos == 0 {
        std::time::Duration::ZERO
    } else {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.subsec_nanos());
        std::time::Duration::from_nanos(u64::from(now) % span)
    };
    scaled.saturating_add(jitter.min(base / 2))
}

fn base_topics() -> Vec<Topic> {
    vec![
        Topic::Workspace,
        Topic::Interactions,
        Topic::Notifications,
        Topic::Preferences,
    ]
}

async fn recv_optional(
    receiver: Option<&mut mpsc::UnboundedReceiver<ConnEvent>>,
) -> Option<ConnEvent> {
    match receiver {
        Some(receiver) => receiver.recv().await,
        None => std::future::pending().await,
    }
}

async fn sleep_optional(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

pub(crate) async fn supervise(
    inner: Arc<ClientInner>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    ready: oneshot::Sender<Result<(), ClientError>>,
) {
    let mut supervisor = Supervisor::new(Arc::clone(&inner));
    let mut shutdown = inner.shutdown.subscribe();
    let mut ready = Some(ready);
    if *shutdown.borrow() {
        if let Some(ready) = ready.take() {
            let _ = ready.send(Err(ClientError::Closed));
        }
        return;
    }
    if let Err(error) = supervisor.connect(&mut shutdown).await {
        if let Some(ready) = ready.take() {
            let _ = ready.send(Err(error));
        }
        return;
    }
    loop {
        if *shutdown.borrow() {
            break;
        }
        let wake = {
            let conn_rx = supervisor
                .connection
                .as_mut()
                .map(|connection| &mut connection.events);
            let reconnect_at = supervisor.reconnect_at;
            tokio::select! {
                biased;
                changed = shutdown.changed() => {
                    let _ = changed;
                    Wake::Shutdown
                }
                command = commands.recv() => Wake::Command(command),
                event = recv_optional(conn_rx) => Wake::Connection(event),
                () = sleep_optional(reconnect_at) => Wake::Reconnect,
            }
        };
        match wake {
            Wake::Shutdown | Wake::Command(None) => break,
            #[cfg(any(test, feature = "test"))]
            Wake::Command(Some(Command::Reconnect)) => {
                supervisor.drop_connection("reconnect requested".into());
            }
            Wake::Command(Some(command)) => {
                supervisor.handle_command(command);
                for _ in 0..63 {
                    let Ok(command) = commands.try_recv() else {
                        break;
                    };
                    #[cfg(any(test, feature = "test"))]
                    if matches!(&command, Command::Reconnect) {
                        supervisor.drop_connection("reconnect requested".into());
                        break;
                    }
                    supervisor.handle_command(command);
                }
                supervisor.flush_subscribes();
            }
            Wake::Connection(Some(ConnEvent::Frame(frame))) => {
                supervisor.handle_frame(*frame, &mut ready);
            }
            Wake::Connection(Some(ConnEvent::Closed(error))) => {
                if let Some(ready) = ready.take() {
                    let _ = ready.send(Err(error));
                    break;
                }
                supervisor.drop_connection(format!("connection closed: {error}"));
            }
            Wake::Connection(None) => {
                if let Some(ready) = ready.take() {
                    let _ = ready.send(Err(ClientError::Disconnected));
                    break;
                }
                supervisor.drop_connection("connection closed".into());
            }
            Wake::Reconnect => {
                supervisor.reconnect_at = None;
                match supervisor.connect(&mut shutdown).await {
                    Ok(()) => {}
                    Err(ClientError::Closed) => break,
                    Err(error) => {
                        if let Some(ready) = ready.take() {
                            let _ = ready.send(Err(error));
                            break;
                        }
                        supervisor.schedule_reconnect();
                    }
                }
            }
        }
    }
    if let Some(ready) = ready.take() {
        let _ = ready.send(Err(ClientError::Closed));
    }
    supervisor.shutdown();
}
