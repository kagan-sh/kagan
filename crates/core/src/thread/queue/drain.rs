use kg_domain::{OpError, OpResult, QueuedMessage, ThreadId};

use crate::host::database::Result;
use crate::thread::acp::{cancel, prompt};
use crate::workspace::{Hold, WorkspaceHandle};

use super::rows::{At, Next};
use super::{changed, chat, draining, hold, promote, release, restore, save, take_for_send};

/// Sends a message now. The agent's reply is cancelled, because ACP has no way to add to a turn
/// that already runs, and the message is sent first when that turn ends.
pub(crate) async fn steer(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: Option<String>,
    attachments: Vec<kg_domain::Attachment>,
    message: Option<u64>,
) -> Result<OpResult> {
    chat(handle, id)?;
    let open = handle.read_thread(id, |thread| thread.turn.open())?;
    if !open && !draining(handle, id) {
        // No reply to cancel, so this is an ordinary send.
        return match (text, message) {
            (Some(text), _) => prompt(handle, id, &text, attachments, None).await,
            (None, Some(message)) => {
                let (at, row) = take_for_send(handle, id, message)?;
                send_row(handle, id, at, row).await
            }
            (None, None) => Err(nothing_to_steer()),
        };
    }
    match (text, message) {
        (Some(text), _) => _ = hold(handle, id, text, attachments, None, At::Front)?,
        (None, Some(message)) => promote(handle, id, message)?,
        (None, None) => return Err(nothing_to_steer()),
    }
    save(handle, id).await?;
    changed(handle, id)?;
    // A reply that ended between the check above and this cancel drained on its own way out, so a
    // refused cancel is the one case where the front still waits for a turn end.
    if open && cancel(handle, id).await.is_err() {
        drain(handle, id).await;
    }
    Ok(OpResult::Text(if open {
        "Steering: the reply is cancelled and this message sends next.".into()
    } else {
        "Steering: this message sends next.".into()
    }))
}

/// Sends the oldest waiting message, once. The row leaves the queue, and its removal reaches the
/// store, before the prompt goes, so a crash in between loses the message rather than sending it
/// twice.
pub(crate) async fn drain(handle: &WorkspaceHandle, id: &ThreadId) {
    // The turn that runs owns the next message, and its end drains it. A drain from a session
    // that opens, or from a turn end that arrives late, must not take a row while a prompt runs.
    let open = handle
        .read_thread(id, |thread| thread.turn.open())
        .unwrap_or(false);
    if open {
        return;
    }
    let next = handle
        .update(|workspace, _| workspace.runs.get_mut(id).map(|run| run.queue.take_front()))
        .ok()
        .flatten();
    match next {
        Some(Next::Row(row)) => {
            if let Err(error) = send_row(handle, id, 0, row).await {
                crate::log::error(format_args!("could not send a waiting message: {error}"));
            }
        }
        // A drain already has a row out for its prompt, and it sends the next one when that ends.
        // An empty queue is idle already: releasing it here could drop an edit's fresh claim.
        Some(Next::Busy | Next::Empty) | None => {}
    }
}

async fn send_row(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    at: usize,
    row: QueuedMessage,
) -> Result<OpResult> {
    let mut unsent = Unsent {
        handle: handle.clone(),
        id: id.clone(),
        at,
        row: Some(row.clone()),
    };
    let _ = changed(handle, id);
    save(handle, id).await?;
    // A test pauses here, between the row leaving the queue and its prompt, to send or to crash.
    handle.hold(Hold::Queue).await;
    // Nothing may queue behind a row that is about to open the turn itself.
    unsent.row = None;
    drop(unsent);
    let text = row.text.clone();
    let attachments = row.attachments.clone();
    let origin = row.origin.clone();
    match prompt(handle, id, &text, attachments, origin).await {
        Ok(result) => Ok(result),
        Err(error) => {
            restore(handle, id, at, row);
            let _ = save(handle, id).await;
            let _ = changed(handle, id);
            Err(error)
        }
    }
}

struct Unsent {
    handle: WorkspaceHandle,
    id: ThreadId,
    at: usize,
    row: Option<QueuedMessage>,
}

// Stop can end the drain while its row is out, so the row goes back and the queue is freed.
impl Drop for Unsent {
    fn drop(&mut self) {
        let unsent = self.row.take();
        let restored = unsent.is_some();
        if let Some(row) = unsent {
            restore(&self.handle, &self.id, self.at, row);
        }
        release(&self.handle, &self.id);
        if restored {
            let id = self.id.clone();
            self.handle
                .spawn(|handle| async move {
                    let _ = save(&handle, &id).await;
                    let _ = changed(&handle, &id);
                })
                .detach();
        }
    }
}

fn nothing_to_steer() -> OpError {
    OpError::Invalid("steer needs text or a waiting message".into())
}
