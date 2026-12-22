use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{EnvironmentStatus, Link, OpError, OpResult, ThreadId, ThreadStatus};

use crate::common::closed;
use crate::host::database::Result;
use crate::workspace::link;
use crate::{Thread, Workspace};

use super::conversation::Start;
use super::run_state::Shown;
use super::status::status;
use super::{acp, terminal};

pub(crate) async fn start_program(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    start: Start,
    cx: &mut AsyncApp,
) -> Result<()> {
    let id = thread.read_with(cx, |thread, _| thread.record.id.clone());
    if link(this, &id, cx)? == Link::Acp {
        return acp::start(this, thread, start, acp::Open::Stored, cx).await;
    }
    terminal::start(this, thread, start, cx).await
}

/// Runs a stopped or recovered thread's program again, in the folder it had.
/// Opening the app calls this for a thread the last process left running.
pub(crate) async fn start_again(
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let thread = crate::workspace::thread(this, &id, cx)?;
    let record = thread.read_with(cx, |thread, _| thread.record.clone());
    if record.archived_at.is_some() {
        return Err(OpError::Invalid(
            "restore the thread before starting it again".into(),
        ));
    }
    let blocked = this
        .update(cx, |workspace, cx| program_is_live(workspace, &id, cx))
        .map_err(closed)?;
    if blocked {
        return Err(OpError::Invalid("the program is still running".into()));
    }
    let database = crate::workspace::database(this, cx)?;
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
    status(this, &thread, ThreadStatus::Starting, cx).await?;
    start_program(this, &thread, Start::Again, cx).await?;
    Ok(OpResult::Thread(
        thread.read_with(cx, |thread, _| thread.record.clone()),
    ))
}

// A recovered thread has the status of a running program and no terminal in this process.
fn program_is_live(workspace: &Workspace, id: &ThreadId, cx: &gpui::App) -> bool {
    let shown = workspace.shown(id);
    if matches!(shown, Some(Shown::Running(_))) {
        return true;
    }
    if workspace.runs.get(id).is_some_and(|run| run.acp.is_some()) {
        return true;
    }
    let status = workspace
        .threads
        .get(id)
        .map(|thread| thread.read(cx).record.status);
    status.is_some_and(ThreadStatus::running) && shown.is_some()
}
