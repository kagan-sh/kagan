use kg_domain::{OpError, ThreadId, ThreadStatus};

use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::interaction::{clear_interactions, take_thread_replies};

pub(crate) async fn status(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    status: ThreadStatus,
) -> Result<()> {
    let at = handle.time()?;
    let record = handle.update_thread(id, |thread, cx| {
        if status == ThreadStatus::Error && thread.record.status.live() {
            thread.record.latest_attention_at = at;
        }
        thread.record.status = status;
        thread.record.updated_at = at;
        cx.notify();
        thread.record.clone()
    })?;
    handle.update(|workspace, _| workspace.touch())?;
    let database = handle.database()?;
    database
        .call(move |store| store.set_thread_status(&record.id, record.status, record.updated_at))
        .await?;
    handle.changed()
}

pub(super) async fn settle(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    handle.update_thread(id, |thread, _| thread.busy = false)?;
    drop_questions(handle, id).await?;
    handle.changed()
}

async fn drop_questions(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    handle.update(|workspace, _| take_thread_replies(workspace, id))?;
    clear_interactions(handle, id).await
}

pub(crate) async fn record_start_failure(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    error: OpError,
) -> Result<()> {
    let kinds = vec![kg_domain::EventKind::Failed {
        error: Some(error.to_string()),
    }];
    handle.events(id.clone(), kinds).await?;
    status(handle, id, ThreadStatus::Error).await?;
    Err(error)
}
