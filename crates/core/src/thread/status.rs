use gpui::Entity;
use kg_domain::{OpError, ThreadStatus};

use crate::Thread;
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::interaction::{clear_interactions, take_thread_replies};

pub(crate) async fn status(
    handle: &WorkspaceHandle,
    thread: &Entity<Thread>,
    status: ThreadStatus,
) -> Result<()> {
    let at = handle.time()?;
    let record = handle.update_entity(thread, |thread, cx| {
        if status == ThreadStatus::Error && thread.record.status.live() {
            thread.record.latest_attention_at = at;
        }
        thread.record.status = status;
        thread.record.updated_at = at;
        cx.notify();
        thread.record.clone()
    });
    handle.update(|workspace, _| workspace.touch())?;
    let database = handle.database()?;
    database
        .call(move |store| store.set_thread_status(&record.id, record.status, record.updated_at))
        .await?;
    handle.changed()
}

pub(super) async fn settle(handle: &WorkspaceHandle, thread: &Entity<Thread>) -> Result<()> {
    handle.update_entity(thread, |thread, _| thread.busy = false);
    drop_questions(handle, thread).await?;
    handle.changed()
}

async fn drop_questions(handle: &WorkspaceHandle, thread: &Entity<Thread>) -> Result<()> {
    let thread_id = handle.read_entity(thread, |thread, _| thread.record.id.clone());
    handle.update(|workspace, _| take_thread_replies(workspace, &thread_id))?;
    clear_interactions(handle, thread).await
}

pub(crate) async fn record_start_failure(
    handle: &WorkspaceHandle,
    thread: &Entity<Thread>,
    error: OpError,
) -> Result<()> {
    let id = handle.read_entity(thread, |thread, _| thread.record.id.clone());
    let kinds = vec![kg_domain::EventKind::Failed {
        error: Some(error.to_string()),
    }];
    handle.events(id, kinds).await?;
    status(handle, thread, ThreadStatus::Error).await?;
    Err(error)
}
