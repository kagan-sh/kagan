use std::future::Future;
use std::time::Duration;

use kg_domain::{
    EVENTS_PAGE, EventKind, OpError, OpResult, Order, ThreadId, ThreadStatus, ToolOutcome,
    WaitOutcome,
};

use crate::PluginRequest;
use crate::common::{closed, missing};
use crate::host::database::{Database, Result};
use crate::runtime::RuntimeTask;
use crate::workspace::WorkspaceHandle;
use kg_store::SeqRange;

use super::notify;

const ARM: Duration = Duration::from_secs(2);

pub(crate) fn wait_event(
    handle: &WorkspaceHandle,
    id: ThreadId,
    kind: &str,
    after_seq: Option<u64>,
    timeout_ms: u64,
) -> RuntimeTask<Result<OpResult>> {
    let child = id.clone();
    let task = wait_event_in(handle, id, kind, after_seq, timeout_ms);
    told_by_wait(handle, child, task)
}

pub(crate) fn wait(
    handle: &WorkspaceHandle,
    id: ThreadId,
    timeout_ms: u64,
) -> RuntimeTask<Result<OpResult>> {
    let kind = id.clone();
    let task = wait_in(handle, id, timeout_ms);
    told_by_wait(handle, kind, task)
}

// A wait that returns the child's end already told the parent, so its queued line goes.
fn told_by_wait(
    handle: &WorkspaceHandle,
    child: ThreadId,
    task: RuntimeTask<Result<OpResult>>,
) -> RuntimeTask<Result<OpResult>> {
    let parent = handle
        .read(|workspace, cx| {
            workspace
                .threads
                .get(&child)
                .and_then(|thread| thread.read(cx).record.parent_thread_id.clone())
        })
        .ok()
        .flatten();
    handle.spawn(move |handle| async move {
        let result = task.await;
        if let Some(parent) = parent
            && let Ok(outcome) = &result
            && notify::reports_end(outcome)
        {
            _ = handle.update(|workspace, _| notify::heard(workspace, &parent, &child));
        }
        result
    })
}

fn wait_event_in(
    handle: &WorkspaceHandle,
    id: ThreadId,
    kind: &str,
    after_seq: Option<u64>,
    timeout_ms: u64,
) -> RuntimeTask<Result<OpResult>> {
    let kind = kind.strip_prefix("thread.").unwrap_or(kind);
    let Some(kind) = EventKind::LIVE_TYPES.into_iter().find(|name| *name == kind) else {
        let error = Err(OpError::Invalid(format!(
            "unknown event type {kind}; expected one of {}",
            EventKind::LIVE_TYPES.join(", ")
        )));
        return RuntimeTask::ready(error);
    };
    handle.spawn(move |handle| async move {
        let database = handle.database()?;
        let runtime = handle.runtime()?;
        let (sent, received) = async_channel::unbounded();
        let watched = id.clone();
        // Subscribe before reading the log so no event falls between the two.
        let subscription = handle.subscribe(move |event| {
            if let crate::WorkspaceEvent::Event { event, .. } = event
                && event.thread_id == watched
            {
                // The waiter is gone or stopped listening.
                let _ = sent.try_send(event.as_ref().clone());
            }
        })?;
        let _subscription = subscription;
        let lookup = id.clone();
        let logged = database
            .call(move |store| {
                if store.thread(&lookup)?.is_none() {
                    return Err(kg_store::Error::NotFound {
                        what: "thread",
                        id: lookup.to_string(),
                    });
                }
                store.events(
                    &lookup,
                    SeqRange {
                        after: after_seq,
                        ..SeqRange::ALL
                    },
                    None,
                    Order::Asc,
                    None,
                )
            })
            .await?;
        let mut after = after_seq;
        for event in logged {
            after = Some(event.seq);
            if event.kind.type_name() == kind {
                return Ok(OpResult::Event(Some(event)));
            }
        }
        let deadline = runtime.timer(Duration::from_millis(timeout_ms));
        futures::pin_mut!(deadline);
        loop {
            let next = received.recv();
            futures::pin_mut!(next);
            let event = match futures::future::select(deadline.as_mut(), next).await {
                futures::future::Either::Left(_) => return Ok(OpResult::Event(None)),
                futures::future::Either::Right((event, _)) => event.map_err(closed)?,
            };
            if after.is_some_and(|after| event.seq <= after) {
                continue;
            }
            if event.kind.type_name() == kind {
                return Ok(OpResult::Event(Some(event)));
            }
            if event.kind == EventKind::Deleted {
                return Err(missing("thread", &id));
            }
        }
    })
}

fn wait_in(
    handle: &WorkspaceHandle,
    id: ThreadId,
    timeout_ms: u64,
) -> RuntimeTask<Result<OpResult>> {
    let Ok(entity) = handle.thread(&id) else {
        return RuntimeTask::ready(Err(missing("thread", &id)));
    };
    let Ok(runtime) = handle.runtime() else {
        return RuntimeTask::ready(Err(closed("workspace closed")));
    };
    let (events_tx, events_rx) = async_channel::unbounded();
    let watched = id.clone();
    let Ok(events) = handle.subscribe(move |event| {
        if let crate::WorkspaceEvent::Event { event, .. } = event
            && event.thread_id == watched
        {
            let _ = events_tx.try_send(event.kind.clone());
        }
    }) else {
        return RuntimeTask::ready(Err(closed("workspace closed")));
    };
    let (wake_tx, wake_rx) = async_channel::unbounded();
    let mut saw_busy = false;
    let mut saw_end = false;
    let busy_watch = handle.observe_thread(&entity, move |thread| {
        // A stop while starting writes no event. An end logged before subscribe still changes the row.
        if let Some(reason) = ended(thread.record.status) {
            if !saw_end {
                saw_end = true;
                let _ = wake_tx.try_send(Wake::Ended(reason));
            }
        } else if thread.busy && !saw_busy {
            saw_busy = true;
            let _ = wake_tx.try_send(Wake::Busy);
        }
    });
    let thread = entity.downgrade();
    handle.spawn(move |handle| async move {
        let _events = events;
        let _busy_watch = busy_watch;
        let (status, busy) =
            handle.read_weak(&thread, |thread, _| (thread.record.status, thread.busy))?;
        if let Some(reason) = ended(status) {
            return Ok(OpResult::Wait(reason));
        }
        let mut arming = !busy;
        let deadline = runtime.timer(Duration::from_millis(timeout_ms));
        let arm = runtime.timer(ARM);
        futures::pin_mut!(deadline, arm);
        loop {
            let hit = if arming {
                armed(&mut deadline, &mut arm, &events_rx, &wake_rx).await
            } else {
                quiet(&mut deadline, &events_rx, &wake_rx).await
            };
            match hit {
                Hit::Timeout => {
                    let status = handle.read_weak(&thread, |thread, _| thread.record.status)?;
                    let reason = ended(status).unwrap_or(WaitOutcome::Timeout);
                    return Ok(OpResult::Wait(reason));
                }
                Hit::Armed => {
                    let (status, still) = handle
                        .read_weak(&thread, |thread, _| (thread.record.status, thread.busy))?;
                    if let Some(reason) = ended(status) {
                        return Ok(OpResult::Wait(reason));
                    }
                    if still {
                        arming = false;
                        continue;
                    }
                    return Ok(OpResult::Wait(WaitOutcome::NotBusy));
                }
                Hit::Ended(reason) => return Ok(OpResult::Wait(reason)),
                Hit::Busy => arming = false,
                Hit::Event(kind) => {
                    if let Some(reason) = settle(&kind) {
                        return Ok(OpResult::Wait(reason));
                    }
                    if *kind == EventKind::Deleted {
                        return Err(missing("thread", &id));
                    }
                }
                Hit::Closed => return Err(closed(async_channel::RecvError)),
            }
        }
    })
}

enum Wake {
    Busy,
    Ended(WaitOutcome),
}

enum Hit {
    Event(Box<EventKind>),
    Busy,
    Ended(WaitOutcome),
    Timeout,
    Armed,
    Closed,
}

async fn armed(
    deadline: &mut (impl Future<Output = ()> + Unpin),
    arm: &mut (impl Future<Output = ()> + Unpin),
    events: &async_channel::Receiver<EventKind>,
    wake: &async_channel::Receiver<Wake>,
) -> Hit {
    let event = events.recv();
    let pulse = wake.recv();
    futures::pin_mut!(event, pulse);
    let incoming = futures::future::select(event, pulse);
    let timers = futures::future::select(deadline, arm);
    match futures::future::select(incoming, timers).await {
        futures::future::Either::Left((incoming, _)) => match incoming {
            futures::future::Either::Left((result, _)) => from_event(result),
            futures::future::Either::Right((result, _)) => from_wake(&result),
        },
        futures::future::Either::Right((timers, _)) => match timers {
            futures::future::Either::Left(_) => Hit::Timeout,
            futures::future::Either::Right(_) => Hit::Armed,
        },
    }
}

async fn quiet(
    deadline: &mut (impl Future<Output = ()> + Unpin),
    events: &async_channel::Receiver<EventKind>,
    wake: &async_channel::Receiver<Wake>,
) -> Hit {
    let event = events.recv();
    let pulse = wake.recv();
    futures::pin_mut!(event, pulse);
    let incoming = futures::future::select(event, pulse);
    match futures::future::select(incoming, deadline).await {
        futures::future::Either::Left((incoming, _)) => match incoming {
            futures::future::Either::Left((result, _)) => from_event(result),
            futures::future::Either::Right((result, _)) => from_wake(&result),
        },
        futures::future::Either::Right(_) => Hit::Timeout,
    }
}

fn from_event(result: std::result::Result<EventKind, async_channel::RecvError>) -> Hit {
    match result {
        Ok(kind) => Hit::Event(Box::new(kind)),
        Err(_) => Hit::Closed,
    }
}

fn from_wake(result: &std::result::Result<Wake, async_channel::RecvError>) -> Hit {
    match result {
        Ok(Wake::Busy) => Hit::Busy,
        Ok(Wake::Ended(reason)) => Hit::Ended(*reason),
        Err(_) => Hit::Closed,
    }
}

fn ended(status: ThreadStatus) -> Option<WaitOutcome> {
    match status {
        ThreadStatus::Idle => Some(WaitOutcome::Exited),
        ThreadStatus::Error => Some(WaitOutcome::Failed),
        ThreadStatus::Pending
        | ThreadStatus::Starting
        | ThreadStatus::Active
        | ThreadStatus::Stopping => None,
    }
}

fn settle(kind: &EventKind) -> Option<WaitOutcome> {
    match kind {
        EventKind::Waiting => Some(WaitOutcome::Waiting),
        EventKind::Stopped | EventKind::Idle => Some(WaitOutcome::Exited),
        EventKind::Exited { code, signal } if signal.is_none() && code.unwrap_or(0) == 0 => {
            Some(WaitOutcome::Exited)
        }
        EventKind::Failed { .. } | EventKind::Exited { .. } => Some(WaitOutcome::Failed),
        _ => None,
    }
}

pub(super) async fn call_tool(
    handle: &WorkspaceHandle,
    id: ThreadId,
    name: String,
    input: serde_json::Value,
) -> Result<OpResult> {
    let entity = handle.thread(&id)?;
    let tool = crate::common::id("tool");
    record(
        handle,
        &id,
        EventKind::ToolStarted {
            id: tool.clone(),
            name: name.clone(),
        },
    )
    .await;
    let result = if name == crate::skill::SKILL_LOAD {
        let entity = entity.clone();
        handle
            .run(move |this, cx| async move {
                let mut cx = cx;
                crate::skill::load(&this, &entity, &input, &mut cx).await
            })
            .await
    } else {
        handle
            .forward(PluginRequest::CallTool {
                thread_id: id.clone(),
                name,
                input,
            })
            .await
    };
    let status = match &result {
        Ok(OpResult::ToolReply {
            is_error: false, ..
        }) => ToolOutcome::Ok,
        _ => ToolOutcome::Error,
    };
    record(handle, &id, EventKind::ToolEnded { id: tool, status }).await;
    result
}

async fn record(handle: &WorkspaceHandle, id: &ThreadId, kind: EventKind) {
    if let Err(error) = handle.events(id.clone(), vec![kind]).await {
        crate::log::error(format_args!("could not record a tool event: {error}"));
    }
}

pub(super) fn get(handle: &WorkspaceHandle, id: &ThreadId) -> Result<OpResult> {
    let thread = handle.thread(id)?;
    Ok(OpResult::Thread(
        handle.read_entity(&thread, |thread, _| thread.record.clone()),
    ))
}

pub(super) async fn list(
    database: Database,
    project_id: Option<kg_domain::ProjectId>,
    archived: Option<bool>,
    limit: Option<u32>,
    before: Option<kg_domain::Timestamp>,
) -> Result<OpResult> {
    database
        .call(move |store| {
            Ok(OpResult::Threads(store.threads(
                project_id.as_ref(),
                archived,
                limit,
                before,
            )?))
        })
        .await
}

pub(super) async fn metadata(
    handle: &WorkspaceHandle,
    database: Database,
    id: ThreadId,
    plugin_id: kg_domain::PluginId,
) -> Result<OpResult> {
    handle.thread(&id)?;
    database
        .call(move |store| {
            Ok(OpResult::Metadata(
                store.thread_metadata(&id, &plugin_id)?.unwrap_or_default(),
            ))
        })
        .await
}

// How much of a thread's log to read.
pub(super) struct Log {
    pub(super) after_seq: Option<u64>,
    pub(super) before_seq: Option<u64>,
    pub(super) limit: Option<u32>,
    pub(super) order: Option<Order>,
    pub(super) kind: Option<String>,
    pub(super) all: bool,
}

pub(super) async fn events(
    handle: &WorkspaceHandle,
    database: Database,
    id: ThreadId,
    log: Log,
) -> Result<OpResult> {
    handle.thread(&id)?;
    let Log {
        after_seq,
        before_seq,
        limit,
        order,
        kind,
        all,
    } = log;
    let order = order.unwrap_or(Order::Asc);
    // One read is one page; only a caller that asks for the whole log says `all`.
    let limit = (!all).then(|| limit.unwrap_or(EVENTS_PAGE));
    // `wait-event` takes the same names, so both accept a `thread.` prefix.
    let kind = kind.map(|kind| kind.strip_prefix("thread.").unwrap_or(&kind).to_owned());
    let seq = SeqRange {
        after: after_seq,
        before: before_seq,
    };
    let events = database
        .call(move |store| store.events(&id, seq, limit, order, kind.as_deref()))
        .await?;
    Ok(OpResult::Events(events))
}

pub(super) async fn interactions(
    handle: &WorkspaceHandle,
    database: Database,
    id: ThreadId,
) -> Result<OpResult> {
    handle.thread(&id)?;
    database
        .call(move |store| Ok(OpResult::Interactions(store.pending_interactions(&id)?)))
        .await
}
