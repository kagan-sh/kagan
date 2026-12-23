use gpui::Entity;
use kg_domain::{EventKind, ThreadId, ThreadStatus, TurnOutcome};

use crate::Thread;
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::run_state::{Run, Shown, StopReason};
use super::status::{settle, status};

pub(crate) async fn stop(handle: &WorkspaceHandle, thread: &Entity<Thread>) -> Result<()> {
    let (thread_id, running, starting, turn_open) = handle.read_entity(thread, |thread, _| {
        (
            thread.record.id.clone(),
            thread.running(),
            thread.record.status == ThreadStatus::Starting,
            thread.turn.open(),
        )
    });
    settle(handle, thread).await?;
    if !running {
        return Ok(());
    }
    if starting {
        handle.update(|workspace, _| {
            workspace.tasks.remove(&thread_id);
            // The program is running even though the thread is not: Stop ends it here too.
            request_stop(workspace, &thread_id);
        })?;
        close_open_turn(handle, thread, &thread_id, turn_open).await?;
        return status(handle, thread, ThreadStatus::Idle).await;
    }
    let ending = handle.update(|workspace, _| request_stop(workspace, &thread_id))?;
    if ending {
        let acp = handle.link(&thread_id)? == kg_domain::Link::Acp;
        if acp {
            let reason = handle
                .update(|workspace, _| {
                    workspace
                        .runs
                        .get_mut(&thread_id)
                        .and_then(|run| run.stopping.take())
                })?
                .unwrap_or(StopReason::Stop);
            // An ACP thread has no watcher to report the end, so the stop records it here.
            crate::thread::finish::ended(handle, thread_id, super::finish::stopped(reason)).await?;
            return Ok(());
        }
        // The program is ending now. Its exit records the stop and sets the thread idle.
        return status(handle, thread, ThreadStatus::Stopping).await;
    }
    close_open_turn(handle, thread, &thread_id, turn_open).await?;
    handle
        .events(thread_id, vec![EventKind::Stopped, EventKind::Idle])
        .await?;
    status(handle, thread, ThreadStatus::Idle).await
}

async fn close_open_turn(
    handle: &WorkspaceHandle,
    thread: &Entity<Thread>,
    id: &kg_domain::ThreadId,
    open: bool,
) -> Result<()> {
    if !open {
        return Ok(());
    }
    let quit = handle.update(|workspace, _| {
        workspace.watch.wake();
        workspace.runs.get(id).and_then(|run| run.stopping) == Some(StopReason::Quit)
    })?;
    let now = handle.runtime()?.now();
    handle.update_entity(thread, |thread, _| {
        thread
            .turn
            .apply(crate::thread::turn_state::Signal::Ended, now)
    });
    if quit {
        return Ok(());
    }
    handle
        .events(
            id.clone(),
            vec![EventKind::TurnEnded {
                outcome: TurnOutcome::Interrupted,
                error: None,
            }],
        )
        .await
}

pub(crate) async fn retire(handle: &WorkspaceHandle, thread: &Entity<Thread>) -> Result<()> {
    stop(handle, thread).await?;
    let id = handle.read_entity(thread, |thread, _| thread.record.id.clone());
    handle.update(|workspace, _| {
        workspace.tasks.remove(&id);
    })
}

pub(crate) fn request_stop(workspace: &mut crate::Workspace, id: &ThreadId) -> bool {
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
