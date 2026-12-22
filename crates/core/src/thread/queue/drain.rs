use gpui::{AsyncApp, WeakEntity};
use kg_domain::{OpError, OpResult, QueuedMessage, ThreadId};

use crate::Workspace;
use crate::host::database::Result;
use crate::thread::acp::{cancel, prompt};
#[cfg(any(test, feature = "test"))]
use crate::thread::turn_state::Signal;

use super::rows::{At, Next};
use super::{changed, chat, draining, hold, promote, release, restore, save, take_for_send};

/// Sends a message now. The agent's reply is cancelled, because ACP has no way to add to a turn
/// that already runs, and the message is sent first when that turn ends.
pub(crate) async fn steer(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    text: Option<String>,
    attachments: Vec<kg_domain::Attachment>,
    message: Option<u64>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    chat(this, id, cx)?;
    let open =
        crate::workspace::thread(this, id, cx)?.read_with(cx, |thread, _| thread.turn.open());
    if !open && !draining(this, id, cx) {
        // No reply to cancel, so this is an ordinary send.
        return match (text, message) {
            (Some(text), _) => prompt(this, id, &text, attachments, None, cx).await,
            (None, Some(message)) => {
                let (at, row) = take_for_send(this, id, message, cx)?;
                send_row(this, id, at, row, cx).await
            }
            (None, None) => Err(nothing_to_steer()),
        };
    }
    match (text, message) {
        (Some(text), _) => _ = hold(this, id, text, attachments, None, At::Front, cx)?,
        (None, Some(message)) => promote(this, id, message, cx)?,
        (None, None) => return Err(nothing_to_steer()),
    }
    save(this, id, cx).await?;
    changed(this, id, cx)?;
    // A reply that ended between the check above and this cancel drained on its own way out, so a
    // refused cancel is the one case where the front still waits for a turn end.
    if open && cancel(this, id, cx).await.is_err() {
        drain(this, id, cx).await;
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
pub(crate) async fn drain(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) {
    // The turn that runs owns the next message, and its end drains it. A drain from a session
    // that opens, or from a turn end that arrives late, must not take a row while a prompt runs.
    let open = crate::workspace::thread(this, id, cx)
        .is_ok_and(|thread| thread.read_with(cx, |thread, _| thread.turn.open()));
    if open {
        return;
    }
    let next = this
        .update(cx, |workspace, _| {
            workspace.runs.get_mut(id).map(|run| run.queue.take_front())
        })
        .ok()
        .flatten();
    match next {
        Some(Next::Row(row)) => {
            if let Err(error) = send_row(this, id, 0, row, cx).await {
                crate::log::error(format_args!("could not send a waiting message: {error}"));
            }
        }
        // A drain already has a row out for its prompt; it sends the next one when that ends.
        Some(Next::Busy) => {}
        // Nothing left, or the thread is gone, so nothing holds a send now.
        Some(Next::Empty) | None => release(this, id, cx),
    }
}

async fn send_row(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    at: usize,
    row: QueuedMessage,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let _ = changed(this, id, cx);
    if let Err(error) = save(this, id, cx).await {
        restore(this, id, at, row, cx);
        release(this, id, cx);
        let _ = changed(this, id, cx);
        return Err(error);
    }
    // A test pauses here, between the row leaving the queue and its prompt, to send or to crash.
    crate::workspace::hold(this, crate::workspace::Hold::Queue, cx).await;
    // Nothing may queue behind a row that is about to open the turn itself.
    release(this, id, cx);
    match prompt(
        this,
        id,
        &row.text,
        row.attachments.clone(),
        row.origin.clone(),
        cx,
    )
    .await
    {
        Ok(result) => Ok(result),
        Err(error) => {
            restore(this, id, at, row, cx);
            let _ = save(this, id, cx).await;
            let _ = changed(this, id, cx);
            Err(error)
        }
    }
}

fn nothing_to_steer() -> OpError {
    OpError::Invalid("steer needs text or a waiting message".into())
}

#[cfg(any(test, feature = "test"))]
impl Workspace {
    fn pretend_turn(&mut self, id: &ThreadId, signal: Signal, cx: &mut gpui::Context<Self>) {
        if let Some(thread) = self.threads.get(id) {
            let now = self.runtime.now();
            thread.update(cx, |thread, cx| {
                thread.turn.apply(signal, now);
                thread.busy = thread.turn.open();
                cx.notify();
            });
        }
    }

    /// A chat whose agent takes prompts and does nothing with them, with a reply already running,
    /// so a window test can type while it answers without starting a program.
    pub fn pretend_chat(&mut self, id: &ThreadId, cx: &mut gpui::Context<Self>) {
        self.run_mut(id).acp = Some(crate::thread::acp::fake::connect(&self.runtime));
        self.pretend_turn(id, Signal::Prompt, cx);
        self.watch.wake();
    }

    pub fn pretend_idle_chat(&mut self, id: &ThreadId, cx: &mut gpui::Context<Self>) {
        self.run_mut(id).acp = Some(crate::thread::acp::fake::connect(&self.runtime));
        self.pretend_turn(id, Signal::PromptDone, cx);
        let id = id.clone();
        cx.spawn(async move |this, cx| drain(&this, &id, cx).await)
            .detach();
        self.watch.wake();
    }
}
