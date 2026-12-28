use kg_domain::{EventKind, ThreadId, ThreadStatus, TurnOutcome};

use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::run_state::{Run, Shown, StopReason};
use super::status::{settle, status};

pub(crate) async fn stop(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    handle.update(|workspace, _| workspace.run_mut(id).stops += 1)?;
    end(handle, id).await
}

pub(super) fn stops(handle: &WorkspaceHandle, id: &ThreadId) -> Result<u64> {
    handle.update(|workspace, _| workspace.run_mut(id).stops)
}

pub(super) async fn end(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    let (running, starting, turn_open) = handle.read_thread(id, |thread| {
        (
            thread.running(),
            thread.record.status == ThreadStatus::Starting,
            thread.turn.open(),
        )
    })?;
    settle(handle, id).await?;
    if !running {
        return Ok(());
    }
    if starting {
        handle.update(|workspace, _| {
            // The program is running even though the thread is not: Stop ends it here too.
            request_stop(workspace, id);
        })?;
        flush_acp(handle, id).await;
        close_open_turn(handle, id, turn_open).await?;
        return status(handle, id, ThreadStatus::Idle).await;
    }
    let ending = handle.update(|workspace, _| request_stop(workspace, id))?;
    if ending {
        let acp = handle.link(id)? == kg_domain::Link::Acp;
        if acp {
            let reason = handle
                .update(|workspace, _| {
                    workspace
                        .runs
                        .get_mut(id)
                        .and_then(|run| run.stopping.take())
                })?
                .unwrap_or(StopReason::Stop);
            flush_acp(handle, id).await;
            // An ACP thread has no watcher to report the end, so the stop records it here.
            crate::thread::finish::ended(handle, id.clone(), super::finish::stopped(reason))
                .await?;
            return Ok(());
        }
        // The program is ending now. Its exit records the stop and sets the thread idle.
        return status(handle, id, ThreadStatus::Stopping).await;
    }
    close_open_turn(handle, id, turn_open).await?;
    handle
        .events(id.clone(), vec![EventKind::Stopped, EventKind::Idle])
        .await?;
    status(handle, id, ThreadStatus::Idle).await
}

async fn close_open_turn(handle: &WorkspaceHandle, id: &ThreadId, open: bool) -> Result<()> {
    if !open {
        return Ok(());
    }
    let quit = handle.update(|workspace, _| {
        workspace.watch.wake();
        workspace.runs.get(id).and_then(|run| run.stopping) == Some(StopReason::Quit)
    })?;
    let now = handle.runtime()?.now();
    handle.update_thread(id, |thread| {
        thread
            .turn
            .apply(crate::thread::turn_state::Signal::Ended, now)
    })?;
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

pub(crate) async fn retire(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    stop(handle, id).await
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

pub(crate) async fn flush_acp(handle: &WorkspaceHandle, id: &ThreadId) {
    let status = handle.update(|workspace, _| {
        workspace
            .runs
            .get(id)
            .and_then(|run| run.chunk_status.clone())
    });
    if let Ok(Some(status)) = status {
        status.settled().await;
    }
    let _ = handle.update(|workspace, _| {
        if let Some(run) = workspace.runs.get_mut(id) {
            run.acp_task = None;
            run.chunk_status = None;
        }
    });
}

fn release(run: &mut Run) -> bool {
    if run.acp.take().is_some() {
        return true;
    }
    let Some(Shown::Running(terminal)) = &run.shown else {
        return false;
    };
    terminal.stop();
    true
}
