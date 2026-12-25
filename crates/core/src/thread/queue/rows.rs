use kg_domain::{MessageOrigin, OpError, QueuedMessage};

use crate::common::missing;
use crate::host::database::Result;

pub(super) const LIMIT: usize = 32;

/// What a thread holds until its reply ends, oldest first. A row's id is never reused while it or
/// a later row is kept.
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
        if self.state == DrainState::Held {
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
