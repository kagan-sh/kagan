//! What an agent's reply end does: the turn's state, its questions, and the message that waited.

use gpui_kit::{AsyncApp, WeakEntity};
use kg_domain::{ThreadId, ThreadStatus, TurnOutcome};

use crate::Workspace;
use crate::host::database::Result;
use crate::thread::queue;
use crate::thread::terminal::waiting;
use crate::thread::turn_state::Signal;
use crate::workspace::closed;

pub(super) async fn turn_done(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    outcome: TurnOutcome,
    error: Option<String>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let thread = crate::thread::thread(this, id, cx)?;
    // A response that arrives after Stop or the end must not write a turn or a wait on a stopped
    // thread.
    if thread.read_with(cx, |thread, _| thread.record.status) != ThreadStatus::Active {
        return Ok(());
    }
    let now = cx.background_executor().now();
    thread.update(cx, |thread, cx| {
        thread.turn.apply(Signal::PromptDone, now);
        thread.busy = thread.turn.open();
        cx.notify();
    });
    // The turn is closed, and the front row stays put until it goes, so a send that lands now waits
    // behind it instead of opening the next turn first.
    queue::begin_drain(this, id, cx);
    // A question the agent asked and left behind is about a turn that is over: the card goes.
    let ended = withdraw_questions(this, id, cx).await;
    let ended = match ended {
        Ok(()) => waiting(this, id.clone(), Some((outcome, error)), cx).await,
        Err(error) => Err(error),
    };
    // The turn is over, so the oldest message written during it goes now, once.
    queue::drain(this, id, cx).await;
    ended
}

pub(super) async fn withdraw_questions(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<()> {
    let raised = this
        .update(cx, |workspace, _| {
            let open: std::collections::BTreeSet<_> = workspace.pending.keys().cloned().collect();
            workspace
                .runs
                .get_mut(id)
                .and_then(|run| run.acp.as_mut())
                .map(|acp| std::mem::take(&mut acp.raised))
                .unwrap_or_default()
                .into_iter()
                .filter(|raised| open.contains(&raised.id))
                .collect::<Vec<_>>()
        })
        .map_err(closed)?;
    for raised in raised {
        crate::thread::withdraw(this, raised, cx).await?;
    }
    Ok(())
}
