use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{EventKind, ThreadId, ThreadStatus, TurnOutcome};

use crate::common::closed;
use crate::host::database::Result;
use crate::{Thread, Workspace};

use super::run_state::{Run, Shown, StopReason};
use super::status::{settle, status};
use crate::workspace::link;

pub(crate) async fn stop(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let (thread_id, running, starting, turn_open) = thread.read_with(cx, |thread, _| {
        (
            thread.record.id.clone(),
            thread.running(),
            thread.record.status == ThreadStatus::Starting,
            thread.turn.open(),
        )
    });
    settle(this, thread, cx).await?;
    if !running {
        return Ok(());
    }
    if starting {
        this.update(cx, |workspace, _| {
            workspace.tasks.remove(&thread_id);
            // The program is running even though the thread is not: Stop ends it here too.
            request_stop(workspace, &thread_id);
        })
        .map_err(closed)?;
        close_open_turn(this, thread, &thread_id, turn_open, cx).await?;
        return status(this, thread, ThreadStatus::Idle, cx).await;
    }
    let ending = this
        .update(cx, |workspace, _| request_stop(workspace, &thread_id))
        .map_err(closed)?;
    if ending {
        let acp = link(this, &thread_id, cx)? == kg_domain::Link::Acp;
        if acp {
            let reason = this
                .update(cx, |workspace, _| {
                    workspace
                        .runs
                        .get_mut(&thread_id)
                        .and_then(|run| run.stopping.take())
                })
                .map_err(closed)?
                .unwrap_or(StopReason::Stop);
            // An ACP thread has no watcher to report the end, so the stop records it here.
            crate::thread::finish::ended(this, thread_id, super::finish::stopped(reason), cx)
                .await?;
            return Ok(());
        }
        // The program is ending now. Its exit records the stop and sets the thread idle.
        return status(this, thread, ThreadStatus::Stopping, cx).await;
    }
    close_open_turn(this, thread, &thread_id, turn_open, cx).await?;
    Workspace::events(
        this,
        thread_id,
        vec![EventKind::Stopped, EventKind::Idle],
        cx,
    )
    .await?;
    status(this, thread, ThreadStatus::Idle, cx).await
}

async fn close_open_turn(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    id: &kg_domain::ThreadId,
    open: bool,
    cx: &mut AsyncApp,
) -> Result<()> {
    if !open {
        return Ok(());
    }
    let quit = this
        .update(cx, |workspace, _| {
            workspace.watch.wake();
            workspace.runs.get(id).and_then(|run| run.stopping) == Some(StopReason::Quit)
        })
        .map_err(closed)?;
    let now = crate::workspace::runtime(this, cx)?.now();
    thread.update(cx, |thread, _| {
        thread
            .turn
            .apply(crate::thread::turn_state::Signal::Ended, now)
    });
    if quit {
        return Ok(());
    }
    Workspace::events(
        this,
        id.clone(),
        vec![EventKind::TurnEnded {
            outcome: TurnOutcome::Interrupted,
            error: None,
        }],
        cx,
    )
    .await
}

pub(crate) async fn retire(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    cx: &mut AsyncApp,
) -> Result<()> {
    stop(this, thread, cx).await?;
    let id = thread.read_with(cx, |thread, _| thread.record.id.clone());
    this.update(cx, |workspace, _| {
        workspace.tasks.remove(&id);
    })
    .map_err(closed)
}

pub(crate) fn request_stop(workspace: &mut Workspace, id: &ThreadId) -> bool {
    let Some(run) = workspace.runs.get_mut(id) else {
        return false;
    };
    if !release(run) {
        return false;
    }
    run.stopping.get_or_insert(StopReason::Stop);
    true
}

fn release(run: &mut Run) -> bool {
    if run.acp.take().is_some() {
        run.acp_task = None;
        return true;
    }
    let Some(Shown::Running(terminal)) = &run.shown else {
        return false;
    };
    terminal.stop();
    true
}
