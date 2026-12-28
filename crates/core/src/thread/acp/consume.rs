use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kg_domain::{EventKind, NoticeSeverity, OpError, Role, ThreadId};
use kg_terminal::Exit;

use super::EditOutcome;
use super::control::withdraw_questions;
use super::cursor::cursor_event;
use super::end::turn_done;
use super::event::AcpEvent;
use super::map;
use super::session::{Opened, session_opened};
use crate::host::database::Result;
use crate::runtime::Runtime;
use crate::thread::finish;
use crate::thread::finish::exit_end;
use crate::workspace::WorkspaceHandle;

#[cfg(test)]
#[path = "consume_test.rs"]
mod tests;

#[derive(Default)]
pub(crate) struct ChunkStatus {
    pending: AtomicBool,
    done: tokio::sync::Notify,
}

impl ChunkStatus {
    fn mark(&self, pending: bool) {
        let was = self.pending.swap(pending, Ordering::AcqRel);
        if was && !pending {
            self.done.notify_one();
        }
    }

    pub(crate) async fn settled(&self) {
        loop {
            let notified = self.done.notified();
            if !self.pending.load(Ordering::Acquire) {
                return;
            }
            notified.await;
        }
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
    let mut chunks = Chunks::new(handle, &id, at, again, status);
    loop {
        if stop.is_closed() {
            break;
        }
        let received = if let Some(event) = pending.take() {
            Some(Ok(event))
        } else {
            let next = receive(&events, chunks.wait(runtime.now()), &runtime);
            let stopping = stop.recv();
            futures::pin_mut!(next, stopping);
            match futures::future::select(next, stopping).await {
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
        let outcome = record(handle, &id, event, again, at).await;
        if let Err(error) = outcome {
            crate::log::error(format_args!(
                "could not record what the agent said: {error}"
            ));
        }
    }
    chunks.end_all().await;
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

    fn buffered(&self) -> bool {
        self.thoughts.buffered() || self.messages.buffered()
    }

    fn wait(&self, now: Instant) -> Option<Duration> {
        next_wait(&self.thoughts, &self.messages, now)
    }

    async fn write(&self, thought: bool, writes: Vec<(Option<String>, String)>) {
        if !writes.is_empty() || self.buffered() {
            self.status.mark(true);
        }
        flush_chunks(self.handle, self.id, thought, writes, self.again, self.at).await;
        self.status.mark(self.buffered());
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

    fn buffered(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|held| !held.buffered.is_empty())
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
) {
    for (message_id, text) in writes {
        let event = AcpEvent::Chunk {
            thought,
            text,
            message_id,
        };
        if let Err(error) = record(handle, id, event, again, at).await {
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
            session_opened(handle, id, at, again, opened, support).await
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
        AcpEvent::TurnDone { outcome, error } => turn_done(handle, id, outcome, error).await,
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
