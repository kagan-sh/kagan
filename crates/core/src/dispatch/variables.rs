use gpui::{AsyncApp, WeakEntity};
use kg_domain::{EnvOp, OpResult};

use crate::host::database::Result;
use crate::host::variables::{apply, env_approval_question, scope_of};
use crate::workspace::clock::{closed, database};
use crate::workspace::core::Workspace;

pub(crate) async fn run(
    this: &WeakEntity<Workspace>,
    op: EnvOp,
    requester: Option<crate::workspace::waiting::Requester>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let data_dir = this
        .update(cx, |workspace, _| workspace.data_dir.clone())
        .map_err(closed)?;
    if let Some(id) = scope_of(&op) {
        database(this, cx)?.project(id).await?;
    }
    if requester.is_some()
        && let Some((thread_id, question)) = env_approval_question(&op)
    {
        crate::workspace::questions::approve(thread_id, requester, question, "Allow", cx).await?;
    }
    let writes = !matches!(op, EnvOp::List { .. });
    let runtime = crate::workspace::clock::runtime(this, cx)?;
    let listed = runtime.spawn_blocking(move || apply(&data_dir, op)).await?;
    if writes {
        crate::workspace::clock::changed(this, cx)?;
    }
    Ok(listed)
}
