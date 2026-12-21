//! Messages a chat thread holds while its reply runs, sent one at a time when it ends.

use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{Link, MessageOrigin, OpError, OpResult, QueuedMessage, ThreadId};

use crate::Thread;
use crate::host::database::Result;
use crate::workspace::{closed, missing};
use crate::{Workspace, WorkspaceEvent};

use super::acp;
#[cfg(any(test, feature = "test"))]
use super::turn_state::Signal;

const LIMIT: usize = 32;

/// What a thread holds until its reply ends, oldest first. A row's id is never reused while it or
/// a later row is kept.
#[derive(Default)]
pub(crate) struct Queue {
    next: u64,
    rows: Vec<QueuedMessage>,
    state: DrainState,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum DrainState {
    #[default]
    Idle,
    Draining,
    Sending,
    Held,
}

enum Next {
    Row(QueuedMessage),
    Empty,
    Busy,
}

#[derive(Clone, Copy)]
enum At {
    End,
    Front,
}

impl Queue {
    pub(crate) fn rows(&self) -> &[QueuedMessage] {
        &self.rows
    }

    pub(crate) fn draining(&self) -> bool {
        self.state != DrainState::Idle
    }

    fn restored(&mut self, row: QueuedMessage) {
        self.next = self.next.max(row.id);
        self.rows.push(row);
    }

    fn hold(
        &mut self,
        text: String,
        attachments: Vec<kg_domain::Attachment>,
        origin: Option<MessageOrigin>,
        at: At,
    ) -> Option<u64> {
        if self.rows.len() >= LIMIT {
            return None;
        }
        self.next += 1;
        let row = QueuedMessage {
            id: self.next,
            text,
            attachments,
            origin,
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

    fn take(&mut self, id: u64) -> Option<(usize, QueuedMessage)> {
        let at = self.rows.iter().position(|row| row.id == id)?;
        Some((at, self.rows.remove(at)))
    }

    fn take_for_send(&mut self, id: u64) -> Option<(usize, QueuedMessage)> {
        let taken = self.take(id)?;
        self.state = DrainState::Sending;
        Some(taken)
    }

    fn insert(&mut self, at: usize, row: QueuedMessage) {
        self.rows.insert(at.min(self.rows.len()), row);
    }

    fn promote(&mut self, id: u64) -> bool {
        match self.take(id) {
            Some((_, row)) => {
                self.rows.insert(0, row);
                true
            }
            None => false,
        }
    }

    fn begin_drain(&mut self) {
        self.state = if self.rows.is_empty() {
            DrainState::Idle
        } else {
            DrainState::Draining
        };
    }

    fn take_front(&mut self) -> Next {
        if self.state == DrainState::Sending || self.state == DrainState::Held {
            return Next::Busy;
        }
        if self.rows.is_empty() {
            self.state = DrainState::Idle;
            return Next::Empty;
        }
        self.state = DrainState::Sending;
        Next::Row(self.rows.remove(0))
    }

    fn release(&mut self) {
        self.state = DrainState::Idle;
    }
}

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
    let open = crate::thread::thread(this, id, cx)?.read_with(cx, |thread, _| thread.turn.open());
    if !open && !draining(this, id, cx) {
        // No reply to cancel, so this is an ordinary send.
        return match (text, message) {
            (Some(text), _) => acp::prompt(this, id, &text, attachments, None, cx).await,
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
    if open && acp::cancel(this, id, cx).await.is_err() {
        drain(this, id, cx).await;
    }
    Ok(OpResult::Text(if open {
        "Steering: the reply is cancelled and this message sends next.".into()
    } else {
        "Steering: this message sends next.".into()
    }))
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

/// Sends the oldest waiting message, once. The row leaves the queue, and its removal reaches the
/// store, before the prompt goes, so a crash in between loses the message rather than sending it
/// twice.
pub(crate) async fn drain(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) {
    // The turn that runs owns the next message, and its end drains it. A drain from a session
    // that opens, or from a turn end that arrives late, must not take a row while a prompt runs.
    let open = crate::thread::thread(this, id, cx)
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
    match acp::prompt(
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

    #[cfg(any(test, feature = "test"))]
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
    #[cfg(any(test, feature = "test"))]
    pub fn pretend_chat(&mut self, id: &ThreadId, cx: &mut gpui::Context<Self>) {
        self.run_mut(id).acp = Some(crate::thread::acp::fake::connect(&self.runtime));
        self.pretend_turn(id, Signal::Prompt, cx);
        self.watch.wake();
    }

    #[cfg(any(test, feature = "test"))]
    pub fn pretend_idle_chat(&mut self, id: &ThreadId, cx: &mut gpui::Context<Self>) {
        self.run_mut(id).acp = Some(crate::thread::acp::fake::connect(&self.runtime));
        self.pretend_turn(id, Signal::PromptDone, cx);
        let id = id.clone();
        cx.spawn(async move |this, cx| drain(&this, &id, cx).await)
            .detach();
        self.watch.wake();
    }
}

#[cfg(test)]
mod tests {
    use super::{At, Next, Queue};

    #[test]
    fn a_drain_with_a_row_out_takes_nothing_else() {
        let mut queue = Queue::default();
        queue.hold("one".into(), Vec::new(), None, At::End).unwrap();
        queue.hold("two".into(), Vec::new(), None, At::End).unwrap();
        let Next::Row(first) = queue.take_front() else {
            panic!("the front row goes")
        };
        assert_eq!(first.text, "one");
        assert!(matches!(queue.take_front(), Next::Busy));
        assert_eq!(queue.rows().len(), 1, "the second row still waits");
        queue.release();
        let Next::Row(second) = queue.take_front() else {
            panic!("the second row goes once the first is out")
        };
        assert_eq!(second.text, "two");
    }

    #[test]
    fn a_held_queue_gives_no_row_and_routes_sends_to_it() {
        let mut queue = Queue::default();
        queue.hold("one".into(), Vec::new(), None, At::End).unwrap();
        queue.state = super::DrainState::Held;
        assert!(queue.draining());
        assert!(matches!(queue.take_front(), Next::Busy));
        assert_eq!(queue.rows().len(), 1, "the row still waits");
        queue.release();
        let Next::Row(first) = queue.take_front() else {
            panic!("the row goes once the hold lifts")
        };
        assert_eq!(first.text, "one");
    }
}
