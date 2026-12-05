use std::{collections::BTreeMap, rc::Rc, time::Duration};

use kg_domain::{
    Attachment, Event, EventKind, PendingInteractionId, PlanEntry, Role, ThreadOption, Timestamp,
    ToolCall, ToolKind, ToolStatus, TurnOutcome, WorkKind,
};

mod diff;
mod ticks;

use super::attach::Staged;
use super::kind;
use diff::DiffBody;
pub(in crate::kagan::chat) use ticks::Tick;

// id is the seq of the first event the row came from, so it is stable across appends.
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub(super) id: u64,
    pub(super) kind: RowKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum RowKey {
    Row(u64),
    Bundle(u64),
    Turn(u64),
}

impl Row {
    // A turn's group is keyed apart from its steps, because its own id is its first step's.
    pub(super) fn key(&self) -> RowKey {
        match self.kind {
            RowKind::Bundle(_) => RowKey::Bundle(self.id),
            RowKind::Turn(_) => RowKey::Turn(self.id),
            _ => RowKey::Row(self.id),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum RowKind {
    Message {
        role: Role,
        text: String,
        message_id: Option<String>,
        attachments: Vec<Staged>,
        at: Timestamp,
    },
    Thought(Box<ThoughtRow>),
    Work(Box<ToolRow>),
    Bundle(Vec<Rc<Row>>),
    Notice(String),
    Turn(Box<TurnRow>),
}

#[derive(Clone, Debug)]
pub(super) struct TurnRow {
    pub(super) from: Timestamp,
    pub(super) to: Timestamp,
    pub(super) state: GroupState,
    pub(super) members: Vec<Rc<Row>>,
}

// How a turn's group ended. Only the turn's last group can still be open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GroupState {
    // The turn is open: the group takes its work as it comes, and says `Working`.
    Open,
    // A message or a notice ended this run of work, and the turn goes on.
    RunEnded,
    Ended(TurnOutcome),
}

#[derive(Clone, Debug)]
pub(super) struct ThoughtRow {
    pub(super) text: String,
    pub(super) message_id: Option<String>,
    pub(super) from: Timestamp,
    pub(super) to: Timestamp,
}

#[derive(Clone, Debug)]
pub(super) struct ToolRow {
    pub(super) call: ToolCall,
    pub(super) counts: (usize, usize),
    // The lines the call's output holds, taken when the output arrives: a read's row says them on
    // every frame, and counting them there would read the whole output on every frame.
    pub(super) lines: Option<usize>,
    // The diff its body shows, taken when the diff arrives: diffing the file in a frame would read
    // it whole on every frame.
    pub(super) diff_body: Option<DiffBody>,
    pub(super) from: Timestamp,
    pub(super) to: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolStage {
    Waiting,
    Running,
    Settled,
}

impl ToolRow {
    // A call as it arrives, with the things its row reads that cost more than a field to take.
    pub(super) fn new(call: ToolCall, at: Timestamp) -> Self {
        let (counts, diff_body) = diff::of(&call.diff);
        Self {
            counts,
            lines: kind::lines(&call),
            diff_body,
            call,
            from: at,
            to: at,
        }
    }

    pub(super) fn stage(&self) -> ToolStage {
        kind::stage_of(self.call.status)
    }

    pub(super) fn running(&self) -> bool {
        self.stage() != ToolStage::Settled
    }

    pub(super) fn failed(&self) -> bool {
        self.call.status == Some(ToolStatus::Failed)
    }

    pub(super) fn live_body(&self) -> bool {
        self.running() && self.call.output.is_some() && self.call.kind != Some(ToolKind::Execute)
    }

    pub(super) fn folds(&self) -> bool {
        self.call.status == Some(ToolStatus::Completed)
            && matches!(
                kind::of(&self.call),
                WorkKind::Read | WorkKind::Search | WorkKind::Fetch
            )
    }

    pub(super) fn span(&self) -> Option<Duration> {
        if self.stage() == ToolStage::Waiting {
            return None;
        }
        let span = super::kind::span_of(self.from, self.to);
        (!span.is_zero()).then_some(span)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fold {
    Ignored,
    Dirty(usize),
}

#[derive(Default)]
pub(super) struct Transcript {
    // Rows are shared with the renderer, so a frame never copies a body's output or a diff.
    pub(super) rows: Vec<Rc<Row>>,
    // The person's messages, rebuilt only where a change reached them, so a frame maps these.
    pub(super) ticks: Vec<Tick>,
    pub(super) usage: Option<(u64, u64)>,
    // The modes and options the agent offers, whole; the box's chip and its menu read this.
    pub(super) options: Vec<ThreadOption>,
    pub(super) last_outcome: Option<TurnOutcome>,
    open: BTreeMap<RowKey, bool>,
    last_seq: Option<u64>,
    // The open turn's start, so its first group spans the turn, and the id of the group it last
    // opened, which the turn's end settles. A turn that never wrote its end leaves both set.
    started: Option<Timestamp>,
    group: Option<u64>,
    // The plan card over the box reads the turn's latest plan; the transcript draws no row for it.
    plan: Option<(u64, Vec<PlanEntry>)>,
    #[cfg(test)]
    pub(super) tick_builds: usize,
}

impl Transcript {
    pub(super) fn absorb(&mut self, event: &Event) -> Fold {
        if self.last_seq.is_some_and(|seq| event.seq <= seq) {
            return Fold::Ignored;
        }
        self.last_seq = Some(event.seq);
        let fold = match &event.kind {
            EventKind::Message {
                role,
                text,
                message_id,
                attachments,
            } => {
                // A message's group never says `Working` after the answer, so the message ends it.
                self.close_run(event.at);
                self.chunk(*role, text, message_id.clone(), attachments, event, false)
            }
            EventKind::Thought { text, message_id } => {
                self.chunk(Role::Agent, text, message_id.clone(), &[], event, true)
            }
            EventKind::Tool(call) => {
                let delta = ToolRow::new(call.clone(), event.at);
                self.tool(event.seq, delta)
            }
            EventKind::Plan { entries } => {
                let id = self.plan.as_ref().map_or(event.seq, |(id, _)| *id);
                self.plan = Some((id, entries.clone()));
                Fold::Ignored
            }
            EventKind::Usage { used, size } => {
                self.usage = Some((*used, *size));
                Fold::Ignored
            }
            EventKind::Options { options } => {
                self.options.clone_from(options);
                Fold::Ignored
            }
            EventKind::TurnStarted => {
                // The group of a turn that stopped without its own end, because kagan quit, is over.
                let settled = self.finish(GroupState::Ended(TurnOutcome::Interrupted), None);
                self.started = Some(event.at);
                self.plan = None;
                self.last_outcome = None;
                settled
            }
            EventKind::TurnEnded { outcome, .. } => {
                self.last_outcome = Some(*outcome);
                self.plan = None;
                if self.started.take().is_none() {
                    return Fold::Ignored;
                }
                self.finish(GroupState::Ended(*outcome), Some(event.at))
            }
            EventKind::Notice { text, .. } => {
                self.close_run(event.at);
                self.push(Row {
                    id: event.seq,
                    kind: RowKind::Notice(text.clone()),
                })
            }
            _ => Fold::Ignored,
        };
        if let Fold::Dirty(from) = fold {
            self.refresh_ticks(from);
        }
        fold
    }

    // A row change is reported from the first row it touched, so only the ticks from there on are
    // rebuilt: a streamed chunk formats the one label it rewrote, not the transcript.
    fn refresh_ticks(&mut self, from: usize) {
        #[cfg(test)]
        {
            self.tick_builds += 1;
        }
        self.ticks.retain(|tick| tick.index < from);
        self.ticks.extend(ticks::after(&self.rows, from));
    }

    fn push(&mut self, row: Row) -> Fold {
        self.rows.push(Rc::new(row));
        Fold::Dirty(self.rows.len() - 1)
    }

    pub(super) fn plan(&self) -> Option<(u64, &[PlanEntry])> {
        let (id, entries) = self.plan.as_ref()?;
        Some((*id, entries))
    }

    // The call a permission request waits on. It stays a work row, so the row says what waits.
    pub(super) fn approval(&self, id: &PendingInteractionId) -> Option<&ToolRow> {
        fn find<'a>(row: &'a Row, id: &PendingInteractionId) -> Option<&'a ToolRow> {
            match &row.kind {
                RowKind::Work(tool) if tool.call.approval.as_ref() == Some(id) => {
                    Some(tool.as_ref())
                }
                RowKind::Bundle(members) => members.iter().find_map(|member| find(member, id)),
                RowKind::Turn(turn) => turn.members.iter().find_map(|member| find(member, id)),
                _ => None,
            }
        }
        // The card waits on the turn's newest call, so the rows are read from the live end.
        self.rows.iter().rev().find_map(|row| find(row, id))
    }

    // A message or a notice ends the run of work before it, so the group it follows stops saying
    // `Working`; the turn itself goes on, and the work after it starts the next group. Only the
    // last row can be an open group, so a message finds it without reading the transcript.
    fn close_run(&mut self, at: Timestamp) {
        let Some(group) = self.live_group() else {
            return;
        };
        let RowKind::Turn(turn) = &mut Rc::make_mut(&mut self.rows[group]).kind else {
            return;
        };
        turn.state = GroupState::RunEnded;
        turn.to = at;
    }

    // The turn's last group takes how the turn ended. A run a message ended keeps the message's
    // time, and only a turn that wrote its own end can change the outcome of a finished run: a
    // turn that quit without one leaves that run finished.
    fn finish(&mut self, state: GroupState, to: Option<Timestamp>) -> Fold {
        let Some((top, turn)) = self.group_mut() else {
            return Fold::Ignored;
        };
        if !matches!(turn.state, GroupState::Ended(_)) {
            let open = turn.state == GroupState::Open;
            if open || to.is_some() {
                turn.state = state;
            }
            if open && let Some(to) = to {
                turn.to = to;
            }
        }
        self.group = None;
        Fold::Dirty(top)
    }

    // The row of the group the open turn last opened, and the group itself. The group is the turn's
    // newest group row, so the scan starts at the live end.
    fn group_mut(&mut self) -> Option<(usize, &mut TurnRow)> {
        let id = self.group?;
        let top = self
            .rows
            .iter()
            .rposition(|row| row.id == id && matches!(row.kind, RowKind::Turn(_)))?;
        match &mut Rc::make_mut(&mut self.rows[top]).kind {
            RowKind::Turn(turn) => Some((top, turn)),
            _ => None,
        }
    }

    // The row the open turn's newest work joins: the last row, while it is that turn's open group.
    fn live_group(&self) -> Option<usize> {
        let last = self.rows.len().checked_sub(1)?;
        matches!(&self.rows[last].kind, RowKind::Turn(turn) if turn.state == GroupState::Open)
            .then_some(last)
    }

    fn find_tool(&self, id: &str) -> Option<(usize, Option<usize>)> {
        self.rows
            .iter()
            .enumerate()
            .rev()
            .find_map(|(top, row)| match &row.kind {
                RowKind::Work(tool) if tool.call.id == id => Some((top, None)),
                RowKind::Bundle(members) => members
                    .iter()
                    .position(
                        |member| matches!(&member.kind, RowKind::Work(tool) if tool.call.id == id),
                    )
                    .map(|member| (top, Some(member))),
                RowKind::Turn(turn) => turn
                    .members
                    .iter()
                    .position(
                        |member| matches!(&member.kind, RowKind::Work(tool) if tool.call.id == id),
                    )
                    .map(|member| (top, Some(member))),
                _ => None,
            })
    }

    fn chunk(
        &mut self,
        role: Role,
        text: &str,
        message_id: Option<String>,
        attachments: &[Attachment],
        event: &Event,
        thought: bool,
    ) -> Fold {
        let staged: Vec<Staged> = attachments.iter().cloned().map(Staged::new).collect();
        // A thought is one of the turn's steps, so it joins the live group: a stream of chunks
        // of one message stays one step, and a new message is a new step.
        if thought && self.started.is_some() {
            if let Some(group) = self.live_group() {
                let row = Rc::make_mut(&mut self.rows[group]);
                let RowKind::Turn(turn) = &mut row.kind else {
                    return Fold::Ignored;
                };
                if let Some(tail) = turn.members.last_mut()
                    && let RowKind::Thought(seen) = &mut Rc::make_mut(tail).kind
                    && seen.message_id == message_id
                {
                    seen.text.push_str(text);
                    seen.to = event.at;
                    turn.to = event.at;
                    return Fold::Dirty(group);
                }
            }
            let group = self.group_step(
                Rc::new(Row {
                    id: event.seq,
                    kind: RowKind::Thought(Box::new(ThoughtRow {
                        text: text.to_owned(),
                        message_id,
                        from: event.at,
                        to: event.at,
                    })),
                }),
                event.at,
            );
            return Fold::Dirty(group);
        }
        let last = self.rows.len().checked_sub(1);
        if let Some(index) = last {
            let row = Rc::make_mut(&mut self.rows[index]);
            // Only an agent streams one message in chunks; a person's message is one event, so
            // two sends stay apart even when a turn wrote no agent message between.
            let merges = match (&mut row.kind, thought) {
                (
                    RowKind::Message {
                        role: seen,
                        text: _,
                        message_id: seen_id,
                        ..
                    },
                    false,
                ) => role == Role::Agent && *seen == Role::Agent && *seen_id == message_id,
                (RowKind::Thought(seen), true) => seen.message_id == message_id,
                _ => false,
            };
            if merges {
                match &mut row.kind {
                    RowKind::Message {
                        text: joined,
                        attachments: kept,
                        ..
                    } => {
                        joined.push_str(text);
                        if !staged.is_empty() {
                            kept.clone_from(&staged);
                        }
                    }
                    RowKind::Thought(seen) => {
                        seen.text.push_str(text);
                        seen.to = event.at;
                    }
                    _ => {}
                }
                return Fold::Dirty(index);
            }
        }
        let kind = if thought {
            RowKind::Thought(Box::new(ThoughtRow {
                text: text.to_owned(),
                message_id,
                from: event.at,
                to: event.at,
            }))
        } else {
            RowKind::Message {
                role,
                text: text.to_owned(),
                message_id,
                attachments: staged,
                at: event.at,
            }
        };
        self.push(Row {
            id: event.seq,
            kind,
        })
    }

    fn tool(&mut self, seq: u64, delta: ToolRow) -> Fold {
        if let Some((top, index)) = self.find_tool(&delta.call.id) {
            let at = delta.to;
            let inward = {
                let row = Rc::make_mut(&mut self.rows[top]);
                let seen = match (&mut row.kind, index) {
                    (RowKind::Work(tool), None) => Some(tool.as_mut()),
                    (RowKind::Bundle(members), Some(index)) => tool_at(members, index),
                    (RowKind::Turn(turn), Some(index)) => tool_at(&mut turn.members, index),
                    _ => None,
                };
                if let Some(seen) = seen {
                    merge(seen, delta);
                }
                match (index, &mut row.kind) {
                    // A step that has just finished may fold with its neighbours in its group.
                    (Some(index), RowKind::Turn(turn)) => {
                        turn.to = at;
                        bundle(&mut turn.members, index);
                        true
                    }
                    (Some(_), _) => true,
                    (None, _) => false,
                }
            };
            return Fold::Dirty(if inward {
                top
            } else {
                bundle(&mut self.rows, top)
            });
        }
        let at = delta.to;
        let row = Rc::new(Row {
            id: seq,
            kind: RowKind::Work(Box::new(delta)),
        });
        // The open turn's work joins its group, so a turn of calls and thoughts reads as one row.
        if self.started.is_some() {
            return Fold::Dirty(self.group_step(row, at));
        }
        self.rows.push(row);
        let index = self.rows.len() - 1;
        Fold::Dirty(bundle(&mut self.rows, index))
    }

    // Puts one step into the open turn's group, starting the group when the run of work starts.
    fn group_step(&mut self, row: Rc<Row>, at: Timestamp) -> usize {
        if let Some(group) = self.live_group() {
            let group_row = Rc::make_mut(&mut self.rows[group]);
            let RowKind::Turn(turn) = &mut group_row.kind else {
                return group;
            };
            turn.members.push(row);
            turn.to = at;
            let last = turn.members.len() - 1;
            bundle(&mut turn.members, last);
            return group;
        }
        let id = row.id;
        // A turn's first group starts when the turn did, so its span covers the thinking before its
        // first step; a later group starts with its own first step.
        let from = match self.group {
            None => self.started.unwrap_or(at),
            Some(_) => at,
        };
        self.rows.push(Rc::new(Row {
            id,
            kind: RowKind::Turn(Box::new(TurnRow {
                from,
                to: at,
                state: GroupState::Open,
                members: vec![row],
            })),
        }));
        self.group = Some(id);
        self.rows.len() - 1
    }

    pub(super) fn live_last(&self) -> bool {
        match self.rows.last().map(|row| &row.kind) {
            Some(RowKind::Thought(thought)) => !thought.text.is_empty(),
            Some(RowKind::Work(tool)) => tool.live_body(),
            Some(RowKind::Turn(turn)) => turn.state == GroupState::Open,
            _ => false,
        }
    }

    pub(super) fn auto_open(&self, index: usize, answering: bool) -> bool {
        let Some(row) = self.rows.get(index) else {
            return false;
        };
        let last = self.frontier() == Some(index);
        let failed = self.last_outcome == Some(TurnOutcome::Failed);
        match &row.kind {
            RowKind::Thought(thought) => last && answering && !thought.text.is_empty(),
            RowKind::Bundle(_) => last && answering,
            RowKind::Work(tool) => {
                last && ((answering && tool.live_body()) || (failed && tool.failed()))
            }
            RowKind::Turn(turn) => last && turn.state == GroupState::Ended(TurnOutcome::Failed),
            _ => false,
        }
    }

    fn frontier(&self) -> Option<usize> {
        self.rows
            .iter()
            .rposition(|row| !matches!(row.kind, RowKind::Notice(_)))
    }

    pub(super) fn is_open(&self, index: usize, answering: bool) -> bool {
        let Some(row) = self.rows.get(index) else {
            return false;
        };
        self.open
            .get(&row.key())
            .copied()
            .unwrap_or_else(|| self.auto_open(index, answering))
    }

    pub(super) fn member_choice(&self, key: RowKey) -> Option<bool> {
        self.open.get(&key).copied()
    }

    pub(super) fn toggle(&mut self, key: RowKey, answering: bool) -> Option<usize> {
        let top = self.place(key)?;
        let open = if self.rows.get(top)?.key() == key {
            self.is_open(top, answering)
        } else {
            self.open.get(&key).copied().unwrap_or(false)
        };
        self.open.insert(key, !open);
        Some(top)
    }

    // The top row that holds `key`: the row itself, or the fold it sits in.
    fn place(&self, key: RowKey) -> Option<usize> {
        fn holds(rows: &[Rc<Row>], key: RowKey) -> bool {
            rows.iter().any(|row| {
                row.key() == key
                    || match &row.kind {
                        RowKind::Bundle(members) => holds(members, key),
                        RowKind::Turn(turn) => holds(&turn.members, key),
                        _ => false,
                    }
            })
        }
        self.rows.iter().enumerate().find_map(|(top, row)| {
            if row.key() == key {
                return Some(top);
            }
            match &row.kind {
                RowKind::Bundle(members) => holds(members, key).then_some(top),
                RowKind::Turn(turn) => holds(&turn.members, key).then_some(top),
                _ => None,
            }
        })
    }
}

// A run of looking work is one row, whether it sits in the transcript or in a turn's group.
fn bundle(rows: &mut Vec<Rc<Row>>, index: usize) -> usize {
    let first = if index > 0 && joins(rows, index - 1) {
        index - 1
    } else {
        index
    };
    if joins(rows, first) && joins(rows, first + 1) {
        return join(rows, first);
    }
    first
}

fn joins(rows: &[Rc<Row>], index: usize) -> bool {
    rows.get(index).is_some_and(|row| match &row.kind {
        RowKind::Work(tool) => tool.folds(),
        RowKind::Bundle(_) => true,
        _ => false,
    })
}

fn join(rows: &mut Vec<Rc<Row>>, first: usize) -> usize {
    let second = rows.remove(first + 1);
    let lead = rows.remove(first);
    let id = lead.id;
    let second_id = second.id;
    let mut members = match shared(lead).kind {
        RowKind::Bundle(members) => members,
        kind => vec![Rc::new(Row { id, kind })],
    };
    match shared(second).kind {
        RowKind::Bundle(more) => members.extend(more),
        kind => members.push(Rc::new(Row {
            id: second_id,
            kind,
        })),
    }
    rows.insert(
        first,
        Rc::new(Row {
            id,
            kind: RowKind::Bundle(members),
        }),
    );
    first
}

fn shared(row: Rc<Row>) -> Row {
    Rc::try_unwrap(row).unwrap_or_else(|row| (*row).clone())
}

fn tool_at(members: &mut [Rc<Row>], index: usize) -> Option<&mut ToolRow> {
    match &mut Rc::make_mut(members.get_mut(index)?).kind {
        RowKind::Work(tool) => Some(tool.as_mut()),
        _ => None,
    }
}

fn merge(seen: &mut ToolRow, delta: ToolRow) {
    let ToolRow {
        call,
        counts,
        diff_body,
        to,
        ..
    } = delta;
    // The line count follows the kind and the output, so only a delta that changes one retakes it.
    let recount = call.output.is_some() || call.kind.is_some();
    if !call.diff.is_empty() {
        seen.counts = counts;
        seen.diff_body = diff_body;
    }
    seen.call.merge(call);
    if recount {
        seen.lines = kind::lines(&seen.call);
    }
    seen.to = to;
}

#[cfg(test)]
mod tests;
