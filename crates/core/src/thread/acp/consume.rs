use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use kg_domain::{EventKind, NoticeSeverity, OpError, Role, ThreadId};
use kg_terminal::Exit;

use super::EditOutcome;
use super::control::withdraw_questions;
use super::event::AcpEvent;
use super::map;
use crate::host::database::Result;
use crate::runtime::Runtime;
use crate::thread::finish;
use crate::thread::finish::exit_end;
use crate::workspace::WorkspaceHandle;
use cursor::cursor_event;
use end::turn_done;
use session::{Opened, session_opened};

#[cfg(test)]
#[path = "consume_test.rs"]
mod tests;

const RECEIVING: u8 = 0;
const LOG_RECORD: u8 = 1;
const OTHER_RECORD: u8 = 2;
const DRAINING: u8 = 3;
const DONE: u8 = 4;

#[derive(Default)]
pub(crate) struct ChunkStatus {
    in_flight: AtomicUsize,
    phase: AtomicU8,
    changed: tokio::sync::Notify,
}

impl ChunkStatus {
    fn active(&self) -> ChunkWrite<'_> {
        self.in_flight.fetch_add(1, Ordering::AcqRel);
        ChunkWrite(self)
    }

    fn set_phase(&self, phase: u8) {
        self.phase.store(phase, Ordering::Release);
        self.changed.notify_waiters();
    }

    pub(crate) async fn flush(&self) -> bool {
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            let phase = self.phase.load(Ordering::Acquire);
            if phase == DONE {
                return false;
            }
            if phase == OTHER_RECORD && self.in_flight.load(Ordering::Acquire) == 0 {
                return true;
            }
            notified.await;
        }
    }
}

struct ChunkWrite<'a>(&'a ChunkStatus);

impl Drop for ChunkWrite<'_> {
    fn drop(&mut self) {
        self.0.in_flight.fetch_sub(1, Ordering::AcqRel);
        self.0.changed.notify_waiters();
    }
}

pub(super) async fn consume(
    handle: &WorkspaceHandle,
    id: ThreadId,
    at: kg_domain::Timestamp,
    again: bool,
    events: async_channel::Receiver<AcpEvent>,
    stop: async_channel::Receiver<()>,
    status: Arc<ChunkStatus>,
) {
    let Ok(runtime) = handle.runtime() else {
        return;
    };
    let mut pending = None;
    let mut chunks = Chunks::new(handle, &id, at, again, Arc::clone(&status));
    loop {
        if stop.is_closed() {
            break;
        }
        let received = if let Some(event) = pending.take() {
            Some(Ok(event))
        } else {
            let next = receive(&events, chunks.wait(runtime.now()), &runtime);
            let stopping_signal = stop.recv();
            futures::pin_mut!(next, stopping_signal);
            match futures::future::select(next, stopping_signal).await {
                futures::future::Either::Left((received, _)) => received,
                futures::future::Either::Right(_) => break,
            }
        };
        let event = match received {
            Some(Ok(event)) => event,
            Some(Err(_)) => break,
            None => {
                chunks.due(runtime.now()).await;
                continue;
            }
        };
        let event = match event {
            AcpEvent::Chunk {
                thought: true,
                text,
                message_id,
            } => {
                chunks.end_messages().await;
                chunks.push_thought(message_id, text, runtime.now()).await;
                continue;
            }
            AcpEvent::Chunk {
                thought: false,
                text,
                message_id,
            } => {
                chunks.end_thoughts().await;
                let text = joined(text, message_id.as_deref(), &events, &mut pending);
                chunks.push_message(message_id, text, runtime.now()).await;
                continue;
            }
            other => {
                chunks.end_all().await;
                other
            }
        };
        let log = matches!(event, AcpEvent::Log(_));
        status.set_phase(if log { LOG_RECORD } else { OTHER_RECORD });
        let active = log.then(|| status.active());
        let outcome = record(handle, &id, event, again, at, &status).await;
        drop(active);
        status.set_phase(RECEIVING);
        if let Err(error) = outcome {
            crate::log::error(format_args!(
                "could not record what the agent said: {error}"
            ));
        }
    }
    status.set_phase(DRAINING);
    let draining = status.active();
    drain_queued_chunks(&mut chunks, pending, &events, runtime.now()).await;
    chunks.end_all().await;
    drop(draining);
    status.set_phase(DONE);
}

async fn drain_queued_chunks(
    chunks: &mut Chunks<'_>,
    pending: Option<AcpEvent>,
    events: &async_channel::Receiver<AcpEvent>,
    now: Instant,
) {
    if let Some(event) = pending {
        push_drained_chunk(chunks, event, now).await;
    }
    while let Ok(event) = events.try_recv() {
        push_drained_chunk(chunks, event, now).await;
    }
}

async fn push_drained_chunk(chunks: &mut Chunks<'_>, event: AcpEvent, now: Instant) {
    match event {
        AcpEvent::Chunk {
            thought: true,
            text,
            message_id,
        } => {
            chunks.end_messages().await;
            chunks.push_thought(message_id, text, now).await;
        }
        AcpEvent::Chunk {
            thought: false,
            text,
            message_id,
        } => {
            chunks.end_thoughts().await;
            chunks.push_message(message_id, text, now).await;
        }
        _ => {}
    }
}

const THOUGHT_FLUSH_AFTER: Duration = Duration::from_millis(1500);
const MESSAGE_FLUSH_AFTER: Duration = Duration::from_millis(40);
const CHUNK_FLUSH_BYTES: usize = 4096;

async fn receive(
    events: &async_channel::Receiver<AcpEvent>,
    wait: Option<Duration>,
    runtime: &Runtime,
) -> Option<std::result::Result<AcpEvent, async_channel::RecvError>> {
    let Some(wait) = wait else {
        return Some(events.recv().await);
    };
    let receive = Box::pin(events.recv());
    let timeout = Box::pin(runtime.timer(wait));
    match futures::future::select(receive, timeout).await {
        futures::future::Either::Left((received, _)) => Some(received),
        futures::future::Either::Right(_) => None,
    }
}

fn next_wait(thoughts: &ChunkBatcher, messages: &ChunkBatcher, now: Instant) -> Option<Duration> {
    match (thoughts.waits(now), messages.waits(now)) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

struct Chunks<'a> {
    handle: &'a WorkspaceHandle,
    id: &'a ThreadId,
    at: kg_domain::Timestamp,
    again: bool,
    thoughts: ChunkBatcher,
    messages: ChunkBatcher,
    status: Arc<ChunkStatus>,
}

impl<'a> Chunks<'a> {
    fn new(
        handle: &'a WorkspaceHandle,
        id: &'a ThreadId,
        at: kg_domain::Timestamp,
        again: bool,
        status: Arc<ChunkStatus>,
    ) -> Self {
        Self {
            handle,
            id,
            at,
            again,
            thoughts: ChunkBatcher::new(THOUGHT_FLUSH_AFTER),
            messages: ChunkBatcher::new(MESSAGE_FLUSH_AFTER),
            status,
        }
    }

    fn wait(&self, now: Instant) -> Option<Duration> {
        next_wait(&self.thoughts, &self.messages, now)
    }

    async fn write(&self, thought: bool, writes: Vec<(Option<String>, String)>) {
        let active = self.status.active();
        flush_chunks(
            self.handle,
            self.id,
            thought,
            writes,
            self.again,
            self.at,
            &self.status,
        )
        .await;
        drop(active);
    }

    async fn due(&mut self, now: Instant) {
        let thoughts = self.thoughts.take_due(now);
        let messages = self.messages.take_due(now);
        self.write(true, thoughts).await;
        self.write(false, messages).await;
    }

    async fn end_thoughts(&mut self) {
        let writes = self.thoughts.end();
        self.write(true, writes).await;
    }

    async fn end_messages(&mut self) {
        let writes = self.messages.end();
        self.write(false, writes).await;
    }

    async fn push_thought(&mut self, message_id: Option<String>, text: String, now: Instant) {
        let writes = self.thoughts.push(message_id, text, now);
        self.write(true, writes).await;
    }

    async fn push_message(&mut self, message_id: Option<String>, text: String, now: Instant) {
        let writes = self.messages.push(message_id, text, now);
        self.write(false, writes).await;
    }

    async fn end_all(&mut self) {
        self.end_thoughts().await;
        self.end_messages().await;
    }
}

struct ChunkBatcher {
    flush_after: Duration,
    active: Option<ActiveChunk>,
}

struct ActiveChunk {
    id: Option<String>,
    buffered: String,
    since: Option<Instant>,
}

impl ChunkBatcher {
    fn new(flush_after: Duration) -> Self {
        Self {
            flush_after,
            active: None,
        }
    }

    fn push(
        &mut self,
        message_id: Option<String>,
        text: String,
        now: Instant,
    ) -> Vec<(Option<String>, String)> {
        if let Some(held) = self.active.as_mut()
            && held.id == message_id
        {
            held.buffered.push_str(&text);
            let since = held.since.get_or_insert(now);
            if held.buffered.len() >= CHUNK_FLUSH_BYTES
                || now.saturating_duration_since(*since) >= self.flush_after
            {
                let buffered = std::mem::take(&mut held.buffered);
                held.since = None;
                return vec![(held.id.clone(), buffered)];
            }
            return Vec::new();
        }
        let mut writes = self.take_buffered();
        writes.push((message_id.clone(), text));
        self.active = Some(ActiveChunk {
            id: message_id,
            buffered: String::new(),
            since: None,
        });
        writes
    }

    fn waits(&self, now: Instant) -> Option<Duration> {
        let held = self.active.as_ref()?;
        if held.buffered.is_empty() {
            return None;
        }
        let since = held.since?;
        let held_for = now.saturating_duration_since(since);
        Some(self.flush_after.saturating_sub(held_for))
    }

    fn take_due(&mut self, now: Instant) -> Vec<(Option<String>, String)> {
        if self.waits(now) == Some(Duration::ZERO) {
            self.take_buffered()
        } else {
            Vec::new()
        }
    }

    fn take_buffered(&mut self) -> Vec<(Option<String>, String)> {
        match self.active.as_mut() {
            Some(held) if !held.buffered.is_empty() => {
                let buffered = std::mem::take(&mut held.buffered);
                held.since = None;
                vec![(held.id.clone(), buffered)]
            }
            _ => Vec::new(),
        }
    }

    fn end(&mut self) -> Vec<(Option<String>, String)> {
        let writes = self.take_buffered();
        self.active = None;
        writes
    }
}

async fn flush_chunks(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    thought: bool,
    writes: Vec<(Option<String>, String)>,
    again: bool,
    at: kg_domain::Timestamp,
    status: &ChunkStatus,
) {
    for (message_id, text) in writes {
        let event = AcpEvent::Chunk {
            thought,
            text,
            message_id,
        };
        if let Err(error) = record(handle, id, event, again, at, status).await {
            crate::log::error(format_args!(
                "could not record what the agent said: {error}"
            ));
        }
    }
}

async fn record(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    event: AcpEvent,
    again: bool,
    at: kg_domain::Timestamp,
    status: &ChunkStatus,
) -> Result<()> {
    match event {
        AcpEvent::Session {
            id: session,
            restored,
            options,
            support,
            replay,
            pinned,
        } => {
            let opened = Opened {
                session,
                restored,
                options,
                replay,
                pinned,
            };
            session_opened(handle, id, at, again, opened, support, status).await
        }
        AcpEvent::Log(EventKind::Tool(call)) => tool_event(handle, id, call).await,
        AcpEvent::Log(kind) => handle.events(id.clone(), vec![kind]).await,
        AcpEvent::Chunk {
            thought: false,
            text,
            message_id,
        } => {
            let kinds = vec![EventKind::Message {
                role: Role::Agent,
                text,
                message_id,
                origin: None,
                attachments: Vec::new(),
            }];
            handle.events(id.clone(), kinds).await
        }
        AcpEvent::Chunk {
            thought: true,
            text,
            message_id,
        } => {
            let kinds = vec![EventKind::Thought { text, message_id }];
            handle.events(id.clone(), kinds).await
        }
        AcpEvent::Permission {
            tool,
            options,
            answer,
        } => permission(handle, id, tool, options, answer).await,
        AcpEvent::PermissionsCleared => withdraw_questions(handle, id).await,
        AcpEvent::TurnDone { outcome, error } => {
            turn_done(handle, id, outcome, error, status).await
        }
        AcpEvent::Cursor(cursor) => cursor_event(handle, id, cursor).await,
        AcpEvent::Ended { exit, error } => agent_ended(handle, id, exit, error).await,
    }
}

async fn agent_ended(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    exit: Option<Exit>,
    error: Option<String>,
) -> Result<()> {
    let held_edit = handle
        .update(|workspace, _| {
            workspace
                .runs
                .get_mut(id)
                .and_then(|run| run.acp.as_mut())
                .and_then(|acp| acp.edit.take())
        })
        .map_err(|error| OpError::Invalid(error.to_string()))?;
    // The agent is gone: the next prompt starts it again rather than writing to a
    // connection that has ended.
    let cleared = handle
        .update(|workspace, _| workspace.run_mut(id).acp = None)
        .map_err(|error| OpError::Invalid(error.to_string()));
    if let Some(edit) = held_edit {
        let reason = error.unwrap_or_else(|| "the agent ended".to_owned());
        let _ = edit
            .opened
            .send(EditOutcome::FailedBeforeRewind(reason))
            .await;
        return cleared;
    }
    let database = handle.database()?;
    let lookup = id.clone();
    let forked = database.call(move |store| store.fork_from(&lookup)).await?;
    let recorded = if forked.is_some() {
        let notice = EventKind::Notice {
            severity: NoticeSeverity::Info,
            text: format!(
                "The agent could not continue the conversation: {}.",
                error.as_deref().unwrap_or("the agent ended")
            ),
        };
        handle.events(id.clone(), vec![notice]).await
    } else {
        Ok(())
    };
    let ended = finish::ended(handle, id.clone(), exit_end(exit, error))
        .await
        .map(|_| ());
    cleared.and(recorded).and(ended)
}

// A burst for one message is one write and one event row; anything else stays queued.
fn joined(
    mut text: String,
    message_id: Option<&str>,
    events: &async_channel::Receiver<AcpEvent>,
    pending: &mut Option<AcpEvent>,
) -> String {
    loop {
        match events.try_recv() {
            Ok(AcpEvent::Chunk {
                thought: same_kind,
                text: more,
                message_id: same,
            }) => {
                if same_kind || same.as_deref() != message_id {
                    *pending = Some(AcpEvent::Chunk {
                        thought: same_kind,
                        text: more,
                        message_id: same,
                    });
                    break;
                }
                text.push_str(&more);
            }
            Ok(other) => {
                *pending = Some(other);
                break;
            }
            Err(_) => break,
        }
    }
    text
}

async fn tool_event(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    call: kg_domain::ToolCall,
) -> Result<()> {
    handle.events(id.clone(), vec![EventKind::Tool(call)]).await
}

async fn permission(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    mut call: kg_domain::ToolCall,
    options: Vec<kg_domain::InteractionOption>,
    answer: async_channel::Sender<crate::workspace::Reply>,
) -> Result<()> {
    let (provider, visibility) = handle.read_thread(id, |thread| {
        (
            kg_domain::program_label(&thread.record.provider),
            thread.record.visibility,
        )
    })?;
    let is_automation = {
        let database = handle.database()?;
        let lookup = id.clone();
        database
            .call(move |store| store.is_automation_thread(&lookup))
            .await?
    };
    if visibility == kg_domain::Visibility::Hidden || is_automation {
        let folder = handle.thread_folder(id).ok();
        if let Some(folder) = folder.as_deref()
            && unattended_read_allowed(&call, folder)
            && let Some(allow) = options
                .iter()
                .find(|option| option.role == Some(kg_domain::OptionRole::Primary))
        {
            let _ = answer.try_send(crate::workspace::Reply {
                option: allow.id.clone(),
                fields: std::collections::BTreeMap::new(),
            });
            call.status = Some(kg_domain::ToolStatus::InProgress);
            return tool_event(handle, id, call).await;
        }
        drop(answer);
        call.status = Some(kg_domain::ToolStatus::Failed);
        return tool_event(handle, id, call).await;
    }
    let title = format!("{provider} wants to {}", map::phrase(call.kind));
    let asked = crate::workspace::Question {
        title,
        detail: map::detail(&call),
        options,
        fields: None,
        other: false,
    };
    let raised = handle.raise(id, asked, answer, true).await;
    let approval = match raised {
        Ok(raised) => {
            let asked = raised.id.clone();
            // The connection keeps what it asked, so Cancel and the end of the turn take back
            // only its own questions. A connection that is already gone leaves the question to
            // the end that settles the thread; when that end has already run, the card stays
            // until the next Stop or a restart.
            handle.update(|workspace, _| {
                let acp = workspace.runs.get_mut(id)?.acp.as_mut()?;
                acp.raised.push(raised);
                Some(asked)
            })?
        }
        Err(error) => {
            crate::log::error(format_args!(
                "could not ask about the agent's tool call: {error}"
            ));
            None
        }
    };
    call.status = Some(kg_domain::ToolStatus::Pending);
    call.approval = approval;
    tool_event(handle, id, call).await
}

fn unattended_read_allowed(call: &kg_domain::ToolCall, folder: &std::path::Path) -> bool {
    if !matches!(
        call.kind,
        Some(kg_domain::ToolKind::Read | kg_domain::ToolKind::Search)
    ) || call.locations.is_empty()
    {
        return false;
    }
    let Ok(root) = dunce::canonicalize(folder) else {
        return false;
    };
    call.locations.iter().all(|location| {
        let candidate = std::path::Path::new(&location.path);
        let resolved = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            root.join(candidate)
        };
        let Ok(canonical) = dunce::canonicalize(&resolved) else {
            return false;
        };
        canonical.starts_with(&root)
    })
}

mod end {
    use kg_domain::{ThreadId, ThreadStatus, TurnOutcome};

    use super::super::control::withdraw_questions;
    use crate::host::database::Result;
    use crate::thread::queue;
    use crate::thread::terminal::waiting;
    use crate::thread::turn_state::Signal;
    use crate::workspace::WorkspaceHandle;

    #[cfg(test)]
    #[path = "end_test.rs"]
    mod tests;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum FailureKind {
        Quota,
        Auth,
        Transport,
        Provider,
    }

    impl FailureKind {
        fn tag(self) -> &'static str {
            match self {
                Self::Quota => "quota",
                Self::Auth => "auth",
                Self::Transport => "transport",
                Self::Provider => "provider",
            }
        }

        pub(super) fn classify(error: &str) -> Self {
            let lower = error.to_lowercase();
            let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
            if has(&[
                "quota",
                "budget-limit",
                "budget_limit",
                "rate limit",
                "rate-limit",
                "ratelimit",
                "too many requests",
                "retryafter",
                "retry_after",
                "retry-after",
            ]) || has_code(&lower, "429")
            {
                Self::Quota
            } else if has(&[
                "unauthenticated",
                "unauthorized",
                "auth_error",
                "auth-error",
                "auth error",
                "auth failed",
                "authentication",
                "oauth",
                "forbidden",
                "invalid api key",
                "invalid_api_key",
            ]) || has_code(&lower, "401")
                || has_code(&lower, "403")
            {
                Self::Auth
            } else if has(&[
                "connection",
                "timeout",
                "timed out",
                "network",
                "econn",
                "socket",
                "transport",
                "broken pipe",
                "reset by peer",
            ]) {
                Self::Transport
            } else {
                Self::Provider
            }
        }

        fn retry_after_ms(error: &str) -> Option<u64> {
            const KEYS: &[(&str, bool)] = &[
                ("retry_after_ms", true),
                ("retry-after-ms", true),
                ("retryafterms", true),
                ("retry_after_seconds", false),
                ("retry-after-seconds", false),
                ("retryafterseconds", false),
                ("retry-after", false),
                ("retry_after", false),
                ("retryafter", false),
            ];
            let lower = error.to_lowercase();
            let bytes = lower.as_bytes();
            let mut at = 0;
            while at < bytes.len() {
                if !lower.is_char_boundary(at) {
                    at += 1;
                    continue;
                }
                let mut found = None;
                for (key, millis) in KEYS {
                    if lower[at..].starts_with(key) {
                        found = Some((key.len(), *millis));
                        break;
                    }
                }
                if let Some((len, millis)) = found {
                    let mut digits = at + len;
                    while digits < bytes.len()
                        && matches!(
                            bytes[digits],
                            b':' | b'=' | b'"' | b'\'' | b' ' | b'\t' | b'\n' | b'\r'
                        )
                    {
                        digits += 1;
                    }
                    let start = digits;
                    while digits < bytes.len() && bytes[digits].is_ascii_digit() {
                        digits += 1;
                    }
                    if start != digits {
                        let wait: u64 = lower[start..digits].parse().ok()?;
                        return Some(if millis {
                            wait
                        } else {
                            wait.checked_mul(1_000)?
                        });
                    }
                    at += len;
                } else {
                    at += 1;
                }
            }
            None
        }

        fn wait(ms: u64) -> String {
            if ms < 1_000 {
                format!("{ms}ms")
            } else if ms < 60_000 {
                format!("{}s", ms / 1_000)
            } else {
                format!("{}m", ms / 60_000)
            }
        }
    }

    fn has_code(haystack: &str, code: &str) -> bool {
        haystack.match_indices(code).any(|(at, _)| {
            let before = haystack[..at]
                .bytes()
                .last()
                .is_none_or(|cell| !cell.is_ascii_digit());
            let after = haystack[at + code.len()..]
                .bytes()
                .next()
                .is_none_or(|cell| !cell.is_ascii_digit());
            before && after
        })
    }

    pub(super) fn tagged(outcome: TurnOutcome, error: Option<String>) -> Option<String> {
        if outcome != TurnOutcome::Failed {
            return error;
        }
        let text = error?;
        let kind = FailureKind::classify(&text);
        let wait = FailureKind::retry_after_ms(&text).map_or_else(String::new, |ms| {
            format!(", retry in {}", FailureKind::wait(ms))
        });
        Some(format!("{text} [{}{wait}]", kind.tag()))
    }

    pub(super) async fn turn_done(
        handle: &WorkspaceHandle,
        id: &ThreadId,
        outcome: TurnOutcome,
        error: Option<String>,
        chunk_status: &super::ChunkStatus,
    ) -> Result<()> {
        let (status, open) =
            handle.read_thread(id, |thread| (thread.record.status, thread.turn.open()))?;
        if status != ThreadStatus::Active || !open {
            return Ok(());
        }
        let now = handle.runtime()?.now();
        handle.update_thread(id, |thread| {
            thread.turn.apply(Signal::PromptDone, now);
            thread.busy = thread.turn.open();
        })?;
        handle.wake_watch()?;
        let ending = queue::begin_end(handle, id);
        handle.hold(crate::workspace::Hold::TurnEnd).await;
        let ended = withdraw_questions(handle, id).await;
        let ended = match ended {
            Ok(()) => {
                let _writing = chunk_status.active();
                waiting(handle, id.clone(), Some((outcome, tagged(outcome, error)))).await
            }
            Err(error) => Err(error),
        };
        drop(ending);
        queue::drain(handle, id).await;
        ended
    }
}

mod cursor {
    use kg_domain::{Cursor, EventKind, Role, ThreadId};

    use super::super::event::Replay;
    use super::super::map;
    use crate::host::database::Result;
    use crate::workspace::WorkspaceHandle;

    pub(super) async fn align(
        handle: &WorkspaceHandle,
        id: &ThreadId,
        replay: &Replay,
    ) -> Result<()> {
        if replay.cursors.is_empty() {
            return Ok(());
        }
        let database = handle.database()?;
        let lookup = id.clone();
        let rows: Vec<(u64, String)> = database
            .call(move |store| {
                let events = store.events(
                    &lookup,
                    kg_store::SeqRange::ALL,
                    None,
                    kg_domain::Order::Asc,
                    Some("message"),
                )?;
                Ok(events
                    .into_iter()
                    .filter_map(|event| match event.kind {
                        EventKind::Message {
                            role: Role::User,
                            text,
                            ..
                        } => Some((event.seq, text)),
                        _ => None,
                    })
                    .collect())
            })
            .await?;
        if replay.messages.len() > rows.len() {
            return Ok(());
        }
        let offset = rows.len() - replay.messages.len();
        let aligned = replay.messages.iter().zip(rows.iter().skip(offset)).all(
            |((_, replayed), (_, stored))| {
                stored.trim().is_empty() || replayed.trim().contains(stored.trim())
            },
        );
        if !aligned {
            return Ok(());
        }
        let mut by_seq: std::collections::BTreeMap<u64, Cursor> = std::collections::BTreeMap::new();
        let mut placed: Vec<(String, u64)> = Vec::new();
        for cursor in &replay.cursors {
            let Some(at) = replay
                .messages
                .iter()
                .position(|(id, _)| id.as_deref() == Some(cursor.message.as_str()))
            else {
                return Ok(());
            };
            let seq = rows[offset + at].0;
            placed.push((cursor.message.clone(), seq));
            if cursor.fork {
                by_seq.insert(seq, cursor.point.clone());
            } else {
                by_seq.remove(&seq);
            }
        }
        let points: Vec<(u64, Cursor)> = by_seq.into_iter().collect();
        let Some(conversation) = database.conversation(id).await? else {
            return Ok(());
        };
        let lookup = id.clone();
        database
            .call(move |store| store.replace_fork_points(&lookup, &conversation, &points))
            .await?;
        handle.update(|workspace, _| {
            if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
                for (message, seq) in placed {
                    acp.placed.insert(message, seq);
                }
            }
        })?;
        handle.refresh().await
    }

    pub(super) async fn cursor_event(
        handle: &WorkspaceHandle,
        id: &ThreadId,
        cursor: map::Cursor,
    ) -> Result<()> {
        let placed = handle.update(|workspace, _| {
            workspace
                .runs
                .get(id)
                .and_then(|run| run.acp.as_ref())
                .and_then(|acp| acp.placed.get(&cursor.message).copied())
        })?;
        if let Some(seq) = placed {
            return place_cursor(handle, id, seq, &cursor).await;
        }
        if !handle.read_thread(id, |thread| thread.turn.open())? {
            return Ok(());
        }
        let prompted = handle.update(|workspace, _| {
            workspace
                .runs
                .get_mut(id)
                .and_then(|run| run.acp.as_mut())
                .and_then(|acp| acp.prompted.take())
        })?;
        let Some(seq) = prompted else {
            return Ok(());
        };
        handle.update(|workspace, _| {
            if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
                acp.placed.insert(cursor.message.clone(), seq);
            }
        })?;
        place_cursor(handle, id, seq, &cursor).await
    }

    pub(super) async fn place_cursor(
        handle: &WorkspaceHandle,
        id: &ThreadId,
        seq: u64,
        cursor: &map::Cursor,
    ) -> Result<()> {
        let database = handle.database()?;
        let Some(conversation) = database.conversation(id).await? else {
            return Ok(());
        };
        let lookup = id.clone();
        let point = cursor.point.clone();
        let fork = cursor.fork;
        database
            .call(move |store| {
                if fork {
                    store.put_fork_point(&lookup, seq, &conversation, &point)
                } else {
                    store.drop_fork_point(&lookup, seq)
                }
            })
            .await?;
        handle.refresh().await
    }
}

mod session {
    use kg_domain::{Conversation, EventKind, NoticeSeverity, ThreadId, ThreadStatus};

    use super::super::control::send;
    use super::super::event::{Replay, Restored, SessionSupport};
    use super::super::link::AcpCommand;
    use super::super::link::{Edit, EditOutcome};
    use super::super::option::{
        agent_options, carried, default_mode, kept, last_options, mode_name, settled,
    };
    use super::super::prompt::edit_turn;
    use super::cursor::align;
    use crate::host::database::Result;
    use crate::thread::status::status;
    use crate::workspace::WorkspaceHandle;

    const NOT_RESTORED: &str =
        "This is a new chat with the agent; the earlier conversation is not restored.";
    const REWOUND: &str = "This conversation was rewound to before this message; files the removed replies changed are still in the folder.";

    fn edit_lead(edit: &Edit) -> String {
        if edit.history.trim().is_empty() {
            REWOUND.to_owned()
        } else {
            format!("{}\n\n{REWOUND}", edit.history.trim())
        }
    }

    pub(super) async fn session_opened(
        handle: &WorkspaceHandle,
        id: &ThreadId,
        at: kg_domain::Timestamp,
        again: bool,
        opened: Opened,
        support: SessionSupport,
        status: &super::ChunkStatus,
    ) -> Result<()> {
        let edit = handle.update(|workspace, _| {
            workspace
                .runs
                .get_mut(id)
                .and_then(|run| run.acp.as_mut())
                .and_then(|acp| {
                    acp.files = Some(support.files);
                    acp.note = support.note;
                    acp.edit.take()
                })
        })?;
        if let Some(edit) = &edit {
            handle.hold(crate::workspace::Hold::Rewind).await;
            let _active = status.active();
            let rewind = vec![EventKind::Rewound {
                before_seq: edit.seq,
            }];
            handle.events(id.clone(), rewind).await?;
            edit.rewound
                .store(true, std::sync::atomic::Ordering::Release);
        }
        let Opened {
            session,
            restored,
            options,
            replay,
            pinned,
        } = opened;
        let opened_result: Result<()> = async {
            named(
                handle,
                id,
                at,
                again,
                Named {
                    session,
                    restored: &restored,
                    options: &options,
                    pinned: &pinned,
                    seeded: edit.as_ref().is_some_and(|edit| edit.cursor.is_none()),
                },
            )
            .await?;
            let database = handle.database()?;
            let lookup = id.clone();
            database
                .call(move |store| store.set_forks(&lookup, support.forks))
                .await?;
            handle.refresh().await?;
            align(handle, id, &replay).await?;
            Ok(())
        }
        .await;
        if let Err(error) = opened_result {
            if let Some(edit) = edit {
                let _ = edit
                    .opened
                    .send(EditOutcome::FailedAfterRewind(error.to_string()))
                    .await;
            }
            return Err(error);
        }
        let Some(edit) = edit else {
            crate::thread::queue::drain(handle, id).await;
            return Ok(());
        };
        send_edit(handle, id, edit).await
    }

    async fn send_edit(handle: &WorkspaceHandle, id: &ThreadId, edit: Edit) -> Result<()> {
        let lead = edit_lead(&edit);
        let result = edit_turn(
            handle,
            id,
            &edit.text,
            edit.attachments,
            super::super::prompt::Opening::Edit(&lead),
            None,
        )
        .await;
        match result {
            Ok(_) => {
                let _ = edit.opened.send(EditOutcome::Opened).await;
                Ok(())
            }
            Err(error) => {
                let _ = edit
                    .opened
                    .send(EditOutcome::FailedAfterRewind(error.to_string()))
                    .await;
                Err(error)
            }
        }
    }

    async fn initial_options(
        handle: &WorkspaceHandle,
        id: &ThreadId,
        options: &[kg_domain::ThreadOption],
        again: bool,
        pinned: &[String],
    ) -> Result<Vec<(String, String)>> {
        if again {
            return Ok(without_pinned(
                kept(&last_options(handle, id).await?, options),
                pinned,
            ));
        }
        let (provider, mut parent_id) = handle.read_thread(id, |thread| {
            (
                thread.record().provider.clone(),
                thread.record().parent_thread_id.clone(),
            )
        })?;
        if parent_id.is_none() {
            let database = handle.database()?;
            let lookup = id.clone();
            parent_id = database
                .call(move |store| store.fork_from(&lookup))
                .await?
                .map(|from| from.thread);
        }
        let parent_options = match parent_id {
            Some(parent_id) => last_options(handle, &parent_id).await?,
            None => Vec::new(),
        };
        let mut asked = if parent_options.is_empty() {
            carried(&agent_options(handle, provider).await?, options)
        } else {
            carried(&parent_options, options)
        };
        let has_mode = asked.iter().any(|(id, _)| {
            options
                .iter()
                .find(|option| &option.id == id)
                .is_some_and(kg_domain::ThreadOption::is_mode)
        });
        if !has_mode {
            let database = handle.database()?;
            let preferred = database
                .call(|store| store.setting(kg_domain::prefs::DEFAULT_ACP_MODE))
                .await?;
            if let Some(preferred) = preferred.as_ref().and_then(serde_json::Value::as_str)
                && let Some(chosen) = default_mode(options, preferred)
            {
                asked.push(chosen);
            }
        }
        Ok(without_pinned(asked, pinned))
    }

    fn without_pinned(asked: Vec<(String, String)>, pinned: &[String]) -> Vec<(String, String)> {
        asked
            .into_iter()
            .filter(|(id, _)| !pinned.contains(id))
            .collect()
    }

    pub(super) struct Opened {
        pub(super) session: String,
        pub(super) restored: Restored,
        pub(super) options: Vec<kg_domain::ThreadOption>,
        pub(super) replay: Replay,
        pub(super) pinned: Vec<String>,
    }

    struct Named<'a> {
        session: String,
        restored: &'a Restored,
        options: &'a [kg_domain::ThreadOption],
        pinned: &'a [String],
        seeded: bool,
    }

    async fn named(
        handle: &WorkspaceHandle,
        id: &ThreadId,
        at: kg_domain::Timestamp,
        again: bool,
        opened: Named<'_>,
    ) -> Result<()> {
        let Named {
            session,
            restored,
            options,
            pinned,
            seeded,
        } = opened;
        handle.thread(id)?;
        handle
            .events_at(id.clone(), at, vec![EventKind::Started])
            .await?;
        status(handle, id, ThreadStatus::Active).await?;
        let asked = initial_options(handle, id, options, again, pinned).await?;
        if !options.is_empty() {
            let kinds = vec![EventKind::Options {
                options: options.to_vec(),
            }];
            handle.events(id.clone(), kinds).await?;
        }
        for (option, value) in asked {
            if settled(options, &option, &value) {
                continue;
            }
            let named = mode_name(options, &option, &value);
            let _ = send(handle, id, AcpCommand::SetOption { option, value });
            if let Some(name) = named {
                notice(handle, id, &format!("Mode restored: {name}")).await?;
            }
        }
        let database = handle.database()?;
        let conversation = match session.parse::<Conversation>() {
            Ok(conversation) => conversation,
            Err(error) => {
                let kinds = vec![EventKind::Notice {
                    severity: NoticeSeverity::Warning,
                    text: format!("the agent named a session kagan cannot store: {error}"),
                }];
                return handle.events(id.clone(), kinds).await;
            }
        };
        let previous = database.conversation(id).await?;
        let thread_id = id.clone();
        let saved = database
            .call(move |store| store.claim_conversation(&thread_id, &conversation, previous, at))
            .await?;
        if !saved {
            let kinds = vec![EventKind::Notice {
                severity: NoticeSeverity::Warning,
                text: "the agent named a session another thread holds, so kagan did not store it"
                    .into(),
            }];
            handle.events(id.clone(), kinds).await?;
        }
        match restored {
            Restored::Loaded | Restored::Forked => Ok(()),
            Restored::New if !again || seeded => Ok(()),
            Restored::New => notice(handle, id, NOT_RESTORED).await,
            Restored::Refused(error) => {
                let text = format!(
                    "the agent could not load the earlier conversation, so this is a new chat: {error}"
                );
                notice(handle, id, &text).await
            }
        }
    }

    async fn notice(handle: &WorkspaceHandle, id: &ThreadId, text: &str) -> Result<()> {
        let kinds = vec![EventKind::Notice {
            severity: NoticeSeverity::Info,
            text: text.to_owned(),
        }];
        handle.events(id.clone(), kinds).await
    }
}
