use std::time::{Duration, Instant};

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{EventKind, NoticeSeverity, OpError, Role, ThreadId};

use super::client::AcpEvent;
use super::cursor::cursor_event;
use super::end::turn_done;
use super::map;
use super::session::{Opened, session_opened};
use crate::host::database::Result;
use crate::thread::finish;
use crate::thread::state::EditOutcome;
use crate::thread::terminal::exit_end;
use crate::workspace::clock::closed;
use crate::workspace::core::Workspace;

#[cfg(test)]
#[path = "consume_test.rs"]
mod tests;

pub(super) async fn consume(
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    at: kg_domain::Timestamp,
    again: bool,
    events: async_channel::Receiver<AcpEvent>,
    cx: &mut AsyncApp,
) {
    let Ok(runtime) = crate::workspace::clock::runtime(this, cx) else {
        return;
    };
    let mut pending = None;
    let mut thoughts = ChunkBatcher::new(THOUGHT_FLUSH_AFTER);
    let mut messages = ChunkBatcher::new(MESSAGE_FLUSH_AFTER);
    loop {
        let event = match pending.take() {
            Some(event) => event,
            None => match next_wait(&thoughts, &messages, runtime.now()) {
                Some(wait) => {
                    let receive = Box::pin(events.recv());
                    let timeout = Box::pin(runtime.timer(wait));
                    match futures::future::select(receive, timeout).await {
                        futures::future::Either::Left((received, _)) => match received {
                            Ok(event) => event,
                            Err(_) => break,
                        },
                        futures::future::Either::Right(_) => {
                            let now = runtime.now();
                            if thoughts.waits(now) == Some(Duration::ZERO) {
                                flush_chunks(
                                    this,
                                    &id,
                                    true,
                                    thoughts.take_buffered(),
                                    again,
                                    at,
                                    cx,
                                )
                                .await;
                            }
                            if messages.waits(now) == Some(Duration::ZERO) {
                                flush_chunks(
                                    this,
                                    &id,
                                    false,
                                    messages.take_buffered(),
                                    again,
                                    at,
                                    cx,
                                )
                                .await;
                            }
                            continue;
                        }
                    }
                }
                None => match events.recv().await {
                    Ok(event) => event,
                    Err(_) => break,
                },
            },
        };
        let event = match event {
            AcpEvent::Chunk {
                thought: true,
                text,
                message_id,
            } => {
                flush_chunks(this, &id, false, messages.end(), again, at, cx).await;
                let writes = thoughts.push(message_id, text, runtime.now());
                flush_chunks(this, &id, true, writes, again, at, cx).await;
                continue;
            }
            AcpEvent::Chunk {
                thought: false,
                text,
                message_id,
            } => {
                flush_chunks(this, &id, true, thoughts.end(), again, at, cx).await;
                let text = joined(text, message_id.as_deref(), &events, &mut pending);
                let writes = messages.push(message_id, text, runtime.now());
                flush_chunks(this, &id, false, writes, again, at, cx).await;
                continue;
            }
            other => {
                flush_chunks(this, &id, true, thoughts.end(), again, at, cx).await;
                flush_chunks(this, &id, false, messages.end(), again, at, cx).await;
                other
            }
        };
        let outcome = record(this, &id, event, again, at, cx).await;
        if let Err(error) = outcome {
            crate::log::error(format_args!(
                "could not record what the agent said: {error}"
            ));
        }
    }
    flush_chunks(this, &id, true, thoughts.end(), again, at, cx).await;
    flush_chunks(this, &id, false, messages.end(), again, at, cx).await;
}

const THOUGHT_FLUSH_AFTER: Duration = Duration::from_millis(1500);
const MESSAGE_FLUSH_AFTER: Duration = Duration::from_millis(40);
const CHUNK_FLUSH_BYTES: usize = 4096;

fn next_wait(thoughts: &ChunkBatcher, messages: &ChunkBatcher, now: Instant) -> Option<Duration> {
    match (thoughts.waits(now), messages.waits(now)) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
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
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    thought: bool,
    writes: Vec<(Option<String>, String)>,
    again: bool,
    at: kg_domain::Timestamp,
    cx: &mut AsyncApp,
) {
    for (message_id, text) in writes {
        let event = AcpEvent::Chunk {
            thought,
            text,
            message_id,
        };
        if let Err(error) = record(this, id, event, again, at, cx).await {
            crate::log::error(format_args!(
                "could not record what the agent said: {error}"
            ));
        }
    }
}

async fn record(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    event: AcpEvent,
    again: bool,
    at: kg_domain::Timestamp,
    cx: &mut AsyncApp,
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
            session_opened(this, id, at, again, opened, support, cx).await
        }
        AcpEvent::Log(EventKind::Tool(call)) => tool_event(this, id, call, cx).await,
        AcpEvent::Log(kind) => Workspace::events(this, id.clone(), vec![kind], cx).await,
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
            Workspace::events(this, id.clone(), kinds, cx).await
        }
        AcpEvent::Chunk {
            thought: true,
            text,
            message_id,
        } => {
            let kinds = vec![EventKind::Thought { text, message_id }];
            Workspace::events(this, id.clone(), kinds, cx).await
        }
        AcpEvent::Permission {
            tool,
            options,
            answer,
        } => permission(this, id, tool, options, answer, cx).await,
        AcpEvent::TurnDone { outcome, error } => turn_done(this, id, outcome, error, cx).await,
        AcpEvent::Cursor(cursor) => cursor_event(this, id, cursor, cx).await,
        AcpEvent::Ended { exit, error } => {
            let edit = this
                .update(cx, |workspace, _| {
                    workspace
                        .runs
                        .get_mut(id)
                        .and_then(|run| run.acp.as_mut())
                        .and_then(|acp| acp.edit.take())
                })
                .map_err(|error| OpError::Invalid(error.to_string()))?;
            // The agent is gone: the next prompt starts it again rather than writing to a
            // connection that has ended.
            let cleared = this
                .update(cx, |workspace, _| workspace.run_mut(id).acp = None)
                .map_err(|error| OpError::Invalid(error.to_string()));
            if let Some(edit) = edit {
                let reason = error
                    .clone()
                    .unwrap_or_else(|| "the agent ended".to_owned());
                let _ = edit
                    .opened
                    .send(EditOutcome::FailedBeforeRewind(reason))
                    .await;
                return cleared;
            }
            let forked = {
                let database = crate::workspace::clock::database(this, cx)?;
                let lookup = id.clone();
                database.call(move |store| store.fork_from(&lookup)).await?
            };
            let mut kinds = Vec::new();
            if let Some(_from) = forked {
                kinds.push(EventKind::Notice {
                    severity: NoticeSeverity::Info,
                    text: format!(
                        "The agent could not continue the conversation: {}.",
                        error.as_deref().unwrap_or("the agent ended")
                    ),
                });
            }
            let recorded = if kinds.is_empty() {
                Ok(())
            } else {
                Workspace::events(this, id.clone(), kinds, cx).await
            };
            let ended = finish::ended(this, id.clone(), exit_end(exit, error), cx)
                .await
                .map(|_| ());
            cleared.and(recorded).and(ended)
        }
    }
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
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    call: kg_domain::ToolCall,
    cx: &mut AsyncApp,
) -> Result<()> {
    Workspace::events(this, id.clone(), vec![EventKind::Tool(call)], cx).await
}

async fn permission(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    mut call: kg_domain::ToolCall,
    options: Vec<kg_domain::InteractionOption>,
    answer: async_channel::Sender<crate::workspace::waiting::Reply>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let thread = crate::thread::lookup::thread(this, id, cx)?;
    let (provider, record) = thread.read_with(cx, |thread, _| {
        (
            kg_domain::program_label(&thread.record.provider).clone(),
            thread.record.clone(),
        )
    });
    let is_automation = {
        let database = crate::workspace::clock::database(this, cx)?;
        let lookup = id.clone();
        database
            .call(move |store| store.is_automation_thread(&lookup))
            .await?
    };
    if record.visibility == kg_domain::Visibility::Hidden || is_automation {
        let folder = crate::thread::lookup::thread_folder(this, &thread, cx).ok();
        if let Some(folder) = folder.as_deref()
            && unattended_read_allowed(&call, folder)
            && let Some(allow) = options
                .iter()
                .find(|option| option.role == Some(kg_domain::OptionRole::Primary))
        {
            let _ = answer.try_send(crate::workspace::waiting::Reply {
                option: allow.id.clone(),
                fields: std::collections::BTreeMap::new(),
            });
            call.status = Some(kg_domain::ToolStatus::InProgress);
            return tool_event(this, id, call, cx).await;
        }
        drop(answer);
        call.status = Some(kg_domain::ToolStatus::Failed);
        return tool_event(this, id, call, cx).await;
    }
    let title = format!("{provider} wants to {}", map::phrase(call.kind));
    let asked = crate::thread::interaction::Question {
        title,
        detail: map::detail(&call),
        options,
        fields: None,
        other: false,
    };
    let raised = crate::thread::interaction::raise(this, &thread, asked, answer, true, cx).await;
    let approval = match raised {
        Ok(raised) => {
            let asked = raised.id.clone();
            // The connection keeps what it asked, so Cancel and the end of the turn take back
            // only its own questions. A connection that is already gone leaves the question to
            // the end that settles the thread; when that end has already run, the card stays
            // until the next Stop or a restart.
            this.update(cx, |workspace, _| {
                let acp = workspace.runs.get_mut(id)?.acp.as_mut()?;
                acp.raised.push(raised);
                Some(asked)
            })
            .map_err(closed)?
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
    tool_event(this, id, call, cx).await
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
