use crate::kagan::chat::view::{Above, ChatView, Pages};
use gpui::{App, Context};
use kg_domain::{
    EVENTS_PAGE, EVENTS_PAGE_MAX, Event, EventKind, Op, OpError, OpResult, Order, Role,
    ThreadCommand, ThreadId, ThreadOp, ThreadOption,
};
use kg_ui_shared::chat::part::{Boundary, Fold, Transcript};
use std::{ops::Range, time::Duration};
fn turn_split(events: &[Event]) -> usize {
    events
        .iter()
        .position(|event| matches!(event.kind, EventKind::TurnStarted))
        .unwrap_or(events.len())
}
fn boundary_prefix(
    events: &[Event],
    fallback: Option<Boundary>,
) -> (Vec<Event>, usize, Option<Boundary>) {
    if events
        .first()
        .is_none_or(|event| Boundary::of(event).is_some())
    {
        return (Vec::new(), 0, None);
    }
    let split = turn_split(events);
    let prefix = &events[..split];
    let boundary_rows = Transcript::prefix_rows(prefix);
    let boundary_after = if split < events.len() {
        Boundary::of(&events[split])
    } else {
        fallback
    };
    (prefix.to_vec(), boundary_rows, boundary_after)
}
const STREAM_FRAME: Duration = Duration::from_millis(16);
fn merge_dirty(left: Option<Range<usize>>, right: Range<usize>) -> Range<usize> {
    match left {
        Some(left) => left.start.min(right.start)..left.end.max(right.end),
        None => right,
    }
}
struct Page {
    events: Vec<Event>,
    above: Above,
    options: Option<(u64, Vec<ThreadOption>)>,
    commands: Option<(u64, Vec<ThreadCommand>)>,
}
impl ChatView {
    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        let read = read_page(&self.thread, None, cx);
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            _ = this.update(cx, |this, cx| {
                if let Ok(page) = read {
                    this.pages = Pages::Held { above: page.above };
                    let mut events = page.events;
                    let pending = std::mem::take(&mut this.pending);
                    let last = events.last().map_or(0, |event| event.seq);
                    events.extend(pending.into_iter().filter(|event| event.seq > last));
                    this.transcript.fold_from(&events);
                    this.transcript.seed_offered(page.options, page.commands);
                    this.record_history(&events);
                    this.refresh_commands();
                } else {
                    this.pages = Pages::Unread;
                    let pending = std::mem::take(&mut this.pending);
                    this.transcript.fold_from(&pending);
                    this.record_history(&pending);
                    this.refresh_commands();
                }
                this.read_children(cx);
                this.sync(cx);
                if this.search.is_some() && this.older_waits() {
                    this.load_all_history(cx);
                }
            });
        }));
    }
    fn record_history(&mut self, events: &[Event]) {
        self.oldest_seq = events.first().map(|event| event.seq);
        self.oldest_boundary = events.first().and_then(Boundary::of);
        self.turn_starts = events
            .iter()
            .filter(|event| matches!(event.kind, EventKind::TurnStarted))
            .map(|event| event.seq)
            .collect();
        let (boundary_events, boundary_rows, boundary_after) = boundary_prefix(events, None);
        self.boundary_events = boundary_events;
        self.boundary_rows = boundary_rows;
        self.boundary_after = boundary_after;
    }
    pub(super) fn older_page(&mut self, cx: &mut Context<Self>) {
        let Some(first) = self.oldest_seq else {
            return;
        };
        if !self.older_waits() || self.older_task.is_some() {
            return;
        }
        let read = read_page(&self.thread, Some(first), cx);
        self.older_task = Some(cx.spawn(async move |this, cx| {
            let read = read.await;
            _ = this.update(cx, |this, cx| {
                this.older_task = None;
                let Ok(page) = read else {
                    this.pages = Pages::Held {
                        above: Above::Failed,
                    };
                    cx.notify();
                    return;
                };
                if page.events.is_empty() {
                    this.pages = Pages::Held { above: Above::End };
                    return;
                }
                this.pages = Pages::Held { above: page.above };
                this.turn_starts.extend(
                    page.events
                        .iter()
                        .filter(|event| matches!(event.kind, EventKind::TurnStarted))
                        .map(|event| event.seq),
                );
                let anchor = this.scroller.read(cx).logical_scroll_top();
                let held = this.transcript.rows.get(anchor.item_ix).map(|row| row.id);
                if this.boundary_events.is_empty() {
                    this.prepend_page(&page.events, held, anchor, cx);
                } else {
                    this.replace_boundary_page(page.events, held, anchor, cx);
                }
            });
        }));
    }
    pub(super) fn load_all_history(&mut self, cx: &mut Context<Self>) {
        let Some(first) = self.oldest_seq else {
            return;
        };
        if !self.older_waits() {
            return;
        }
        let read = read_log(
            &self.thread,
            Log {
                after: None,
                before: Some(first),
                limit: None,
                order: Order::Asc,
                kind: None,
                all: true,
            },
            cx,
        );
        self.older_task = Some(cx.spawn(async move |this, cx| {
            let read = events_of(read.await);
            _ = this.update(cx, |this, cx| {
                this.older_task = None;
                let Ok(events) = read else {
                    this.pages = Pages::Held {
                        above: Above::Failed,
                    };
                    cx.notify();
                    return;
                };
                this.pages = Pages::Held { above: Above::End };
                if !events.is_empty() {
                    this.turn_starts.extend(
                        events
                            .iter()
                            .filter(|event| matches!(event.kind, EventKind::TurnStarted))
                            .map(|event| event.seq),
                    );
                    let anchor = this.scroller.read(cx).logical_scroll_top();
                    let held = this.transcript.rows.get(anchor.item_ix).map(|row| row.id);
                    if this.boundary_events.is_empty() {
                        this.prepend_page(&events, held, anchor, cx);
                    } else {
                        this.replace_boundary_page(events, held, anchor, cx);
                    }
                }
                if this.search.is_some() {
                    let jump = this
                        .search
                        .as_ref()
                        .is_some_and(|search| search.current.is_none());
                    this.refresh_search(jump, cx);
                }
            });
        }));
    }
    fn prepend_page(
        &mut self,
        events: &[Event],
        held: Option<u64>,
        anchor: gpui::ListOffset,
        cx: &mut Context<Self>,
    ) {
        let old_boundary = self.oldest_boundary;
        let added = self.transcript.prepend_older(events, old_boundary);
        self.oldest_seq = events.first().map(|event| event.seq);
        self.oldest_boundary = events.first().and_then(Boundary::of);
        let (boundary_events, boundary_rows, boundary_after) =
            boundary_prefix(events, old_boundary);
        self.boundary_events = boundary_events;
        self.boundary_rows = boundary_rows;
        self.boundary_after = boundary_after;
        self.splice_scroller(0..0, added, held, anchor, cx);
        self.sync(cx);
    }
    fn replace_boundary_page(
        &mut self,
        events: Vec<Event>,
        held: Option<u64>,
        anchor: gpui::ListOffset,
        cx: &mut Context<Self>,
    ) {
        let old_boundary_rows = self.boundary_rows;
        let old_boundary_after = self.boundary_after;
        let mut combined = events;
        combined.append(&mut self.boundary_events);
        self.oldest_seq = combined.first().map(|event| event.seq);
        self.oldest_boundary = combined.first().and_then(Boundary::of);
        let (boundary_events, boundary_rows, boundary_after) =
            boundary_prefix(&combined, old_boundary_after);
        self.boundary_events = boundary_events;
        self.boundary_rows = boundary_rows;
        self.boundary_after = boundary_after;
        let (removed, added) =
            self.transcript
                .replace_older(old_boundary_rows, &combined, old_boundary_after);
        self.splice_scroller(0..removed, added, held, anchor, cx);
        self.sync(cx);
    }
    fn splice_scroller(
        &mut self,
        old: Range<usize>,
        added: usize,
        held: Option<u64>,
        anchor: gpui::ListOffset,
        cx: &mut Context<Self>,
    ) {
        if old.end == 0 && added == 0 {
            return;
        }
        let at = held.map(|id| {
            self.transcript
                .rows
                .partition_point(|row| row.id <= id)
                .saturating_sub(1)
        });
        self.frame.scroller_quiet = true;
        self.scroller.update(cx, |state, cx| {
            state.splice(old, added, cx);
            if let Some(at) = at {
                state.scroll_to_offset(
                    gpui::ListOffset {
                        item_ix: at,
                        offset_in_item: anchor.offset_in_item,
                    },
                    cx,
                );
            }
        });
    }
    pub(super) fn older_waits(&self) -> bool {
        matches!(
            self.pages,
            Pages::Held {
                above: Above::More | Above::Failed
            }
        )
    }
    pub(super) fn page_problem(&self) -> Option<&'static str> {
        match self.pages {
            Pages::Unread => Some("Could not read this chat's log. Open the thread again to try."),
            Pages::Held {
                above: Above::Failed,
            } => Some("Could not load older events. Scroll up to try again."),
            Pages::Waiting
            | Pages::Held {
                above: Above::More | Above::End,
            } => None,
        }
    }
    pub(super) fn older_at_top(&mut self, cx: &mut Context<Self>) {
        if self.older_task.is_some() || !self.older_waits() {
            return;
        }
        if self.scroller.read(cx).logical_scroll_top().item_ix > 0 {
            return;
        }
        self.older_page(cx);
    }
    fn is_stream(event: &Event) -> bool {
        matches!(
            &event.kind,
            EventKind::Message {
                role: Role::Agent,
                ..
            } | EventKind::Thought { .. }
        )
    }
    fn schedule_stream(&mut self, cx: &mut Context<Self>) {
        if self.stream_task.is_some() {
            return;
        }
        self.stream_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STREAM_FRAME).await;
            _ = this.update(cx, ChatView::flush_stream);
        }));
    }
    fn flush_stream(&mut self, cx: &mut Context<Self>) {
        let Some(dirty) = self.drain_stream(cx) else {
            return;
        };
        let dirty = match self.transcript.flush_messages() {
            Some(range) => merge_dirty(Some(dirty), range),
            None => dirty,
        };
        self.finish_fold(Some(dirty), cx);
    }
    fn drain_stream(&mut self, cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.stream_task = None;
        let events = std::mem::take(&mut self.stream);
        let mut dirty = None;
        for event in &events {
            if let Some(range) = self.apply_event(event, cx) {
                dirty = Some(merge_dirty(dirty, range));
            }
        }
        dirty
    }
    fn apply_event(&mut self, event: &Event, cx: &mut Context<Self>) -> Option<Range<usize>> {
        if self.oldest_seq.is_none() {
            self.oldest_seq = Some(event.seq);
        }
        if self.oldest_boundary.is_none() {
            self.oldest_boundary = Boundary::of(event);
        }
        if matches!(event.kind, EventKind::TurnStarted) {
            self.turn_starts.push(event.seq);
        }
        let now = cx.background_executor().now();
        let dirty = match self.transcript.absorb_live(event, now) {
            Fold::Dirty(range) => Some(range),
            Fold::Ignored => None,
        };
        if matches!(event.kind, EventKind::Commands { .. }) {
            self.refresh_commands();
        }
        dirty
    }
    fn finish_fold(&mut self, dirty: Option<Range<usize>>, cx: &mut Context<Self>) {
        self.sync(cx);
        let Some(range) = dirty else {
            return;
        };
        let count = self.scroller.read(cx).item_count();
        let start = range.start.min(count);
        let end = range.end.min(count);
        if start >= end {
            return;
        }
        let quiet = self.frame.scroller_quiet;
        self.frame.scroller_quiet = true;
        if !self
            .scroller
            .update(cx, |state, cx| state.remeasure_items(start..end, cx))
        {
            self.frame.scroller_quiet = quiet;
        }
    }
    pub(super) fn absorb(&mut self, event: &Event, cx: &mut Context<Self>) {
        if event.thread_id == self.thread && matches!(event.kind, EventKind::Rewound { .. }) {
            self.pending.clear();
            self.stream.clear();
            self.stream_task = None;
            self.boundary_events.clear();
            self.boundary_rows = 0;
            self.boundary_after = None;
            self.oldest_seq = None;
            self.oldest_boundary = None;
            self.turn_starts.clear();
            self.pages = Pages::Waiting;
            self.older_task = None;
            self.transcript.fold_from(&[]);
            self.transcript.options.clear();
            self.transcript.options_seq = None;
            self.transcript.commands.clear();
            self.transcript.commands_seq = None;
            self.load(cx);
            self.sync(cx);
            return;
        }
        if self.pages == Pages::Waiting {
            self.pending.push(event.clone());
            return;
        }
        if Self::is_stream(event) {
            self.stream.push(event.clone());
            self.schedule_stream(cx);
            return;
        }
        let mut dirty = self.drain_stream(cx);
        if let Some(range) = self.apply_event(event, cx) {
            dirty = Some(merge_dirty(dirty, range));
        }
        if let Some(range) = self.transcript.flush_messages() {
            dirty = Some(merge_dirty(dirty, range));
        }
        self.finish_fold(dirty, cx);
    }
}
#[derive(Clone, Copy)]
struct Log {
    after: Option<u64>,
    before: Option<u64>,
    limit: Option<u32>,
    order: Order,
    kind: Option<&'static str>,
    all: bool,
}
fn read_page(
    thread: &ThreadId,
    before: Option<u64>,
    cx: &mut App,
) -> gpui::Task<Result<Page, OpError>> {
    let newest = read_log(
        thread,
        Log {
            after: None,
            before,
            limit: Some(EVENTS_PAGE),
            order: Order::Desc,
            kind: None,
            all: false,
        },
        cx,
    );
    let offered = before.is_none().then(|| {
        (
            read_offered(thread, "options", cx),
            read_offered(thread, "commands", cx),
        )
    });
    let id = thread.clone();
    cx.spawn(async move |cx| {
        let newest = events_of(newest.await)?;
        let (options, commands) = match offered {
            Some((options_read, commands_read)) => (
                latest_options(events_of(options_read.await)?),
                latest_commands(events_of(commands_read.await)?),
            ),
            None => (None, None),
        };
        let older = newest.len() == EVENTS_PAGE as usize;
        let above = if older { Above::More } else { Above::End };
        let Some(oldest) = newest
            .last()
            .map(|event| (event.seq, event.kind == EventKind::TurnStarted))
        else {
            return Ok(Page {
                events: Vec::new(),
                above,
                options,
                commands,
            });
        };
        let (oldest_seq, starts_turn) = oldest;
        let mut events: Vec<Event> = newest.into_iter().rev().collect();
        if starts_turn {
            return Ok(Page {
                events,
                above,
                options,
                commands,
            });
        }
        let Some(start) = cx.update(|cx| turn_start(&id, oldest_seq, cx)).await? else {
            return Ok(Page {
                events,
                above,
                options,
                commands,
            });
        };
        let gap = cx.update(|cx| {
            read_log(
                &id,
                Log {
                    after: Some(start.saturating_sub(1)),
                    before: Some(oldest_seq),
                    limit: Some(EVENTS_PAGE_MAX),
                    order: Order::Asc,
                    kind: None,
                    all: false,
                },
                cx,
            )
        });
        let mut gap = events_of(gap.await)?;
        if u64::try_from(gap.len()).is_ok_and(|len| len == oldest_seq.saturating_sub(start)) {
            gap.append(&mut events);
            events = gap;
        }
        Ok(Page {
            events,
            above,
            options,
            commands,
        })
    })
}
fn read_offered(
    thread: &ThreadId,
    kind: &'static str,
    cx: &mut App,
) -> gpui::Task<Result<OpResult, OpError>> {
    read_log(
        thread,
        Log {
            after: None,
            before: None,
            limit: Some(1),
            order: Order::Desc,
            kind: Some(kind),
            all: false,
        },
        cx,
    )
}
fn latest_options(events: Vec<Event>) -> Option<(u64, Vec<ThreadOption>)> {
    events.into_iter().find_map(|event| match event.kind {
        EventKind::Options { options } => Some((event.seq, options)),
        _ => None,
    })
}
fn latest_commands(events: Vec<Event>) -> Option<(u64, Vec<ThreadCommand>)> {
    events.into_iter().find_map(|event| match event.kind {
        EventKind::Commands { commands } => Some((event.seq, commands)),
        _ => None,
    })
}
fn turn_start(
    thread: &ThreadId,
    before: u64,
    cx: &mut App,
) -> gpui::Task<Result<Option<u64>, OpError>> {
    let read = read_log(
        thread,
        Log {
            after: None,
            before: Some(before),
            limit: Some(1),
            order: Order::Desc,
            kind: Some("turn.started"),
            all: false,
        },
        cx,
    );
    cx.spawn(async move |_| Ok(events_of(read.await)?.first().map(|event| event.seq)))
}
fn read_log(thread: &ThreadId, log: Log, cx: &mut App) -> gpui::Task<Result<OpResult, OpError>> {
    crate::kagan::dispatch::send(
        Op::Thread(ThreadOp::Events {
            id: thread.clone(),
            after_seq: log.after,
            before_seq: log.before,
            limit: log.limit,
            order: Some(log.order),
            kind: log.kind.map(str::to_owned),
            all: log.all,
        }),
        cx,
    )
}
fn events_of(result: Result<OpResult, OpError>) -> Result<Vec<Event>, OpError> {
    match result? {
        OpResult::Events(events) => Ok(events),
        _ => Err(OpError::Failed(
            "an events read answered another result".into(),
        )),
    }
}
