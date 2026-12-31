use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

use kg_domain::{HostProjection, OpResult, ThreadId};
use kg_protocol::{ClientFrame, FrameResult, GridSnapshot, HostEvent, HostFrame, Topic};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
    time::Instant,
};

use crate::{
    error::ClientError,
    events::{ClientEvent, ClientInner, Command, Failure, Outstanding, SessionAuth},
    noise::{ConnEvent, ConnectionParts, open_connection, reader_task, writer_task},
    policy::{
        backoff_delay, base_topics, has_stale_receipt, recv_optional, replayable_frame,
        sleep_optional,
    },
    state::ConnectionState,
};

pub(crate) const MAX_OUTBOX: usize = 64;

struct Connection {
    writer: mpsc::Sender<ClientFrame>,
    events: mpsc::UnboundedReceiver<ConnEvent>,
    reader: JoinHandle<()>,
    writer_task: JoinHandle<()>,
}

#[derive(Default)]
struct Subscriptions {
    threads: BTreeMap<ThreadId, Option<u64>>,
    terminals: BTreeSet<(ThreadId, Option<u32>)>,
}

struct Supervisor {
    inner: Arc<ClientInner>,
    connection: Option<Connection>,
    subscriptions: Subscriptions,
    pending: BTreeMap<u64, Outstanding>,
    outbox: VecDeque<(u64, ClientFrame)>,
    pending_subscribe: BTreeMap<Option<u64>, Vec<Topic>>,
    reconnect_at: Option<Instant>,
    reconnect_attempt: u32,
    next_ping: Option<Instant>,
    pending_ping: Option<(u64, Instant)>,
    ping_seq: u64,
    suspended: bool,
}

enum Wake {
    Shutdown,
    Command(Option<Command>),
    Connection(Option<ConnEvent>),
    Timer,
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
            next_ping: None,
            pending_ping: None,
            ping_seq: 0,
            suspended: false,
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
                self.drop_connection("connection closed".into(), true);
                return;
            }
        }
    }

    fn schedule_reconnect(&mut self) {
        if self.suspended {
            self.reconnect_at = None;
            return;
        }
        let delay = backoff_delay(self.inner.config.reconnect_delay, self.reconnect_attempt);
        self.reconnect_attempt = self.reconnect_attempt.saturating_add(1);
        self.reconnect_at = Some(Instant::now() + delay);
    }

    fn publish(&self, event: ClientEvent) {
        let _ = self.inner.events.send(event);
    }

    fn try_send(&self, frame: ClientFrame) -> bool {
        self.connection
            .as_ref()
            .is_some_and(|connection| connection.writer.try_send(frame).is_ok())
    }

    fn mark_sent(&mut self, id: u64) {
        if let Some(pending) = self.pending.get_mut(&id) {
            pending.mark_sent();
        }
    }

    fn queue(&mut self, id: u64, frame: ClientFrame, pending: Outstanding) {
        let replayable = pending.replayable();
        if let Some(sender) = self
            .connection
            .as_ref()
            .map(|connection| connection.writer.clone())
        {
            match sender.try_send(frame) {
                Ok(()) => {
                    self.pending.insert(id, pending);
                    self.mark_sent(id);
                    return;
                }
                Err(error) => {
                    let frame = match error {
                        mpsc::error::TrySendError::Closed(frame)
                        | mpsc::error::TrySendError::Full(frame) => frame,
                    };
                    self.drop_connection("connection closed".into(), true);
                    self.queue_outbox(id, frame, pending, replayable);
                    return;
                }
            }
        }
        self.queue_outbox(id, frame, pending, replayable);
    }

    fn queue_outbox(
        &mut self,
        id: u64,
        frame: ClientFrame,
        pending: Outstanding,
        replayable: bool,
    ) {
        if !replayable {
            pending.fail(Failure::Disconnected);
            return;
        }
        if self.outbox.len() >= MAX_OUTBOX {
            pending.fail(Failure::QueueFull);
            return;
        }
        self.outbox.push_back((id, frame));
        self.pending.insert(id, pending);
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
            writer,
            handshake_hash,
            host_id,
            scope,
        } = parts;
        let (event_tx, events) = mpsc::unbounded_channel();
        let (writer_tx, writer_rx) = mpsc::channel(MAX_OUTBOX);
        let reader = tokio::spawn(reader_task(receiver, event_tx.clone()));
        let writer_task = tokio::spawn(writer_task(writer, writer_rx, event_tx));
        self.connection = Some(Connection {
            writer: writer_tx,
            events,
            reader,
            writer_task,
        });
        *self.inner.lock_session() = Some(SessionAuth {
            host_id,
            handshake_hash,
            scope,
        });
        self.inner.set_connection(ConnectionState::Connected);
        self.reconnect_at = None;
        self.reconnect_attempt = 0;
        self.pending_ping = None;
        self.next_ping = Some(Instant::now() + self.inner.config.ping_interval);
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
                if sender.try_send(frame).is_err() {
                    self.drop_connection("connection closed".into(), true);
                    return;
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
            match sender.try_send(frame) {
                Ok(()) => self.mark_sent(id),
                Err(error) => {
                    let frame = match error {
                        mpsc::error::TrySendError::Closed(frame)
                        | mpsc::error::TrySendError::Full(frame) => frame,
                    };
                    self.outbox.push_front((id, frame));
                    self.drop_connection("connection closed".into(), true);
                    return;
                }
            }
        }
    }

    fn queue_request(
        &mut self,
        id: u64,
        frame: ClientFrame,
        reply: oneshot::Sender<Result<OpResult, ClientError>>,
    ) {
        let replayable = replayable_frame(&frame);
        let deadline = Instant::now() + self.inner.config.request_timeout;
        self.queue(
            id,
            frame,
            Outstanding::Op {
                reply,
                sent: false,
                replayable,
                deadline,
            },
        );
    }

    fn queue_grid(
        &mut self,
        id: u64,
        thread_id: ThreadId,
        terminal: Option<u32>,
        reply: oneshot::Sender<Result<Option<GridSnapshot>, ClientError>>,
    ) {
        let frame = ClientFrame::Grid {
            id,
            thread_id: thread_id.clone(),
            terminal,
        };
        let deadline = Instant::now() + self.inner.config.request_timeout;
        self.queue(
            id,
            frame,
            Outstanding::Grid {
                thread_id,
                terminal,
                reply: Some(reply),
                sent: false,
                deadline,
            },
        );
    }

    fn send_if_connected(&mut self, frame: ClientFrame) {
        if self.connection.is_some() && !self.try_send(frame) {
            self.drop_connection("connection closed".into(), true);
        }
    }

    fn handle_command(&mut self, command: Command) {
        match command {
            Command::Request { id, frame, reply } => {
                self.flush_subscribes();
                self.queue_request(id, *frame, reply);
            }
            Command::GridRequest {
                id,
                thread_id,
                terminal,
                reply,
            } => {
                self.flush_subscribes();
                self.queue_grid(id, thread_id, terminal, reply);
            }
            Command::SubscribeThread {
                thread_id,
                since_seq,
            } => {
                let cursor = self
                    .subscriptions
                    .threads
                    .entry(thread_id.clone())
                    .or_insert(since_seq);
                if let (Some(existing), Some(seq)) = (cursor.as_mut(), since_seq)
                    && seq > *existing
                {
                    *existing = seq;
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
            Command::UnsubscribeThread { thread_id } => {
                self.flush_subscribes();
                self.subscriptions.threads.remove(&thread_id);
                self.send_if_connected(ClientFrame::Unsubscribe {
                    topics: vec![Topic::ThreadEvents { thread_id }],
                });
            }
            Command::UnsubscribeTerminal {
                thread_id,
                terminal,
            } => {
                self.flush_subscribes();
                self.subscriptions
                    .terminals
                    .remove(&(thread_id.clone(), terminal));
                self.inner
                    .lock_state()
                    .grids
                    .remove(&(thread_id.clone(), terminal));
                let still_needed = self
                    .subscriptions
                    .terminals
                    .iter()
                    .any(|(subscribed, _)| subscribed == &thread_id);
                if !still_needed {
                    self.send_if_connected(ClientFrame::Unsubscribe {
                        topics: vec![Topic::TerminalScreen { thread_id }],
                    });
                }
            }
            Command::Reconnect => {
                self.suspended = false;
                self.drop_connection("reconnect requested".into(), true);
            }
            Command::Suspend => {
                self.suspended = true;
                if self.connection.is_some() {
                    self.drop_connection("suspended".into(), false);
                } else {
                    self.inner.set_connection(ConnectionState::Disconnected);
                    self.reconnect_at = None;
                    self.outbox.clear();
                    for (_, pending) in std::mem::take(&mut self.pending) {
                        pending.fail(Failure::Disconnected);
                    }
                }
            }
            Command::Resume => {
                self.suspended = false;
                if self.connection.is_none() {
                    self.inner.set_connection(ConnectionState::Reconnecting);
                    self.reconnect_attempt = 0;
                    self.reconnect_at = Some(Instant::now());
                }
            }
        }
    }

    fn drop_connection(&mut self, reason: String, reconnect: bool) {
        if let Some(connection) = self.connection.take() {
            connection.reader.abort();
            connection.writer_task.abort();
        }
        self.inner.set_connection(if reconnect {
            ConnectionState::Reconnecting
        } else {
            ConnectionState::Disconnected
        });
        *self.inner.lock_session() = None;
        self.next_ping = None;
        self.pending_ping = None;
        self.inner.lock_state().prefs.clear();
        self.pending_subscribe.clear();
        let stale: BTreeSet<u64> = self
            .outbox
            .iter()
            .filter(|(_, frame)| has_stale_receipt(frame))
            .map(|(id, _)| *id)
            .collect();
        if reconnect {
            self.outbox
                .retain(|(id, frame)| !stale.contains(id) && replayable_frame(frame));
        } else {
            self.outbox.clear();
        }
        let pending = std::mem::take(&mut self.pending);
        for (id, pending) in pending {
            if !reconnect || pending.sent() || !pending.replayable() || stale.contains(&id) {
                pending.fail(Failure::Disconnected);
            } else {
                self.pending.insert(id, pending);
            }
        }
        self.publish(ClientEvent::Disconnected { reason });
        if reconnect {
            self.schedule_reconnect();
        } else {
            self.reconnect_at = None;
        }
    }

    fn shutdown(&mut self) {
        if let Some(connection) = self.connection.take() {
            connection.reader.abort();
            connection.writer_task.abort();
        }
        self.inner.set_connection(ConnectionState::Disconnected);
        *self.inner.lock_session() = None;
        self.next_ping = None;
        self.pending_ping = None;
        for (_, pending) in std::mem::take(&mut self.pending) {
            pending.fail(Failure::Closed);
        }
        self.outbox.clear();
        self.pending_subscribe.clear();
    }

    fn timer_deadline(&self) -> Option<Instant> {
        let pending_expiry = self.pending.values().map(Outstanding::deadline).min();
        let ping = if let Some((_, deadline)) = self.pending_ping {
            Some(deadline)
        } else if self.connection.is_some() {
            self.next_ping
        } else {
            None
        };
        [pending_expiry, ping].into_iter().flatten().min()
    }

    fn on_timer(&mut self) {
        let now = Instant::now();
        if let Some((_, deadline)) = self.pending_ping
            && now >= deadline
        {
            self.drop_connection("pong timeout".into(), true);
            return;
        }
        if self.connection.is_some()
            && self.pending_ping.is_none()
            && self.next_ping.is_some_and(|deadline| now >= deadline)
        {
            self.ping_seq = self.ping_seq.wrapping_add(1);
            let seq = self.ping_seq;
            if self.try_send(ClientFrame::Ping { seq }) {
                self.pending_ping = Some((seq, now + self.inner.config.pong_timeout));
                self.next_ping = None;
            } else {
                self.drop_connection("connection closed".into(), true);
                return;
            }
        }
        self.expire_pending(now);
    }

    fn expire_pending(&mut self, now: Instant) {
        let expired: Vec<u64> = self
            .pending
            .iter()
            .filter(|(_, pending)| pending.deadline() <= now)
            .map(|(id, _)| *id)
            .collect();
        for id in expired {
            if let Some(pending) = self.pending.remove(&id) {
                pending.fail(Failure::Timeout);
            }
            self.outbox.retain(|(outbox_id, _)| *outbox_id != id);
        }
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
                    let subscribed = self
                        .subscriptions
                        .terminals
                        .contains(&(thread_id.clone(), terminal));
                    let version = if subscribed {
                        grid.as_ref().map(|snapshot| {
                            self.inner
                                .lock_state()
                                .apply_grid_snapshot(&thread_id, terminal, snapshot)
                        })
                    } else {
                        None
                    };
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
            HostFrame::Pong { seq } => {
                if self
                    .pending_ping
                    .is_some_and(|(pending_seq, _)| pending_seq == seq)
                {
                    self.pending_ping = None;
                    self.next_ping = Some(Instant::now() + self.inner.config.ping_interval);
                }
            }
            HostFrame::PairRedeemed { .. } => {}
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
                    .or_insert(Some(event.seq));
                if cursor.is_none_or(|seq| event.seq > seq) {
                    *cursor = Some(event.seq);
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
        let outcome = self.inner.lock_state().apply_grid_update(update);
        match outcome {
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
                            deadline: Instant::now() + self.inner.config.request_timeout,
                        },
                    );
                } else if self.connection.is_some() {
                    self.drop_connection("connection closed".into(), true);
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
                *cursor,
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
                    deadline: Instant::now() + self.inner.config.request_timeout,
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
            self.drop_connection("connection closed".into(), true);
        }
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
            let reconnect_at = supervisor.reconnect_at;
            let timer_at = supervisor.timer_deadline();
            let conn_rx = supervisor
                .connection
                .as_mut()
                .map(|connection| &mut connection.events);
            tokio::select! {
                biased;
                changed = shutdown.changed() => {
                    let _ = changed;
                    Wake::Shutdown
                }
                command = commands.recv() => Wake::Command(command),
                event = recv_optional(conn_rx) => Wake::Connection(event),
                () = sleep_optional(timer_at) => Wake::Timer,
                () = sleep_optional(reconnect_at) => Wake::Reconnect,
            }
        };
        match wake {
            Wake::Shutdown | Wake::Command(None) => break,
            Wake::Command(Some(command)) => {
                supervisor.handle_command(command);
                for _ in 0..63 {
                    let Ok(command) = commands.try_recv() else {
                        break;
                    };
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
                supervisor.drop_connection(format!("connection closed: {error}"), true);
            }
            Wake::Connection(None) => {
                if let Some(ready) = ready.take() {
                    let _ = ready.send(Err(ClientError::Disconnected));
                    break;
                }
                supervisor.drop_connection("connection closed".into(), true);
            }
            Wake::Timer => supervisor.on_timer(),
            Wake::Reconnect => {
                supervisor.reconnect_at = None;
                if supervisor.suspended {
                    continue;
                }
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
