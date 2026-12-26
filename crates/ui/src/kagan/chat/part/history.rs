use kg_domain::{Event, TurnOutcome};

use super::model::{Fold, GroupState, merge_range};
use super::{Boundary, Transcript, rows};

impl Transcript {
    pub(in crate::kagan::chat) fn prepend_older(
        &mut self,
        events: &[Event],
        boundary: Option<Boundary>,
    ) -> usize {
        let mut prefix = Self::default();
        for event in events {
            prefix.absorb_inner(event);
        }
        prefix.flush_messages();
        prefix.settle_before_boundary(boundary);
        let added = prefix.rows.len();
        if added == 0 {
            return 0;
        }
        for mark in &mut self.messages {
            mark.index += added;
        }
        let mut messages = prefix.messages;
        messages.append(&mut self.messages);
        self.messages = messages;
        let mut rows = prefix.rows;
        rows.append(&mut self.rows);
        self.rows = rows;
        self.marks += 1;
        added
    }

    fn settle_before_boundary(&mut self, boundary: Option<Boundary>) {
        match boundary {
            Some(Boundary::TurnStarted) => self.settle_before_turn(),
            Some(Boundary::RunEnded(at)) => self.close_run(at),
            Some(Boundary::TurnEnded(outcome, at)) => {
                rows::interrupt_open_calls(&mut self.rows);
                if self.started.take().is_some() {
                    let _ = self.finish(GroupState::Ended(outcome), Some(at));
                }
            }
            Some(Boundary::Settled) | None => {}
        }
    }

    fn settle_before_turn(&mut self) {
        rows::interrupt_open_calls(&mut self.rows);
        let _ = self.finish(GroupState::Ended(TurnOutcome::Interrupted), None);
        self.streams.clear();
    }

    pub(super) fn turn_started(&mut self, event: &Event) -> Fold {
        let calls = rows::interrupt_open_calls(&mut self.rows);
        let settled = self.finish(GroupState::Ended(TurnOutcome::Interrupted), None);
        self.streams.clear();
        self.turn_seq = Some(event.seq);
        self.started = Some(event.at);
        self.plan = None;
        self.last_outcome = None;
        merge_fold(calls, settled)
    }

    pub(super) fn turn_ended(&mut self, event: &Event, outcome: TurnOutcome) -> Fold {
        self.streams.clear();
        self.last_outcome = Some(outcome);
        self.plan = None;
        let calls = rows::interrupt_open_calls(&mut self.rows);
        if self.started.take().is_none() {
            return merge_fold(calls, Fold::Ignored);
        }
        let settled = self.finish(GroupState::Ended(outcome), Some(event.at));
        merge_fold(calls, settled)
    }
}

fn merge_fold(calls: Option<std::ops::Range<usize>>, settled: Fold) -> Fold {
    match (calls, settled) {
        (calls, Fold::Dirty(range)) => Fold::Dirty(merge_range(calls, Some(range)).unwrap_or(0..0)),
        (Some(calls), Fold::Ignored) => Fold::Dirty(calls),
        (None, Fold::Ignored) => Fold::Ignored,
    }
}
