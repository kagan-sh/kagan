//! Reading the child outcomes a parent thread's children recorded.

use std::time::Duration;

use gpui_kit::{App, Entity, Task};
use kg_domain::{ChildOutcome, OpResult, ThreadId};

use crate::host::database::Result;
use crate::workspace::missing;
use crate::{Workspace, WorkspaceEvent};

/// How long a wait keeps collecting after one outcome lands, so children that finish together are
/// read in one call.
const SETTLE: Duration = Duration::from_secs(2);

/// Reads and clears the thread's outcomes, or with `wait_ms` blocks up to that long for the first
/// one. One call covers every child, so a parent never polls.
pub(crate) fn read(
    workspace: &Entity<Workspace>,
    id: ThreadId,
    wait_ms: Option<u64>,
    cx: &mut App,
) -> Task<Result<OpResult>> {
    if !workspace.read(cx).threads.contains_key(&id) {
        return Task::ready(Err(missing("thread", &id)));
    }
    let (sent, received) = async_channel::unbounded();
    let watched = id.clone();
    // Subscribe before the first take so nothing lands between the read and the wait.
    let subscription = cx.subscribe(workspace, move |_, event, _| {
        if let WorkspaceEvent::Inbox(parent) = event
            && *parent == watched
        {
            let _ = sent.try_send(());
        }
    });
    let workspace = workspace.clone();
    cx.spawn(async move |cx| {
        let _subscription = subscription;
        let Some(wait_ms) = wait_ms else {
            return Ok(OpResult::Outcomes(take(&workspace, &id, cx)));
        };
        let end = cx.background_executor().now() + Duration::from_millis(wait_ms);
        if !waiting(&workspace, &id, cx) && !woke(&received, end, cx).await {
            return Ok(OpResult::Outcomes(Vec::new()));
        }
        // Collect until the children have been quiet for the settle window, or the time is up.
        loop {
            let now = cx.background_executor().now();
            let wait = SETTLE.min(end.saturating_duration_since(now));
            if wait.is_zero() || !woke_briefly(&received, wait, cx).await {
                break;
            }
        }
        Ok(OpResult::Outcomes(take(&workspace, &id, cx)))
    })
}

/// Waits for a report, or for the end of the wait. False when the end came first.
async fn woke(
    received: &async_channel::Receiver<()>,
    end: std::time::Instant,
    cx: &mut gpui_kit::AsyncApp,
) -> bool {
    let now = cx.background_executor().now();
    let wait = end.saturating_duration_since(now);
    woke_briefly(received, wait, cx).await
}

/// Waits for a report or for `wait`, whichever comes first.
async fn woke_briefly(
    received: &async_channel::Receiver<()>,
    wait: Duration,
    cx: &mut gpui_kit::AsyncApp,
) -> bool {
    let timer = cx.background_executor().timer(wait);
    let next = received.recv();
    futures::pin_mut!(timer, next);
    matches!(
        futures::future::select(timer, next).await,
        futures::future::Either::Right((Ok(()), _))
    )
}

fn take(
    workspace: &Entity<Workspace>,
    id: &ThreadId,
    cx: &mut gpui_kit::AsyncApp,
) -> Vec<ChildOutcome> {
    workspace.update(cx, |workspace, _| {
        workspace.inboxes.remove(id).unwrap_or_default()
    })
}

fn waiting(workspace: &Entity<Workspace>, id: &ThreadId, cx: &mut gpui_kit::AsyncApp) -> bool {
    workspace.update(cx, |workspace, _| {
        workspace
            .inboxes
            .get(id)
            .is_some_and(|outcomes| !outcomes.is_empty())
    })
}
