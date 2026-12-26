//! Messages a chat thread holds while its reply runs, sent one at a time when it ends.

use kg_domain::{Link, MessageOrigin, OpError, OpResult, QueuedMessage, ThreadId};

use crate::Workspace;
use crate::common::missing;
use crate::host::database::Result;
use crate::workspace::{WorkspaceEvent, WorkspaceHandle};

mod drain;
mod rows;

pub(crate) use drain::{drain, send_row};
pub(super) use rows::At;
pub(crate) use rows::Queue;
use rows::{DrainState, LIMIT};

/// Holds a message until the running reply ends. Called from the one chat send path.
pub(crate) async fn send(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: String,
    attachments: Vec<kg_domain::Attachment>,
    origin: Option<MessageOrigin>,
) -> Result<OpResult> {
    let (_, done) = hold_saved(handle, id, text, attachments, origin).await?;
    Ok(done)
}

pub(crate) async fn hold_saved(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: String,
    attachments: Vec<kg_domain::Attachment>,
    origin: Option<MessageOrigin>,
) -> Result<(u64, OpResult)> {
    let number = hold(handle, id, text, attachments, origin, At::End)?;
    save(handle, id).await?;
    changed(handle, id)?;
    let waiting = handle.update(|workspace, _| workspace.queued(id).len())?;
    Ok((
        number,
        OpResult::Text(format!(
            "Queued as {number}; {waiting} waiting. Send it now with `kg thread steer {id} --message {number}`."
        )),
    ))
}

pub(crate) async fn discard(handle: &WorkspaceHandle, id: &ThreadId, number: u64) -> Result<()> {
    let removed = handle.update(|workspace, _| {
        workspace
            .runs
            .get_mut(id)
            .and_then(|run| run.queue.take(number))
            .is_some()
    })?;
    if removed {
        begin_drain(handle, id);
        save(handle, id).await?;
        changed(handle, id)?;
    }
    Ok(())
}

pub(crate) fn list(handle: &WorkspaceHandle, id: &ThreadId) -> Result<OpResult> {
    chat(handle, id)?;
    let rows = handle.update(|workspace, _| workspace.queued(id).to_vec())?;
    Ok(OpResult::Queued(rows))
}

pub(crate) async fn edit(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    message: u64,
    text: String,
) -> Result<OpResult> {
    chat(handle, id)?;
    let holds_files = handle.update(|workspace, _| {
        workspace
            .queued(id)
            .iter()
            .find(|row| row.id == message)
            .is_some_and(|row| !row.attachments.is_empty())
    })?;
    if text.trim().is_empty() && !holds_files {
        return Err(OpError::Invalid(
            "a queued message needs text or a file".into(),
        ));
    }
    let set = handle.update(|workspace, _| {
        workspace
            .runs
            .get_mut(id)
            .is_some_and(|run| run.queue.set(message, text))
    })?;
    if !set {
        return Err(missing("queued message", &message));
    }
    save(handle, id).await?;
    changed(handle, id)?;
    Ok(OpResult::Done)
}

pub(crate) async fn remove(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    message: u64,
) -> Result<OpResult> {
    chat(handle, id)?;
    let took = handle.update(|workspace, _| {
        workspace
            .runs
            .get_mut(id)
            .is_some_and(|run| run.queue.take(message).is_some())
    })?;
    if !took {
        return Err(missing("queued message", &message));
    }
    save(handle, id).await?;
    changed(handle, id)?;
    Ok(OpResult::Done)
}

/// Holds a send behind the front row while the reply's end gets ready to take it: the turn is
/// already closed, and only the row's own prompt may open the next one.
pub(crate) fn begin_drain(handle: &WorkspaceHandle, id: &ThreadId) {
    let _ = handle.update(|workspace, _| {
        if let Some(run) = workspace.runs.get_mut(id) {
            run.queue.begin_drain();
        }
    });
}

pub(crate) struct Ending {
    handle: WorkspaceHandle,
    id: ThreadId,
}

impl Drop for Ending {
    fn drop(&mut self) {
        let _ = self.handle.update(|workspace, _| {
            if let Some(run) = workspace.runs.get_mut(&self.id) {
                run.queue.end_saved();
            }
        });
    }
}

pub(crate) fn begin_end(handle: &WorkspaceHandle, id: &ThreadId) -> Ending {
    let _ = handle.update(|workspace, _| {
        if let Some(run) = workspace.runs.get_mut(id) {
            run.queue.begin_end();
        }
    });
    Ending {
        handle: handle.clone(),
        id: id.clone(),
    }
}

pub(super) fn chat(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    let link = handle.read_thread(id, |thread| thread.record.link)?;
    if link == Link::Acp {
        Ok(())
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

pub(crate) fn draining(handle: &WorkspaceHandle, id: &ThreadId) -> bool {
    handle
        .update(|workspace, _| {
            workspace
                .runs
                .get(id)
                .is_some_and(|run| run.queue.draining())
        })
        .unwrap_or(false)
}

pub(super) fn hold(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: String,
    attachments: Vec<kg_domain::Attachment>,
    origin: Option<MessageOrigin>,
    at: At,
) -> Result<u64> {
    if text.trim().is_empty() && attachments.is_empty() {
        return Err(OpError::Invalid(
            "a queued message needs text or a file".into(),
        ));
    }
    handle
        .update(|workspace, _| {
            workspace
                .run_mut(id)
                .queue
                .hold(text, attachments, origin, at)
        })?
        .ok_or_else(full)
}

pub(super) fn promote(handle: &WorkspaceHandle, id: &ThreadId, message: u64) -> Result<()> {
    let promoted = handle.update(|workspace, _| {
        workspace
            .runs
            .get_mut(id)
            .is_some_and(|run| run.queue.promote(message))
    })?;
    if promoted {
        Ok(())
    } else {
        Err(missing("queued message", &message))
    }
}

pub(super) fn take_for_send(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    message: u64,
) -> Result<(usize, QueuedMessage)> {
    handle.update(|workspace, _| workspace.run_mut(id).queue.take_for_send(message))?
}

fn restore(handle: &WorkspaceHandle, id: &ThreadId, at: usize, row: QueuedMessage) {
    let _ = handle.update(|workspace, _| {
        if let Some(run) = workspace.runs.get_mut(id) {
            run.queue.insert(at, row);
        }
    });
}

pub(crate) fn release(handle: &WorkspaceHandle, id: &ThreadId) {
    let _ = handle.update(|workspace, _| {
        if let Some(run) = workspace.runs.get_mut(id) {
            run.queue.release();
        }
    });
}

fn edit_check(queue: &Queue) -> Result<()> {
    if queue.state == DrainState::Sending {
        return Err(OpError::Invalid(
            "a waiting message is being sent; try again".into(),
        ));
    }
    if queue.state == DrainState::Held {
        return Err(OpError::Invalid("an edit is already starting".into()));
    }
    Ok(())
}

pub(crate) fn edit_ready(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    handle.update(|workspace, _| edit_check(&workspace.run_mut(id).queue))?
}

pub(crate) fn hold_for_edit(handle: &WorkspaceHandle, id: &ThreadId) -> Result<u64> {
    handle.update(|workspace, _| {
        let run = workspace.run_mut(id);
        edit_check(&run.queue)?;
        run.queue.state = DrainState::Held;
        Ok(run.stops)
    })?
}

pub(super) async fn save(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    let rows = handle.update(|workspace, _| workspace.queued(id).to_vec())?;
    let database = handle.database()?;
    let id = id.clone();
    database
        .call(move |store| store.save_queued(&id, &rows))
        .await
}

/// Puts back what the last process kept, before any program resumes and sends the front row.
pub(crate) async fn recover(handle: &WorkspaceHandle) -> Result<()> {
    let database = handle.database()?;
    let rows = database.call(|store| store.queued_messages()).await?;
    handle.update(|workspace, _| {
        for (id, row) in rows {
            let queue = &mut workspace.run_mut(&id).queue;
            queue.restored(row);
            // The rows that waited own the turn until a session opens and drains the front one, so
            // a send during the agent's start waits behind them.
            queue.begin_drain();
        }
    })
}

pub(super) fn changed(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    handle.update(|_, cx| cx.emit(WorkspaceEvent::Queue(id.clone())))
}

impl Workspace {
    /// The messages this thread holds until its reply ends, oldest first.
    #[must_use]
    pub fn queued(&self, id: &ThreadId) -> &[QueuedMessage] {
        self.runs.get(id).map_or(&[], |run| run.queue.rows())
    }
}
