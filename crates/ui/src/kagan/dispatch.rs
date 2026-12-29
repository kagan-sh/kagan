use std::sync::Arc;

use gpui::{App, AppContext as _, Task};
use kg_domain::{EnvironmentSpec, Grid, Link, ProjectId, Run};
use kg_domain::{Op, OpError, OpResult, ThreadId};
use kg_ui_shared::client::UiClient;

pub(crate) fn send(op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
    let client = crate::HostClient::global(cx);
    UiClient::dispatch(&client, op, cx)
}

pub(crate) fn send_person_only(
    op: Op,
    action: crate::kagan::PersonAction,
    cx: &mut App,
) -> Task<Result<OpResult, OpError>> {
    crate::HostClient::global(cx).dispatch_person_only(op, action, cx)
}

pub(crate) fn grid(thread: &ThreadId, terminal: Option<u32>, cx: &App) -> Option<Arc<Grid>> {
    let client = crate::HostClient::global(cx);
    UiClient::grid(&client, thread, terminal)
}

pub(crate) fn wake_shown(id: &ThreadId, cx: &mut App) {
    let task = crate::HostClient::global(cx).wake_shown(id, cx);
    cx.background_spawn(async move {
        if let Err(error) = task.await {
            kg_core::log::error(format_args!("{error}"));
        }
    })
    .detach();
}

/// Runs `op` for a control that cannot show the result. A failure goes to stderr, since nothing
/// else would tell the person why the change did not happen.
pub(crate) fn logged(op: Op, cx: &mut App) {
    log_task(send(op, cx), cx);
}

pub(crate) fn logged_person_only(op: Op, action: crate::kagan::PersonAction, cx: &mut App) {
    log_task(send_person_only(op, action, cx), cx);
}

fn log_task(task: Task<Result<OpResult, OpError>>, cx: &mut App) {
    cx.background_spawn(async move {
        if let Err(error) = task.await {
            kg_core::log::error(format_args!("{error}"));
        }
    })
    .detach();
}

pub(crate) fn personal_terminal_run(program: String, title: String) -> Run {
    Run {
        link: Link::Terminal,
        project_id: ProjectId::personal(),
        program,
        title: Some(title),
        environment: EnvironmentSpec::Personal,
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    }
}
