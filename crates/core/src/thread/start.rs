use kg_domain::{EnvironmentStatus, Link, OpError, OpResult, ThreadId, ThreadStatus};

use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::conversation::Start;
use super::run_state::Shown;
use super::status::status;
use super::{acp, terminal};

pub(crate) async fn start_program(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    start: Start,
    stops: u64,
) -> Result<()> {
    if handle.link(id)? == Link::Acp {
        return acp::start(handle, id, start, acp::Open::Stored).await;
    }
    terminal::start(handle, id, start, stops).await
}

/// Runs a stopped or recovered thread's program again, in its folder. A resting thread does this when it is shown or sent text.
pub(crate) async fn start_again(handle: &WorkspaceHandle, id: ThreadId) -> Result<OpResult> {
    let record = handle.read_thread(&id, |thread| thread.record.clone())?;
    handle.refuse_removing_project(&record.project_id)?;
    if record.archived_at.is_some() {
        return Err(OpError::Invalid(
            "restore the thread before starting it again".into(),
        ));
    }
    let blocked = program_is_live(handle, &id);
    if blocked {
        return Err(OpError::Invalid("the program is still running".into()));
    }
    let stops = super::halt::stops(handle, &id)?;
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
    if super::halt::stops(handle, &id)? != stops {
        return Err(OpError::Failed(
            "the agent was stopped while starting".into(),
        ));
    }
    status(handle, &id, ThreadStatus::Starting).await?;
    handle.hold(crate::workspace::Hold::Restart).await;
    start_program(handle, &id, Start::Again, stops).await?;
    Ok(OpResult::Thread(
        handle.read_thread(&id, |thread| thread.record.clone())?,
    ))
}

// A recovered thread has the status of a running program and no terminal in this process.
fn program_is_live(handle: &WorkspaceHandle, id: &ThreadId) -> bool {
    let (running, acp, has_shown, status) = handle
        .read(|workspace, _| {
            let shown = workspace.shown(id);
            (
                matches!(shown, Some(Shown::Running(_))),
                workspace.runs.get(id).is_some_and(|run| run.acp.is_some()),
                shown.is_some(),
                workspace.threads.get(id).map(|thread| thread.record.status),
            )
        })
        .unwrap_or((false, false, false, None));
    running || acp || (status.is_some_and(ThreadStatus::running) && has_shown)
}
