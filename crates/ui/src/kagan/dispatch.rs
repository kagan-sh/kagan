use std::sync::Arc;

use gpui::{App, AppContext as _, Task};
use kg_core::Grid;
use kg_domain::{Op, OpError, OpResult, ThreadId};

pub(crate) fn send(op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
    crate::HostClient::global(cx).dispatch(op, cx)
}

pub(crate) fn grid(thread: &ThreadId, terminal: Option<u32>, cx: &App) -> Option<Arc<Grid>> {
    crate::HostClient::global(cx).grid(thread, terminal, cx)
}

/// Runs `op` for a control that cannot show the result. A failure goes to stderr, since nothing
/// else would tell the person why the change did not happen.
pub(crate) fn logged(op: Op, cx: &mut App) {
    let task = send(op, cx);
    cx.background_spawn(async move {
        if let Err(error) = task.await {
            kg_core::log::error(format_args!("{error}"));
        }
    })
    .detach();
}
