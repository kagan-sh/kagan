//! Messages a chat thread holds while its reply runs, sent one at a time when it ends.

use kg_domain::{Link, MessageOrigin, OpError, OpResult, QueuedMessage, ThreadId};

use crate::Workspace;
use crate::common::missing;
use crate::host::database::Result;
use crate::workspace::{WorkspaceEvent, WorkspaceHandle};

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

pub(crate) enum Enqueue {
    Idle,
    Busy,
    Queued,
}

pub(crate) fn enqueue_if_busy(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    text: String,
    origin: Option<MessageOrigin>,
    queue_if_busy: bool,
) -> Result<Enqueue> {
    if text.trim().is_empty() {
        return Err(OpError::Invalid(
            "a queued message needs text or a file".into(),
        ));
    }
    handle.update(|workspace, _| {
        if !super::send::busy(workspace, id) {
            return Ok(Enqueue::Idle);
        }
        if !queue_if_busy {
            return Ok(Enqueue::Busy);
        }
        workspace
            .run_mut(id)
            .queue
            .hold(text, Vec::new(), origin, At::End)
            .ok_or_else(full)?;
        Ok(Enqueue::Queued)
    })?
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
    handle.update(|workspace, cx| {
        workspace.emit_changed(cx);
        cx.emit(WorkspaceEvent::Queue(id.clone()));
    })
}

impl Workspace {
    /// The messages this thread holds until its reply ends, oldest first.
    #[must_use]
    pub fn queued(&self, id: &ThreadId) -> &[QueuedMessage] {
        self.runs.get(id).map_or(&[], |run| run.queue.rows())
    }
}

mod drain {
    use kg_domain::{OpResult, QueuedMessage, ThreadId};

    use crate::host::database::Result;
    use crate::thread::acp::queued_prompt;
    use crate::workspace::{Hold, WorkspaceHandle};

    use super::rows::Next;
    use super::{changed, release, restore, save};

    pub(crate) async fn drain(handle: &WorkspaceHandle, id: &ThreadId) {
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
        handle.hold(Hold::Queue).await;
        let result = queued_prompt(
            handle,
            id,
            &row.text,
            row.attachments.clone(),
            row.origin.clone(),
        )
        .await;
        release(handle, id);
        match result {
            Ok(result) => Ok(result),
            Err(error) => {
                restore(handle, id, at, row);
                let _ = save(handle, id).await;
                let _ = changed(handle, id);
                Err(error)
            }
        }
    }
}

mod rows {
    use kg_domain::{MessageOrigin, OpError, QueuedMessage};

    use crate::common::missing;
    use crate::host::database::Result;

    pub(super) const LIMIT: usize = 32;

    #[derive(Default)]
    pub(crate) struct Queue {
        next: u64,
        rows: Vec<QueuedMessage>,
        pub(super) state: DrainState,
        ending: bool,
    }

    #[derive(Default, Clone, Copy, PartialEq, Eq)]
    pub(super) enum DrainState {
        #[default]
        Idle,
        Draining,
        Sending,
        Held,
    }

    pub(super) enum Next {
        Row(QueuedMessage),
        Empty,
        Busy,
    }

    #[derive(Clone, Copy)]
    pub(crate) enum At {
        End,
        Front,
    }

    impl Queue {
        pub(crate) fn rows(&self) -> &[QueuedMessage] {
            &self.rows
        }

        pub(crate) fn draining(&self) -> bool {
            self.state != DrainState::Idle || self.ending
        }

        pub(super) fn restored(&mut self, row: QueuedMessage) {
            self.next = self.next.max(row.id);
            self.rows.push(row);
        }

        pub(super) fn hold(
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

        pub(super) fn set(&mut self, id: u64, text: String) -> bool {
            match self.rows.iter_mut().find(|row| row.id == id) {
                Some(row) => {
                    row.text = text;
                    true
                }
                None => false,
            }
        }

        pub(super) fn take(&mut self, id: u64) -> Option<(usize, QueuedMessage)> {
            let at = self.rows.iter().position(|row| row.id == id)?;
            Some((at, self.rows.remove(at)))
        }

        pub(super) fn take_for_send(&mut self, id: u64) -> Result<(usize, QueuedMessage)> {
            if self.draining() {
                return Err(OpError::Invalid(
                    "another message or an edit is starting; try again".into(),
                ));
            }
            let taken = self
                .take(id)
                .ok_or_else(|| missing("queued message", &id))?;
            self.state = DrainState::Sending;
            Ok(taken)
        }

        pub(super) fn insert(&mut self, at: usize, row: QueuedMessage) {
            self.rows.insert(at.min(self.rows.len()), row);
        }

        pub(super) fn promote(&mut self, id: u64) -> bool {
            match self.take(id) {
                Some((_, row)) => {
                    self.rows.insert(0, row);
                    true
                }
                None => false,
            }
        }

        pub(super) fn begin_drain(&mut self) {
            if matches!(self.state, DrainState::Held | DrainState::Sending) {
                return;
            }
            self.state = if self.rows.is_empty() {
                DrainState::Idle
            } else {
                DrainState::Draining
            };
        }

        pub(super) fn begin_end(&mut self) {
            self.ending = true;
            self.begin_drain();
        }

        pub(super) fn end_saved(&mut self) {
            self.ending = false;
        }

        pub(super) fn take_front(&mut self) -> Next {
            if self.state == DrainState::Sending || self.state == DrainState::Held || self.ending {
                return Next::Busy;
            }
            if self.rows.is_empty() {
                self.state = DrainState::Idle;
                return Next::Empty;
            }
            self.state = DrainState::Sending;
            Next::Row(self.rows.remove(0))
        }

        pub(super) fn release(&mut self) {
            self.state = DrainState::Idle;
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
        fn a_steered_message_does_not_take_over_an_edits_claim() {
            let mut queue = Queue::default();
            let id = queue
                .hold("kept".into(), Vec::new(), None, At::End)
                .unwrap();
            queue.state = super::DrainState::Held;
            assert!(queue.take_for_send(id).is_err());
            assert!(queue.state == super::DrainState::Held);
            assert_eq!(queue.rows().len(), 1, "the message still waits");
            queue.release();
            assert_eq!(queue.take_for_send(id).unwrap().1.text, "kept");
        }

        #[test]
        fn a_drain_does_not_clobber_a_sending_claim() {
            let mut queue = Queue::default();
            queue.hold("one".into(), Vec::new(), None, At::End).unwrap();
            queue.hold("two".into(), Vec::new(), None, At::End).unwrap();
            let Next::Row(first) = queue.take_front() else {
                panic!("the front row goes")
            };
            assert_eq!(first.text, "one");
            queue.begin_drain();
            assert!(matches!(queue.take_front(), Next::Busy));
            assert_eq!(queue.rows().len(), 1, "the second row still waits");
            queue.release();
            let Next::Row(second) = queue.take_front() else {
                panic!("the second row goes once the first is sent")
            };
            assert_eq!(second.text, "two");
        }

        #[test]
        fn a_held_queue_stays_held_when_a_turn_ends() {
            let mut queue = Queue::default();
            queue
                .hold("kept".into(), Vec::new(), None, At::End)
                .unwrap();
            queue.state = super::DrainState::Held;
            queue.begin_drain();
            assert!(matches!(queue.take_front(), Next::Busy));
            assert_eq!(queue.rows().len(), 1);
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
}
