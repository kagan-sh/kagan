use crate::chat::part::model::{
    GroupState, Row, RowKey, RowKind, Staged, ThoughtRow, ToolRow, ToolStage, TurnRow,
};
use gpui::SharedString;
use kg_domain::{
    Attachment, Event, EventKind, PendingInteractionId, PlanEntry, Role, ThreadCommand, ThreadId,
    ThreadOption, Timestamp, ToolCall, ToolKind, ToolStatus, TurnOutcome, WorkKind,
};
use std::{
    collections::BTreeMap,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};
mod diff;
mod rows;
use super::kind;
pub const OUTPUT_LINES: usize = 40;
fn clock(at: Timestamp) -> SharedString {
    jiff::Timestamp::from_millisecond(at.0).map_or_else(
        |_| SharedString::default(),
        |time| {
            SharedString::from(
                time.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%H:%M")
                    .to_string(),
            )
        },
    )
}
use crate::design::prose;
use model::merge_range;
pub fn refs_of(text: &str) -> Vec<ThreadId> {
    kg_domain::bare_ids(text)
        .into_iter()
        .map(ThreadId)
        .filter(|tid| tid.0.len() > 4 && tid.plain())
        .collect()
}
pub use model::{Boundary, Fold};
const SETTLE_ROWS: usize = 32;
mod history;
impl Row {
    #[must_use]
    pub fn key(&self) -> RowKey {
        match self.kind {
            RowKind::Bundle(_) => RowKey::Bundle(self.id),
            RowKind::Turn(_) => RowKey::Turn(self.id),
            _ => RowKey::Row(self.id),
        }
    }
}
impl TurnRow {
    fn touch(&mut self, at: Timestamp) {
        if self.state == GroupState::Open {
            self.to = at;
        }
    }
}
impl ToolRow {
    #[must_use]
    pub fn new(mut call: ToolCall, at: Timestamp) -> Self {
        let (counts, diff_body) = diff::of(&call.diff);
        let lines = kind::lines(&call);
        let mcp_items = kind::mcp_items(&call);
        for diff in &mut call.diff {
            diff.old = None;
            diff.new.clear();
        }
        call.output = diff::cap_output(call.output.take());
        Self {
            counts,
            lines,
            diff_body,
            mcp_items,
            call,
            from: at,
            to: at,
        }
    }
    #[must_use]
    pub fn stage(&self) -> ToolStage {
        kind::stage_of(self.call.status)
    }
    #[must_use]
    pub fn running(&self) -> bool {
        self.stage() != ToolStage::Settled
    }
    #[must_use]
    pub fn failed(&self) -> bool {
        self.call.status == Some(ToolStatus::Failed)
    }
    #[must_use]
    pub fn live_body(&self) -> bool {
        self.running() && self.call.output.is_some() && self.call.kind != Some(ToolKind::Execute)
    }
    #[must_use]
    pub fn folds(&self) -> bool {
        self.call.status == Some(ToolStatus::Completed)
            && matches!(
                kind::of(&self.call),
                WorkKind::Read | WorkKind::Search | WorkKind::Fetch
            )
    }
    #[must_use]
    pub fn span(&self, now: Option<Timestamp>) -> Option<Duration> {
        match self.stage() {
            ToolStage::Waiting => None,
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
#[derive(Clone, Copy)]
struct Stream {
    top: usize,
    member: Option<usize>,
    id: u64,
}
#[derive(Default)]
pub struct Transcript {
    pub rows: Vec<Rc<Row>>,
    pub usage: Option<(u64, u64)>,
    pub options: Vec<ThreadOption>,
    pub options_seq: Option<u64>,
    pub commands: Vec<ThreadCommand>,
    pub commands_seq: Option<u64>,
    pub last_outcome: Option<TurnOutcome>,
    open: BTreeMap<RowKey, bool>,
    settling: BTreeMap<u64, Instant>,
    last_seq: Option<u64>,
    dirty: Option<Range<usize>>,
    streams: BTreeMap<(bool, String), Stream>,
    started: Option<Timestamp>,
    turn_seq: Option<u64>,
    group: Option<u64>,
    plan: Option<(u64, Vec<PlanEntry>)>,
}
impl Transcript {
    pub fn fold_from(&mut self, events: &[Event]) {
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
            self.absorb_inner(event);
        }
        self.flush_messages();
        self.settling.clear();
        self.seed_offered(options, commands);
    }
    pub fn absorb_live(&mut self, event: &Event, now: Instant) -> Fold {
        let fold = self.absorb_inner(event);
        if let Fold::Dirty(range) = &fold
            && matches!(&event.kind, EventKind::Tool(_) | EventKind::Thought { .. })
            && self.rows[range.start..]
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
    pub fn flush_messages(&mut self) -> Option<Range<usize>> {
        let mut dirty = self.dirty.take()?;
        let start = dirty.start.min(self.rows.len());
        let end = dirty.end.min(self.rows.len());
        for (index, shared) in self.rows.iter_mut().enumerate().take(end).skip(start) {
            if !matches!(
                &shared.kind,
                RowKind::Message { buffered, .. } if !buffered.is_empty()
            ) {
                continue;
            }
            let row = Rc::make_mut(shared);
            if let RowKind::Message {
                text,
                buffered,
                role,
                ending,
                refs,
                ..
            } = &mut row.kind
            {
                let tail = std::mem::take(buffered);
                let mut joined = String::with_capacity(text.len() + tail.len());
                joined.push_str(text);
                joined.push_str(&tail);
                *text = SharedString::from(joined);
                *ending = match role {
                    Role::User => prose::Ending::Words,
                    Role::Agent => prose::ending(text),
                };
                *refs = refs_of(text);
                dirty.start = dirty.start.min(index);
                dirty.end = dirty.end.max(index + 1);
            }
        }
        Some(dirty)
    }
    #[must_use]
    pub fn settling(&self, id: u64, now: Instant) -> bool {
        self.settling
            .get(&id)
            .is_some_and(|at| now.saturating_duration_since(*at) < crate::design::motion::SETTLE)
    }
    pub fn seed_offered(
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
    pub fn absorb(&mut self, event: &Event) -> Fold {
        let fold = self.absorb_inner(event);
        let _ = self.flush_messages();
        fold
    }
    fn absorb_inner(&mut self, event: &Event) -> Fold {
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
            EventKind::TurnStarted => self.turn_started(event),
            EventKind::TurnEnded { outcome, .. } => self.turn_ended(event, *outcome),
            EventKind::Notice { text, .. } => {
                self.close_run(event.at);
                let index = self.push(Row {
                    id: event.seq,
                    kind: RowKind::Notice(text.clone()),
                });
                Fold::Dirty(index..index + 1)
            }
            EventKind::Answered {
                title,
                option,
                text,
                ..
            } => {
                let answer = if text.is_empty() { option } else { text };
                self.close_run(event.at);
                let index = self.push(Row {
                    id: event.seq,
                    kind: RowKind::Notice(format!("Answered {title} — {answer}")),
                });
                Fold::Dirty(index..index + 1)
            }
            _ => Fold::Ignored,
        };
        if let Fold::Dirty(range) = &fold {
            self.dirty = merge_range(self.dirty.take(), Some(range.clone()));
        }
        fold
    }
    pub fn messages(&self) -> impl Iterator<Item = (u64, Role)> + '_ {
        self.rows.iter().filter_map(|row| match &row.kind {
            RowKind::Message { role, .. } => Some((row.id, *role)),
            _ => None,
        })
    }
    fn push(&mut self, row: Row) -> usize {
        self.rows.push(Rc::new(row));
        self.rows.len() - 1
    }
    #[must_use]
    pub fn plan(&self) -> Option<(u64, &[PlanEntry])> {
        let (id, entries) = self.plan.as_ref()?;
        Some((*id, entries))
    }
    #[must_use]
    pub fn approval(&self, id: &PendingInteractionId) -> Option<&ToolRow> {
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
        self.rows.iter().rev().find_map(|row| find(row, id))
    }
    fn close_run(&mut self, at: Timestamp) {
        let Some((_, turn)) = self.group_mut() else {
            return;
        };
        if turn.state == GroupState::Open {
            turn.state = GroupState::RunEnded;
            turn.to = at;
        }
    }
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
        Fold::Dirty(top..top + 1)
    }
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
        if let Some(stream) = message_id
            .as_deref()
            .and_then(|message_id| self.stream_row(thought, message_id))
        {
            let top = self.append(stream, text, event.at);
            return Fold::Dirty(top..top + 1);
        }
        if thought && self.started.is_some() {
            if message_id.is_none()
                && let Some(top) = self.join_step(text, event.at)
            {
                return Fold::Dirty(top..top + 1);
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
            return Fold::Dirty(top..top + 1);
        }
        let last = self.rows.len().checked_sub(1);
        if let Some(index) = last
            && self.turn_seq.is_none_or(|from| self.rows[index].id > from)
        {
            let row = Rc::make_mut(&mut self.rows[index]);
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
                        buffered,
                        staged: kept,
                        ..
                    } => {
                        buffered.push_str(text);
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
                return Fold::Dirty(index..index + 1);
            }
        }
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
                Role::User => prose::Ending::Words,
                Role::Agent => prose::ending(text),
            };
            RowKind::Message {
                role,
                text: SharedString::from(text),
                buffered: String::new(),
                message_id: message_id.clone(),
                staged: staged(attachments),
                ending,
                refs: refs_of(text),
                clock: clock(event.at),
            }
        };
        let top = self.push(Row {
            id: event.seq,
            kind,
        });
        self.open_stream(false, message_id, top, None, event.seq);
        Fold::Dirty(top..top + 1)
    }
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
    fn append(&mut self, stream: Stream, text: &str, at: Timestamp) -> usize {
        match (
            &mut Rc::make_mut(&mut self.rows[stream.top]).kind,
            stream.member,
        ) {
            (RowKind::Message { buffered, .. }, None) => {
                buffered.push_str(text);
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
                top..top + 1
            } else {
                let bundled = bundle(&mut self.rows, top);
                bundled..bundled + 1
            });
        }
        let at = delta.to;
        let row = Rc::new(Row {
            id: seq,
            kind: RowKind::Work(Box::new(delta)),
        });
        if self.started.is_some() {
            let (top, _) = self.group_step(row, at);
            return Fold::Dirty(top..top + 1);
        }
        self.rows.push(row);
        let index = self.rows.len() - 1;
        let bundled = bundle(&mut self.rows, index);
        Fold::Dirty(bundled..bundled + 1)
    }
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
    #[must_use]
    pub fn live_last(&self) -> bool {
        match self.rows.last().map(|row| &row.kind) {
            Some(RowKind::Thought(thought)) => !thought.text.is_empty(),
            Some(RowKind::Work(tool)) => tool.live_body(),
            Some(RowKind::Turn(turn)) => turn.state == GroupState::Open,
            _ => false,
        }
    }
    #[must_use]
    pub fn ticking(&self, live: bool) -> bool {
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
    #[must_use]
    pub fn auto_open(&self, index: usize, answering: bool) -> bool {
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
    #[must_use]
    pub fn is_open(&self, index: usize, answering: bool) -> bool {
        let Some(row) = self.rows.get(index) else {
            return false;
        };
        self.open
            .get(&row.key())
            .copied()
            .unwrap_or_else(|| self.auto_open(index, answering))
    }
    #[must_use]
    pub fn member_choice(&self, key: RowKey) -> Option<bool> {
        self.open.get(&key).copied()
    }
    pub fn toggle(&mut self, key: RowKey, answering: bool) -> Option<usize> {
        let top = self.place(key)?;
        let open = if self.rows.get(top)?.key() == key {
            self.is_open(top, answering)
        } else {
            self.open.get(&key).copied().unwrap_or(false)
        };
        self.open.insert(key, !open);
        Some(top)
    }
    pub fn reveal(&mut self, key: RowKey) -> Option<usize> {
        let top = self.place(key)?;
        if self.open.get(&key).copied() == Some(true) {
            return None;
        }
        self.open.insert(key, true);
        Some(top)
    }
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
pub mod model;
#[cfg(test)]
mod tests;
