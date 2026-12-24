use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::OpError;

use crate::host::database::Result;
use crate::thread::halt;
use crate::workspace::core::Workspace;
use crate::workspace::entity::Thread;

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
    halt::status(this, thread, kg_domain::ThreadStatus::Error, cx).await?;
    Err(error)
}
