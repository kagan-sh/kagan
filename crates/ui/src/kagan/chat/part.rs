use gpui::SharedString;
use std::{
    collections::BTreeMap,
    rc::Rc,
    time::{Duration, Instant},
};

use kg_domain::{
    Attachment, Event, EventKind, PendingInteractionId, PlanEntry, Role, ThreadCommand,
    ThreadOption, Timestamp, ToolCall, ToolKind, ToolStatus, TurnOutcome, WorkKind,
};

mod diff;
mod messages;
mod rows;

use super::attach::Staged;
use super::kind;
use crate::design::prose;
use diff::DiffBody;
pub(in crate::kagan::chat) use messages::MessageMark;

const SETTLE_ROWS: usize = 32;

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
        shared: SharedString,
        message_id: Option<String>,
        staged: Vec<Staged>,
        at: Timestamp,
        // What the text's last block is, taken when it arrives: reading it in a frame would parse
        // the whole message again on every frame.
        ending: prose::Ending,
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
    // A message or a notice ended this run of work, and the turn goes on. Work after it opens a
    // group of its own, below the message, so the rows stay in time order.
    RunEnded,
    Ended(TurnOutcome),
}

impl TurnRow {
    // A closed run keeps its end, so only a chunk of an open run stretches the span.
    fn touch(&mut self, at: Timestamp) {
        if self.state == GroupState::Open {
            self.to = at;
        }
    }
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
    pub(super) mcp_items: Option<usize>,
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
            mcp_items: kind::mcp_items(&call),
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
    pub(super) fn span(&self, now: Option<Timestamp>) -> Option<Duration> {
        match self.stage() {
            ToolStage::Waiting => None,
            // A running step has no end event yet, so its time counts to the clock the view saw.
            ToolStage::Running => Some(kind::span_of(
                self.from,
                self.to.max(now.unwrap_or(self.to)),
            )),
            ToolStage::Settled => {
                let span = kind::span_of(self.from, self.to);
                (!span.is_zero()).then_some(span)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fold {
    Ignored,
    Dirty(usize),
}

// The row one stream of the live turn writes: a message or a thought, by the agent's message id.
#[derive(Clone, Copy)]
struct Stream {
    top: usize,
    // The member index, when the stream writes a step inside the turn's group.
    member: Option<usize>,
    // The row's own id: a fold joins the steps above it, so its place can move; the id cannot.
    id: u64,
}

#[derive(Default)]
pub(super) struct Transcript {
    // Rows are shared with the renderer, so a frame never copies a body's output or a diff.
    pub(super) rows: Vec<Rc<Row>>,
    // Every message in the transcript, rebuilt only where a change reached it, so a frame maps
    // these instead of walking the rows.
    pub(super) messages: Vec<MessageMark>,
    pub(super) usage: Option<(u64, u64)>,
    // The modes and options the agent offers, whole; the box's chip and its menu read this.
    pub(super) options: Vec<ThreadOption>,
    pub(super) options_seq: Option<u64>,
    // The slash commands the agent advertises, whole; the box's command list reads this.
    pub(super) commands: Vec<ThreadCommand>,
    pub(super) commands_seq: Option<u64>,
    pub(super) last_outcome: Option<TurnOutcome>,
    open: BTreeMap<RowKey, bool>,
    settling: BTreeMap<u64, Instant>,
    last_seq: Option<u64>,
    // The rows the live turn's streams are still writing, by their kind and message id: several
    // streams of one turn arrive interleaved, so a chunk joins its own row wherever the others put
    // theirs, and a message and a thought never share a row when an agent gives them one id.
    streams: BTreeMap<(bool, String), Stream>,
    // The open turn's start, so its first group spans the turn, and the id of the group it last
    // opened, which the turn's end settles. A turn that never wrote its end leaves both set.
    started: Option<Timestamp>,
    // The newest turn's start, as its seq: a chunk that names no message joins only a row this
    // turn wrote, never one the turn before left last.
    turn_seq: Option<u64>,
    group: Option<u64>,
    // The plan card over the box reads the turn's latest plan; the transcript draws no row for it.
    plan: Option<(u64, Vec<PlanEntry>)>,
    #[cfg(test)]
    pub(super) mark_builds: usize,
}

impl Transcript {
    // Rebuilds the rows from the whole log held, keeping the rows the person opened.
    pub(super) fn fold_from(&mut self, events: &[Event]) {
        let open = std::mem::take(&mut self.open);
        let options = self
            .options_seq
            .map(|seq| (seq, std::mem::take(&mut self.options)));
        let commands = self
            .commands_seq
            .map(|seq| (seq, std::mem::take(&mut self.commands)));
        *self = Self {
            open,
            ..Self::default()
        };
        for event in events {
            self.absorb(event);
        }
        self.settling.clear();
        self.seed_offered(options, commands);
    }

    pub(super) fn absorb_live(&mut self, event: &Event, now: Instant) -> Fold {
        let fold = self.absorb(event);
        if let Fold::Dirty(from) = fold
            && matches!(&event.kind, EventKind::Tool(_) | EventKind::Thought { .. })
            && self.rows[from..]
                .iter()
                .any(|row| rows::settles(row, event.seq))
        {
            self.settling
                .retain(|_, at| now.saturating_duration_since(*at) < crate::design::motion::SETTLE);
            if self.settling.len() >= SETTLE_ROWS
                && let Some(oldest) = self.settling.keys().next().copied()
            {
                self.settling.remove(&oldest);
            }
            self.settling.insert(event.seq, now);
        }
        fold
    }

    pub(super) fn settling(&self, id: u64, now: Instant) -> bool {
        self.settling
            .get(&id)
            .is_some_and(|at| now.saturating_duration_since(*at) < crate::design::motion::SETTLE)
    }

    pub(super) fn seed_offered(
        &mut self,
        options: Option<(u64, Vec<ThreadOption>)>,
        commands: Option<(u64, Vec<ThreadCommand>)>,
    ) {
        if let Some((seq, offered)) = options
            && self.options_seq.is_none_or(|known| seq > known)
        {
            self.options_seq = Some(seq);
            self.options = offered;
        }
        if let Some((seq, offered)) = commands
            && self.commands_seq.is_none_or(|known| seq > known)
        {
            self.commands_seq = Some(seq);
            self.commands = offered;
        }
    }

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
                ..
            } => self.chunk(*role, text, message_id.clone(), attachments, event, false),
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
                self.options_seq = Some(event.seq);
                self.options.clone_from(options);
                Fold::Ignored
            }
            EventKind::Commands { commands } => {
                self.commands_seq = Some(event.seq);
                self.commands.clone_from(commands);
                Fold::Ignored
            }
            EventKind::TurnStarted => {
                // The group of a turn that stopped without its own end, because kagan quit, is over.
                let calls = rows::interrupt_open_calls(&mut self.rows);
                let settled = self.finish(GroupState::Ended(TurnOutcome::Interrupted), None);
                self.streams.clear();
                self.turn_seq = Some(event.seq);
                self.started = Some(event.at);
                self.plan = None;
                self.last_outcome = None;
                if calls && matches!(settled, Fold::Ignored) {
                    Fold::Dirty(0)
                } else {
                    settled
                }
            }
            EventKind::TurnEnded { outcome, .. } => {
                self.streams.clear();
                self.last_outcome = Some(*outcome);
                self.plan = None;
                let calls = rows::interrupt_open_calls(&mut self.rows);
                if self.started.take().is_none() {
                    return if calls { Fold::Dirty(0) } else { Fold::Ignored };
                }
                self.finish(GroupState::Ended(*outcome), Some(event.at))
            }
            EventKind::Notice { text, .. } => {
                self.close_run(event.at);
                Fold::Dirty(self.push(Row {
                    id: event.seq,
                    kind: RowKind::Notice(text.clone()),
                }))
            }
            EventKind::Answered {
                title,
                option,
                text,
                ..
            } => {
                let answer = if text.is_empty() { option } else { text };
                self.close_run(event.at);
                Fold::Dirty(self.push(Row {
                    id: event.seq,
                    kind: RowKind::Notice(format!("Answered {title} — {answer}")),
                }))
            }
            _ => Fold::Ignored,
        };
        if let Fold::Dirty(from) = fold {
            self.refresh_messages(from);
        }
        fold
    }

    // A row change is reported from the first row it touched, so only the marks from there on are
    // rebuilt: a streamed chunk retakes the one line it rewrote, not the transcript.
    fn refresh_messages(&mut self, from: usize) {
        #[cfg(test)]
        {
            self.mark_builds += 1;
        }
        self.messages.retain(|message| message.index < from);
        self.messages.extend(messages::after(&self.rows, from));
    }

    fn push(&mut self, row: Row) -> usize {
        self.rows.push(Rc::new(row));
        self.rows.len() - 1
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
    // `Working`; the turn itself goes on. The group is found by its id, because a message the turn
    // sent earlier can sit after it, and the run it ends is still this turn's.
    fn close_run(&mut self, at: Timestamp) {
        let Some((_, turn)) = self.group_mut() else {
            return;
        };
        if turn.state == GroupState::Open {
            turn.state = GroupState::RunEnded;
            turn.to = at;
        }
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
        // A turn can run several streams at once, so their chunks arrive interleaved: a chunk joins
        // the row its own message id opened, wherever the other streams have put theirs.
        if let Some(stream) = message_id
            .as_deref()
            .and_then(|message_id| self.stream_row(thought, message_id))
        {
            return Fold::Dirty(self.append(stream, text, event.at));
        }
        // A thought is one of the turn's steps, so it joins the turn's group: a stream of chunks
        // of one message stays one step, and a new message is a new step.
        if thought && self.started.is_some() {
            if message_id.is_none()
                && let Some(top) = self.join_step(text, event.at)
            {
                return Fold::Dirty(top);
            }
            let row = Rc::new(Row {
                id: event.seq,
                kind: RowKind::Thought(Box::new(ThoughtRow {
                    text: text.to_owned(),
                    message_id: message_id.clone(),
                    from: event.at,
                    to: event.at,
                })),
            });
            let (top, member) = self.group_step(row, event.at);
            self.open_stream(true, message_id, top, Some(member), event.seq);
            return Fold::Dirty(top);
        }
        let last = self.rows.len().checked_sub(1);
        // A chunk that names no message joins the last row of its kind, but never one the turn
        // before wrote: that is another message, not more of this one.
        if let Some(index) = last
            && self.turn_seq.is_none_or(|from| self.rows[index].id > from)
        {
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
                        shared,
                        staged: kept,
                        ending,
                        ..
                    } => {
                        joined.push_str(text);
                        *shared = SharedString::from(joined.clone());
                        *ending = prose::ending(joined);
                        if !attachments.is_empty() {
                            kept.clone_from(&staged(attachments));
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
        // A message that starts ends the run of work before it, so the group it follows stops
        // saying `Working`; one that goes on is the stream that already began.
        if !thought {
            self.close_run(event.at);
        }
        let kind = if thought {
            RowKind::Thought(Box::new(ThoughtRow {
                text: text.to_owned(),
                message_id: message_id.clone(),
                from: event.at,
                to: event.at,
            }))
        } else {
            let ending = match role {
                // A person's block sits in a bubble at most 80% of the column, so it never takes
                // the room the chip needs at the bubble's left.
                Role::User => prose::Ending::Words,
                Role::Agent => prose::ending(text),
            };
            RowKind::Message {
                role,
                text: text.to_owned(),
                shared: SharedString::from(text.to_owned()),
                message_id: message_id.clone(),
                staged: staged(attachments),
                at: event.at,
                ending,
            }
        };
        let top = self.push(Row {
            id: event.seq,
            kind,
        });
        self.open_stream(false, message_id, top, None, event.seq);
        Fold::Dirty(top)
    }

    // A thought chunk that names no message joins the step in hand, as one with an id joins the
    // row its id opened: one stream of thought chunks stays one step. A chunk is never new work,
    // so it does not reopen a run a message ended.
    fn join_step(&mut self, text: &str, at: Timestamp) -> Option<usize> {
        let (top, turn) = self.group_mut()?;
        let RowKind::Thought(seen) = &mut Rc::make_mut(turn.members.last_mut()?).kind else {
            return None;
        };
        if seen.message_id.is_some() {
            return None;
        }
        seen.text.push_str(text);
        seen.to = at;
        turn.touch(at);
        Some(top)
    }

    // Remembers the row a stream of the live turn writes, so its next chunk joins it by id.
    fn open_stream(
        &mut self,
        thought: bool,
        message_id: Option<String>,
        top: usize,
        member: Option<usize>,
        id: u64,
    ) {
        if self.started.is_some()
            && let Some(message_id) = message_id
        {
            self.streams
                .insert((thought, message_id), Stream { top, member, id });
        }
    }

    // The row a stream writes, by the kind and id it opened. A fold joins the steps above it, so the
    // row can have moved down its group's list since it was found: its own id says where it is now.
    fn stream_row(&mut self, thought: bool, message_id: &str) -> Option<Stream> {
        let key = (thought, message_id.to_owned());
        let stream = *self.streams.get(&key)?;
        if self.row_id(stream) == Some(stream.id) {
            return Some(stream);
        }
        let (top, member) = self.placed(stream.id)?;
        let moved = Stream {
            top,
            member,
            ..stream
        };
        self.streams.insert(key, moved);
        Some(moved)
    }

    fn row_id(&self, stream: Stream) -> Option<u64> {
        let row = self.rows.get(stream.top)?;
        match (stream.member, &row.kind) {
            (Some(member), RowKind::Turn(turn)) => turn.members.get(member).map(|step| step.id),
            (None, _) => Some(row.id),
            _ => None,
        }
    }

    // Where the row with this id is now: its own row, or the member of the group that holds it.
    fn placed(&self, id: u64) -> Option<(usize, Option<usize>)> {
        let top = self.place(RowKey::Row(id))?;
        match &self.rows[top].kind {
            RowKind::Turn(turn) => Some((
                top,
                Some(turn.members.iter().position(|step| step.id == id)?),
            )),
            _ => (self.rows[top].id == id).then_some((top, None)),
        }
    }

    // Adds a chunk to the row its stream opened, and names the top row that changed.
    fn append(&mut self, stream: Stream, text: &str, at: Timestamp) -> usize {
        match (
            &mut Rc::make_mut(&mut self.rows[stream.top]).kind,
            stream.member,
        ) {
            (
                RowKind::Message {
                    text: joined,
                    shared,
                    ending,
                    role,
                    ..
                },
                None,
            ) => {
                joined.push_str(text);
                *shared = SharedString::from(joined.clone());
                *ending = match role {
                    Role::User => prose::Ending::Words,
                    Role::Agent => prose::ending(joined),
                };
            }
            (RowKind::Turn(turn), Some(member)) => {
                if let Some(step) = turn.members.get_mut(member)
                    && let RowKind::Thought(seen) = &mut Rc::make_mut(step).kind
                {
                    seen.text.push_str(text);
                    seen.to = at;
                }
                turn.touch(at);
            }
            // The key names the kind the stream opened, so a stream can only find its own row.
            _ => unreachable!("a stream joins only a row of its own kind"),
        }
        stream.top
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
                        turn.touch(at);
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
            let (top, _) = self.group_step(row, at);
            return Fold::Dirty(top);
        }
        self.rows.push(row);
        let index = self.rows.len() - 1;
        Fold::Dirty(bundle(&mut self.rows, index))
    }

    // Puts one step into the turn's group, starting the group when the turn's run of work starts or
    // a message ended the group before: a message is a boundary, so the steps after it open a group
    // below it and the newest work stays the last row.
    fn group_step(&mut self, row: Rc<Row>, at: Timestamp) -> (usize, usize) {
        if let Some((top, turn)) = self.group_mut()
            && turn.state == GroupState::Open
        {
            turn.members.push(row);
            turn.to = at;
            let last = turn.members.len() - 1;
            let member = bundle(&mut turn.members, last);
            return (top, member);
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
        (self.rows.len() - 1, 0)
    }

    pub(super) fn live_last(&self) -> bool {
        match self.rows.last().map(|row| &row.kind) {
            Some(RowKind::Thought(thought)) => !thought.text.is_empty(),
            Some(RowKind::Work(tool)) => tool.live_body(),
            Some(RowKind::Turn(turn)) => turn.state == GroupState::Open,
            _ => false,
        }
    }

    // Whether a row shows a time that is still counting: a running step or the group of a turn
    // that is still open, wherever it sits, because a message can close a group while a step in
    // it still runs. A waiting step has no time yet and a finished one keeps the time it took, so
    // neither counts. A thread that is not busy left every open group or step over.
    pub(super) fn ticking(&self, live: bool) -> bool {
        fn counts(row: &Row) -> bool {
            match &row.kind {
                RowKind::Work(tool) => tool.stage() == ToolStage::Running,
                RowKind::Turn(turn) => {
                    turn.state == GroupState::Open || turn.members.iter().any(|row| counts(row))
                }
                RowKind::Bundle(members) => members.iter().any(|row| counts(row)),
                _ => false,
            }
        }
        live && self.rows.iter().any(|row| counts(row))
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

fn staged(attachments: &[Attachment]) -> Vec<Staged> {
    attachments.iter().cloned().map(Staged::new).collect()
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
    let mcp = recount || call.name.is_some();
    if !call.diff.is_empty() {
        seen.counts = counts;
        seen.diff_body = diff_body;
    }
    seen.call.merge(call);
    if recount {
        seen.lines = kind::lines(&seen.call);
    }
    if mcp {
        seen.mcp_items = kind::mcp_items(&seen.call);
    }
    seen.to = to;
}

#[cfg(test)]
mod tests;
