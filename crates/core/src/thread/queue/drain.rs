use kg_domain::{OpResult, QueuedMessage, ThreadId};

use crate::host::database::Result;
use crate::thread::acp::prompt;
use crate::workspace::{Hold, WorkspaceHandle};

use super::rows::Next;
use super::{changed, release, restore, save};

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
            // Stop ends the task that drains, so the send runs in its own and always settles its row.
            let (done, sent) = tokio::sync::oneshot::channel::<()>();
            let id = id.clone();
            handle
                .spawn(move |handle| async move {
                    if let Err(error) = send_row(&handle, &id, 0, row).await {
                        crate::log::error(format_args!(
                            "could not send a waiting message: {error}"
                        ));
                    }
                    drop(done);
                })
                .detach();
            let _ = sent.await;
        }
        // A drain already has a row out for its prompt, and it sends the next one when that ends.
        // An empty queue is idle already: releasing it here could drop an edit's fresh claim.
        Some(Next::Busy | Next::Empty) | None => {}
    }
}

pub(crate) async fn send_row(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    at: usize,
    row: QueuedMessage,
) -> Result<OpResult> {
    let _ = changed(handle, id);
    if let Err(error) = save(handle, id).await {
        restore(handle, id, at, row);
        release(handle, id);
        let _ = changed(handle, id);
        return Err(error);
    }
    // A test pauses here, between the row leaving the queue and its prompt, to send or to crash.
    handle.hold(Hold::Queue).await;
    // Nothing may queue behind a row that is about to open the turn itself.
    release(handle, id);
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
