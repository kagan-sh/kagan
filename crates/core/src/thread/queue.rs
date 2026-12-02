//! Messages a chat thread holds while its reply runs, sent one at a time when it ends.

use gpui_kit::{AsyncApp, Entity, WeakEntity};
use kg_domain::{Link, OpError, OpResult, QueuedMessage, ThreadId};

use crate::Thread;
use crate::host::database::Result;
use crate::workspace::{closed, missing};
use crate::{Workspace, WorkspaceEvent};

use super::acp;

/// How many messages one thread waits. No person reaches it; an agent that writes in a loop stops
/// here instead of growing the window.
const LIMIT: usize = 32;

/// What a thread holds until its reply ends, oldest first. A row's id is never reused.
#[derive(Default)]
pub(crate) struct Queue {
    next: u64,
    rows: Vec<QueuedMessage>,
}

/// Where a waiting message goes: after the ones already waiting, or before them because it is
/// being steered.
#[derive(Clone, Copy)]
enum At {
    End,
    Front,
}

impl Queue {
    pub(crate) fn rows(&self) -> &[QueuedMessage] {
        &self.rows
    }

    fn hold(&mut self, text: String, at: At) -> Option<u64> {
        if self.rows.len() >= LIMIT {
            return None;
        }
        self.next += 1;
        let row = QueuedMessage {
            id: self.next,
            text,
        };
        match at {
            At::End => self.rows.push(row),
            At::Front => self.rows.insert(0, row),
        }
        Some(self.next)
    }

    fn set(&mut self, id: u64, text: String) -> bool {
        match self.rows.iter_mut().find(|row| row.id == id) {
            Some(row) => {
                row.text = text;
                true
            }
            None => false,
        }
    }

    fn take(&mut self, id: u64) -> Option<QueuedMessage> {
        let at = self.rows.iter().position(|row| row.id == id)?;
        Some(self.rows.remove(at))
    }

    fn promote(&mut self, id: u64) -> bool {
        match self.take(id) {
            Some(row) => {
                self.rows.insert(0, row);
                true
            }
            None => false,
        }
    }

    fn pop(&mut self) -> Option<QueuedMessage> {
        (!self.rows.is_empty()).then(|| self.rows.remove(0))
    }

    fn replace_front(&mut self, row: QueuedMessage) {
        self.rows.insert(0, row);
    }
}

/// Holds a message until the running reply ends. Called from the one chat send path.
pub(crate) async fn send(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: String,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let number = hold(this, id, text, At::End, cx)?;
    changed(this, id, cx)?;
    Ok(OpResult::Text(format!(
        "Queued as {number}; it sends when the reply ends."
    )))
}

pub(crate) async fn list(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    chat(this, id, cx)?;
    let rows = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get(id)
                .map_or_else(Vec::new, |run| run.queue.rows().to_vec())
        })
        .map_err(closed)?;
    Ok(OpResult::Queued(rows))
}

pub(crate) async fn edit(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    message: u64,
    text: String,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    chat(this, id, cx)?;
    let set = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get_mut(id)
                .is_some_and(|run| run.queue.set(message, text))
        })
        .map_err(closed)?;
    if !set {
        return Err(missing("queued message", &message));
    }
    changed(this, id, cx)?;
    Ok(OpResult::Done)
}

pub(crate) async fn remove(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    message: u64,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    chat(this, id, cx)?;
    let took = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get_mut(id)
                .is_some_and(|run| run.queue.take(message).is_some())
        })
        .map_err(closed)?;
    if !took {
        return Err(missing("queued message", &message));
    }
    changed(this, id, cx)?;
    Ok(OpResult::Done)
}

/// What a steer acts on: text the person just wrote, or a message already waiting.
enum Target {
    Text(String),
    Row(QueuedMessage),
}

impl Target {
    fn text(&self) -> &str {
        match self {
            Self::Text(text) => text,
            Self::Row(row) => &row.text,
        }
    }
}

/// Sends a message now. The agent's reply is cancelled, because ACP has no way to add to a turn
/// that already runs, and the message is sent first when that turn ends.
pub(crate) async fn steer(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: Option<String>,
    message: Option<u64>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    chat(this, id, cx)?;
    let answering =
        crate::thread::thread(this, id, cx)?.read_with(cx, |thread, _| thread.turn.open());
    if !answering {
        // No reply to cancel, so this is an ordinary send.
        let target = match (text, message) {
            (Some(text), _) => Target::Text(text),
            (None, Some(message)) => Target::Row(take(this, id, message, cx)?),
            (None, None) => return Err(nothing_to_steer()),
        };
        return match acp::prompt(this, id, target.text(), cx).await {
            Ok(result) => Ok(result),
            Err(error) => {
                if let Target::Row(row) = target {
                    restore(this, id, row, cx);
                }
                Err(error)
            }
        };
    }
    match (text, message) {
        (Some(text), _) => _ = hold(this, id, text, At::Front, cx)?,
        (None, Some(message)) => promote(this, id, message, cx)?,
        (None, None) => return Err(nothing_to_steer()),
    }
    changed(this, id, cx)?;
    // A reply that ended between the check above and this cancel drained on its own way out, so a
    // refused cancel is the one case where the front still waits for a turn end.
    if acp::cancel(this, id, cx).await.is_err() {
        drain(this, id, cx).await;
    }
    Ok(OpResult::Text(
        "Steering: the reply is cancelled and this message sends next.".into(),
    ))
}

/// Sends the oldest waiting message, once, when a reply ends. The row leaves the queue before the
/// send, so one turn end cannot send a message twice.
pub(crate) async fn drain(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) {
    let row = this
        .update(cx, |workspace, _| {
            workspace.runs.get_mut(id).and_then(|run| run.queue.pop())
        })
        .ok()
        .flatten();
    let Some(row) = row else {
        return;
    };
    let _ = changed(this, id, cx);
    if let Err(error) = acp::prompt(this, id, &row.text, cx).await {
        restore(this, id, row, cx);
        eprintln!("kg: could not send a waiting message: {error}");
    }
}

/// A chat thread, or the refusal a terminal thread gets.
fn chat(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) -> Result<Entity<Thread>> {
    let thread = crate::thread::thread(this, id, cx)?;
    if thread.read_with(cx, |thread, _| thread.record.link) == Link::Acp {
        Ok(thread)
    } else {
        Err(OpError::Invalid(
            "this is a terminal thread, not a chat; only a chat holds queued messages".into(),
        ))
    }
}

fn nothing_to_steer() -> OpError {
    OpError::Invalid("steer needs text or a waiting message".into())
}

fn full() -> OpError {
    OpError::Failed(format!(
        "the thread holds {LIMIT} messages already; remove one first"
    ))
}

fn hold(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: String,
    at: At,
    cx: &mut AsyncApp,
) -> Result<u64> {
    if text.trim().is_empty() {
        return Err(OpError::Invalid("a queued message needs text".into()));
    }
    this.update(cx, |workspace, _| {
        workspace.run_mut(id).queue.hold(text, at)
    })
    .map_err(closed)?
    .ok_or_else(full)
}

fn promote(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    message: u64,
    cx: &mut AsyncApp,
) -> Result<()> {
    let promoted = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get_mut(id)
                .is_some_and(|run| run.queue.promote(message))
        })
        .map_err(closed)?;
    if promoted {
        Ok(())
    } else {
        Err(missing("queued message", &message))
    }
}

fn take(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    message: u64,
    cx: &mut AsyncApp,
) -> Result<QueuedMessage> {
    this.update(cx, |workspace, _| {
        workspace
            .runs
            .get_mut(id)
            .and_then(|run| run.queue.take(message))
    })
    .map_err(closed)?
    .ok_or_else(|| missing("queued message", &message))
}

fn restore(this: &WeakEntity<Workspace>, id: &ThreadId, row: QueuedMessage, cx: &mut AsyncApp) {
    let _ = this.update(cx, |workspace, _| {
        if let Some(run) = workspace.runs.get_mut(id) {
            run.queue.replace_front(row);
        }
    });
}

fn changed(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) -> Result<()> {
    this.update(cx, |_, cx| cx.emit(WorkspaceEvent::Queue(id.clone())))
        .map_err(closed)
}

impl Workspace {
    /// The messages this thread holds until its reply ends, oldest first.
    #[must_use]
    pub fn queued(&self, id: &ThreadId) -> &[QueuedMessage] {
        self.runs.get(id).map_or(&[], |run| run.queue.rows())
    }

    /// A chat whose agent takes prompts and does nothing with them, with a reply already running,
    /// so a window test can type while it answers without starting a program.
    #[cfg(any(test, feature = "test"))]
    pub fn pretend_chat(&mut self, id: &ThreadId, cx: &mut gpui_kit::Context<Self>) {
        self.run_mut(id).acp = Some(crate::thread::acp::Acp::fake(cx));
        if let Some(thread) = self.threads.get(id) {
            let now = cx.background_executor().now();
            thread.update(cx, |thread, cx| {
                thread.turn.apply(super::turn_state::Signal::Prompt, now);
                thread.busy = thread.turn.open();
                cx.notify();
            });
        }
    }
}
