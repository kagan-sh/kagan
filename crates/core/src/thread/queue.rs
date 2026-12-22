//! Messages a chat thread holds while its reply runs, sent one at a time when it ends.

use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{Link, MessageOrigin, OpError, OpResult, QueuedMessage, ThreadId};

use crate::Thread;
use crate::common::{closed, missing};
use crate::host::database::Result;
use crate::{Workspace, WorkspaceEvent};

mod drain;
mod rows;

pub(crate) use drain::{drain, steer};
pub(crate) use rows::Queue;
use rows::{At, DrainState, LIMIT};

/// Holds a message until the running reply ends. Called from the one chat send path.
pub(crate) async fn send(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: String,
    attachments: Vec<kg_domain::Attachment>,
    origin: Option<MessageOrigin>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let number = hold(this, id, text, attachments, origin, At::End, cx)?;
    save(this, id, cx).await?;
    changed(this, id, cx)?;
    let waiting = this
        .update(cx, |workspace, _| workspace.queued(id).len())
        .map_err(closed)?;
    Ok(OpResult::Text(format!(
        "Queued as {number}; {waiting} waiting. Send it now with `kg thread steer {id} --message {number}`."
    )))
}

pub(crate) fn list(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    chat(this, id, cx)?;
    let rows = this
        .update(cx, |workspace, _| workspace.queued(id).to_vec())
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
    let holds_files = this
        .update(cx, |workspace, _| {
            workspace
                .queued(id)
                .iter()
                .find(|row| row.id == message)
                .is_some_and(|row| !row.attachments.is_empty())
        })
        .map_err(closed)?;
    if text.trim().is_empty() && !holds_files {
        return Err(OpError::Invalid(
            "a queued message needs text or a file".into(),
        ));
    }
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
    save(this, id, cx).await?;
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
    save(this, id, cx).await?;
    changed(this, id, cx)?;
    Ok(OpResult::Done)
}

/// Holds a send behind the front row while the reply's end gets ready to take it: the turn is
/// already closed, and only the row's own prompt may open the next one.
pub(crate) fn begin_drain(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) {
    let _ = this.update(cx, |workspace, _| {
        if let Some(run) = workspace.runs.get_mut(id) {
            run.queue.begin_drain();
        }
    });
}

fn chat(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) -> Result<Entity<Thread>> {
    let thread = crate::workspace::thread(this, id, cx)?;
    if thread.read_with(cx, |thread, _| thread.record.link) == Link::Acp {
        Ok(thread)
    } else {
        Err(OpError::Invalid(
            "this is a terminal thread, not a chat; only a chat holds queued messages".into(),
        ))
    }
}

fn full() -> OpError {
    OpError::Failed(format!(
        "the thread holds {LIMIT} messages already; remove one first"
    ))
}

pub(crate) fn draining(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) -> bool {
    this.update(cx, |workspace, _| {
        workspace
            .runs
            .get(id)
            .is_some_and(|run| run.queue.draining())
    })
    .unwrap_or(false)
}

fn hold(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: String,
    attachments: Vec<kg_domain::Attachment>,
    origin: Option<MessageOrigin>,
    at: At,
    cx: &mut AsyncApp,
) -> Result<u64> {
    if text.trim().is_empty() && attachments.is_empty() {
        return Err(OpError::Invalid(
            "a queued message needs text or a file".into(),
        ));
    }
    this.update(cx, |workspace, _| {
        workspace
            .run_mut(id)
            .queue
            .hold(text, attachments, origin, at)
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

fn take_for_send(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    message: u64,
    cx: &mut AsyncApp,
) -> Result<(usize, QueuedMessage)> {
    this.update(cx, |workspace, _| {
        workspace
            .runs
            .get_mut(id)
            .and_then(|run| run.queue.take_for_send(message))
    })
    .map_err(closed)?
    .ok_or_else(|| missing("queued message", &message))
}

fn restore(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    at: usize,
    row: QueuedMessage,
    cx: &mut AsyncApp,
) {
    let _ = this.update(cx, |workspace, _| {
        if let Some(run) = workspace.runs.get_mut(id) {
            run.queue.insert(at, row);
        }
    });
}

pub(crate) fn release(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) {
    let _ = this.update(cx, |workspace, _| {
        if let Some(run) = workspace.runs.get_mut(id) {
            run.queue.release();
        }
    });
}

pub(crate) fn hold_for_edit(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<()> {
    this.update(cx, |workspace, _| {
        let run = workspace.run_mut(id);
        if run.queue.state == DrainState::Sending {
            return Err(OpError::Invalid(
                "a waiting message is being sent; try again".into(),
            ));
        }
        if run.queue.state == DrainState::Held {
            return Err(OpError::Invalid("an edit is already starting".into()));
        }
        run.queue.state = DrainState::Held;
        Ok(())
    })
    .map_err(closed)?
}

async fn save(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) -> Result<()> {
    let rows = this
        .update(cx, |workspace, _| workspace.queued(id).to_vec())
        .map_err(closed)?;
    let database = crate::workspace::database(this, cx)?;
    let id = id.clone();
    database
        .call(move |store| store.save_queued(&id, &rows))
        .await
}

/// Puts back what the last process kept, before any program resumes and sends the front row.
pub(crate) async fn recover(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Result<()> {
    let database = crate::workspace::database(this, cx)?;
    let rows = database.call(|store| store.queued_messages()).await?;
    this.update(cx, |workspace, _| {
        for (id, row) in rows {
            let queue = &mut workspace.run_mut(&id).queue;
            queue.restored(row);
            // The rows that waited own the turn until a session opens and drains the front one, so
            // a send during the agent's start waits behind them.
            queue.begin_drain();
        }
    })
    .map_err(closed)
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
}
