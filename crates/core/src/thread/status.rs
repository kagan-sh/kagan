use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{OpError, ThreadStatus};

use crate::common::closed;
use crate::host::database::Result;
use crate::workspace::time;
use crate::{Thread, Workspace};

use super::interaction::{clear_interactions, take_thread_replies};

pub(crate) async fn status(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    status: ThreadStatus,
    cx: &mut AsyncApp,
) -> Result<()> {
    let at = time(this, cx)?;
    let record = thread.update(cx, |thread, cx| {
        if status == ThreadStatus::Error && thread.record.status.live() {
            thread.record.latest_attention_at = at;
        }
        thread.record.status = status;
        thread.record.updated_at = at;
        cx.notify();
        thread.record.clone()
    });
    this.update(cx, |workspace, _| workspace.touch())
        .map_err(closed)?;
    let database = crate::workspace::database(this, cx)?;
    database
        .call(move |store| store.set_thread_status(&record.id, record.status, record.updated_at))
        .await?;
    crate::workspace::changed(this, cx)
}

pub(super) async fn settle(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    cx: &mut AsyncApp,
) -> Result<()> {
    thread.update(cx, |thread, _| thread.busy = false);
    drop_questions(this, thread, cx).await?;
    crate::workspace::changed(this, cx)
}

async fn drop_questions(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let thread_id = thread.read_with(cx, |thread, _| thread.record.id.clone());
    this.update(cx, |workspace, _| {
        take_thread_replies(workspace, &thread_id)
    })
    .map_err(closed)?;
    clear_interactions(this, thread, cx).await
}

pub(crate) async fn record_start_failure(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    error: OpError,
    cx: &mut AsyncApp,
) -> Result<()> {
    let id = thread.read_with(cx, |thread, _| thread.record.id.clone());
    let kinds = vec![kg_domain::EventKind::Failed {
        error: Some(error.to_string()),
    }];
    Workspace::events(this, id, kinds, cx).await?;
    status(this, thread, ThreadStatus::Error, cx).await?;
    Err(error)
}
