use gpui::Entity;
use kg_domain::{EnvironmentStatus, Link, OpError, OpResult, ThreadId, ThreadStatus};

use crate::Thread;
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::conversation::Start;
use super::run_state::Shown;
use super::status::status;
use super::{acp, terminal};

pub(crate) async fn start_program(
    handle: &WorkspaceHandle,
    thread: &Entity<Thread>,
    start: Start,
) -> Result<()> {
    let id = handle.read_entity(thread, |thread, _| thread.record.id.clone());
    if handle.link(&id)? == Link::Acp {
        return acp::start(handle, thread, start, acp::Open::Stored).await;
    }
    terminal::start(handle, thread, start).await
}

/// Runs a stopped or recovered thread's program again, in the folder it had.
/// Opening the app calls this for a thread the last process left running.
pub(crate) async fn start_again(handle: &WorkspaceHandle, id: ThreadId) -> Result<OpResult> {
    let thread = handle.thread(&id)?;
    let record = handle.read_entity(&thread, |thread, _| thread.record.clone());
    if record.archived_at.is_some() {
        return Err(OpError::Invalid(
            "restore the thread before starting it again".into(),
        ));
    }
    let blocked = program_is_live(handle, &id);
    if blocked {
        return Err(OpError::Invalid("the program is still running".into()));
    }
    let database = handle.database()?;
    let folder = record.environment_id.clone();
    let ready = match folder {
        Some(folder) => database
            .call(move |store| store.environment(&folder))
            .await?
            .is_some_and(|environment| environment.status == EnvironmentStatus::Ready),
        None => false,
    };
    if !ready {
        return Err(OpError::Invalid(
            "its folder is not ready; restore it with kg environment restore first".into(),
        ));
    }
    status(handle, &thread, ThreadStatus::Starting).await?;
    start_program(handle, &thread, Start::Again).await?;
    Ok(OpResult::Thread(
        handle.read_entity(&thread, |thread, _| thread.record.clone()),
    ))
}

// A recovered thread has the status of a running program and no terminal in this process.
fn program_is_live(handle: &WorkspaceHandle, id: &ThreadId) -> bool {
    let (running, acp, has_shown, status) = handle
        .read(|workspace, cx| {
            let shown = workspace.shown(id);
            (
                matches!(shown, Some(Shown::Running(_))),
                workspace.runs.get(id).is_some_and(|run| run.acp.is_some()),
                shown.is_some(),
                workspace
                    .threads
                    .get(id)
                    .map(|thread| thread.read(cx).record.status),
            )
        })
        .unwrap_or((false, false, false, None));
    running || acp || (status.is_some_and(ThreadStatus::running) && has_shown)
}
