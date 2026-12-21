use gpui::{App, Context};
use kg_domain::{
    EVENTS_PAGE, EVENTS_PAGE_MAX, Event, EventKind, Op, OpError, OpResult, Order, ThreadCommand,
    ThreadId, ThreadOp, ThreadOption,
};

use super::ChatView;
use super::part;

// How much of a chat's log it holds: nothing until its newest page arrives, and then what waits
// above the oldest event held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Pages {
    #[default]
    Waiting,
    // The newest page did not come: the live events alone are drawn, and showing the thread again
    // reads it.
    Unread,
    Held {
        above: Above,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Above {
    // A page waits above the oldest event held.
    More,
    // The log starts at the oldest event held, or a page above came back empty.
    End,
    // The page above did not come: the next reach of the top asks for it again.
    Failed,
}

// One page of a thread's log, oldest first, and what waits above it.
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
                    this.events = page.events;
                    // A live event that landed while the page was read joins it once, by seq.
                    let pending = std::mem::take(&mut this.pending);
                    let last = this.events.last().map_or(0, |event| event.seq);
                    this.events
                        .extend(pending.into_iter().filter(|event| event.seq > last));
                    this.transcript.fold_from(&this.events);
                    this.transcript.seed_offered(page.options, page.commands);
                    this.refresh_commands();
                } else {
                    // A load that fails still ends the wait: the live events behind it are drawn,
                    // and the box says why the log is missing.
                    this.pages = Pages::Unread;
                    let pending = std::mem::take(&mut this.pending);
                    for event in &pending {
                        this.absorb(event, cx);
                    }
                }
                this.read_children(cx);
                this.sync(cx);
                cx.notify();
            });
        }));
    }

    // The page above the oldest event held joins the transcript, and the reading position stays
    // on the row the person was on.
    pub(super) fn older_page(&mut self, cx: &mut Context<Self>) {
        let Some(first) = self.events.first().map(|event| event.seq) else {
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
                    // The page will not come: the box says so, and the next reach of the top asks
                    // again.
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
                let mut events = page.events;
                events.append(&mut this.events);
                this.events = events;
                this.refold(cx);
            });
        }));
    }

    pub(super) fn older_waits(&self) -> bool {
        matches!(
            self.pages,
            Pages::Held {
                above: Above::More | Above::Failed
            }
        )
    }

    // Why the transcript is missing a page, in one line under the box.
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

    // Rebuilds the rows from the whole log held, keeping the row the person was reading at the top.
    pub(super) fn refold(&mut self, cx: &mut Context<Self>) {
        let anchor = self.scroller.read(cx).logical_scroll_top();
        let held = self.transcript.rows.get(anchor.item_ix).map(|row| row.id);
        let old = self.transcript.rows.clone();
        self.transcript.fold_from(&self.events);
        let rows = self.transcript.rows.len();
        // The unchanged suffix keeps its rows, so the list keeps their heights and the reading position.
        let kept = old
            .iter()
            .rev()
            .zip(self.transcript.rows.iter().rev())
            .take_while(|(old, new)| {
                old.id == new.id
                    && std::mem::discriminant(&old.kind) == std::mem::discriminant(&new.kind)
            })
            .count();
        let old_changed = old.len() - kept;
        let new_changed = rows - kept;
        // The row an event seq sits in: the first row whose own first event is not after it.
        let at = held.map(|id| {
            self.transcript
                .rows
                .partition_point(|row| row.id <= id)
                .saturating_sub(1)
        });
        self.scroller.update(cx, |state, cx| {
            if old_changed == 0 && new_changed == 0 {
                cx.notify();
            } else {
                state.splice(0..old_changed, new_changed, cx);
            }
            // A scroll still landing after the list was rebuilt reaches a row no longer here, so
            // the list stays where it is until a row names its place.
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
        self.refresh_commands();
        self.sync(cx);
    }

    #[cfg(test)]
    pub(crate) fn refold_now(&mut self, cx: &mut Context<Self>) {
        self.refold(cx);
    }

    // The person reached the top of what this transcript holds: the page above it joins.
    // shortcut: a page that folds to no rows asks for the next one, so a log of thousands of
    // consecutive plan or usage events costs one read a page; upgrade with a row-aware page size
    // if such a log ever exists.
    pub(super) fn older_at_top(&mut self, cx: &mut Context<Self>) {
        if self.older_task.is_some() || !self.older_waits() {
            return;
        }
        if self.scroller.read(cx).logical_scroll_top().item_ix > 0 {
            return;
        }
        self.older_page(cx);
    }

    pub(super) fn absorb(&mut self, event: &Event, cx: &mut Context<Self>) {
        if event.thread_id == self.thread && matches!(event.kind, EventKind::Rewound { .. }) {
            self.events.clear();
            self.pending.clear();
            self.pages = Pages::Waiting;
            self.older_task = None;
            self.message_focus.clear();
            self.transcript.fold_from(&[]);
            self.transcript.options.clear();
            self.transcript.options_seq = None;
            self.transcript.commands.clear();
            self.transcript.commands_seq = None;
            self.load(cx);
            self.sync(cx);
            cx.notify();
            return;
        }
        if self.pages == Pages::Waiting {
            self.pending.push(event.clone());
            return;
        }
        self.events.push(event.clone());
        let fold = self
            .transcript
            .absorb_live(event, cx.background_executor().now());
        if let part::Fold::Dirty(from) = fold {
            self.sync(cx);
            let count = self.scroller.read(cx).item_count();
            let _ = self.scroller.update(cx, |state, cx| {
                state.remeasure_items(from.min(count)..count, cx)
            });
        }
        if matches!(&event.kind, EventKind::Commands { .. }) {
            self.refresh_commands();
        }
        if self.visible {
            cx.notify();
        }
    }
}

// One read of a thread's log, in the shape a page step asks for.
#[derive(Clone, Copy)]
struct Log {
    after: Option<u64>,
    before: Option<u64>,
    limit: u32,
    order: Order,
    kind: Option<&'static str>,
}

// One page of a thread's log, oldest first. The page starts at the first event of its oldest turn,
// so the fold a page shows is the fold the whole log shows: a page that starts inside a turn would
// draw that turn's steps loose, and fold them into a group when the page above brought its start.
// shortcut: a turn longer than one bounded read keeps a mid-turn page, and the pages above bring
// the rest of it; upgrade with a turn-aware store read if such a turn is common.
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
            limit: EVENTS_PAGE,
            order: Order::Desc,
            kind: None,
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
                    limit: EVENTS_PAGE_MAX,
                    order: Order::Asc,
                    kind: None,
                },
                cx,
            )
        });
        let mut gap = events_of(gap.await)?;
        // A gap the read could not hold leaves the page as it came: prepending part of the turn
        // would hide the rest of it for good, and the pages above still bring every event.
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
            limit: 1,
            order: Order::Desc,
            kind: Some(kind),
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

// The seq of the newest turn's start above a seq, so a page can begin where the turn it holds part
// of began.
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
            limit: 1,
            order: Order::Desc,
            kind: Some("turn.started"),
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
            limit: Some(log.limit),
            order: Some(log.order),
            kind: log.kind.map(str::to_owned),
            all: false,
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
