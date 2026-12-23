use kg_domain::{OpResult, ThreadId};
use kg_terminal::Exit;

use crate::host::database::Result;
use crate::thread::finish::{ended, exit_end, stopped};
use crate::workspace::WorkspaceHandle;

use super::screen::keep_screen;

/// Records how the program ended. It runs in the request loop, after the start that made it, so Active is set first.
pub(crate) async fn exited(handle: &WorkspaceHandle, id: ThreadId, exit: Exit) -> Result<OpResult> {
    let reason = handle.update(|workspace, _| {
        workspace.runs.get_mut(&id).and_then(|run| {
            run.exiting = false;
            run.stopping.take()
        })
    })?;
    handle.update_cx(|workspace, cx| keep_screen(workspace, &id, cx))?;
    let end = match reason {
        Some(reason) => stopped(reason),
        None => exit_end(Some(exit), None),
    };
    ended(handle, id, end).await
}
