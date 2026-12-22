use gpui::{AsyncApp, WeakEntity};
use kg_domain::{OpResult, ThreadId};
use kg_terminal::Exit;

use crate::Workspace;
use crate::common::closed;
use crate::host::database::Result;
use crate::thread::finish::{ended, exit_end, stopped};

use super::screen::keep_screen;

/// Records how the program ended. It runs in the request loop, after the start that made it, so Active is set first.
pub(crate) async fn exited(
    this: &WeakEntity<Workspace>,
    id: ThreadId,
    exit: Exit,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let reason = this
        .update(cx, |workspace, _| {
            workspace.runs.get_mut(&id).and_then(|run| {
                run.exiting = false;
                run.stopping.take()
            })
        })
        .map_err(closed)?;
    this.update(cx, |workspace, cx| keep_screen(workspace, &id, cx))
        .map_err(closed)?;
    let end = match reason {
        Some(reason) => stopped(reason),
        None => exit_end(Some(exit), None),
    };
    ended(this, id, end, cx).await
}
