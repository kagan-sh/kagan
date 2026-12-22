use gpui::{App, AsyncApp, Entity, Task};
use kg_core::PluginRequest;
use kg_domain::{OpResult, PluginId, PluginLog};
use serde_json::Value;

use super::tools::{call_tool, tools};
use super::{PluginHost, PluginHostGlobal, instruct, plugin_commands};
use crate::runtime::blocking;
use crate::{Result, commands, ops};

pub(crate) fn dispatch(request: PluginRequest, cx: &mut App) -> Task<Result<OpResult>> {
    let host = cx.global::<PluginHostGlobal>().0.clone();
    match request {
        PluginRequest::Warnings => after_boot(&host, cx, async move |host, cx| {
            Ok(OpResult::Warnings(host.read_with(cx, |host, _| {
                let tool_notes = host.tool_notes();
                host.records
                    .keys()
                    .filter_map(|id| {
                        host.outdated
                            .get(id)
                            .map(|reason| format!("plugin {id}: outdated: {reason}"))
                            .or_else(|| {
                                host.failure(id)
                                    .or_else(|| tool_notes.get(id).cloned())
                                    .map(|error| format!("plugin {id}: {error}"))
                            })
                    })
                    .collect()
            })))
        }),
        PluginRequest::Commands => after_boot(&host, cx, async move |host, cx| {
            Ok(OpResult::PluginCommands(
                host.read_with(cx, |host, _| plugin_commands::running(host)),
            ))
        }),
        PluginRequest::Tools { thread_id } => after_boot(&host, cx, async move |host, cx| {
            tools(&host, &thread_id, cx).await
        }),
        PluginRequest::CallTool {
            thread_id,
            name,
            input,
        } => after_boot(&host, cx, async move |host, cx| {
            call_tool(&host, &thread_id, &name, input, cx).await
        }),
        PluginRequest::Instruct {
            thread_id,
            project_id,
        } => after_boot(&host, cx, async move |host, cx| {
            instruct(&host, &thread_id, &project_id, cx).await
        }),
        PluginRequest::Logs => after_boot(&host, cx, async move |host, cx| logs(&host, cx).await),
        PluginRequest::Plugin(op, requester) => after_boot(&host, cx, async move |host, cx| {
            ops::run(&host, op, requester, cx).await
        }),
        PluginRequest::Keymap(op) => after_boot(&host, cx, async move |host, cx| {
            commands::keymap(&host, op, cx).await
        }),
        PluginRequest::SafeMode(on) => after_boot(&host, cx, async move |host, cx| {
            host.update(cx, |host, cx| host.set_safe_mode_preference(on, cx));
            Ok(OpResult::Done)
        }),
        PluginRequest::SafeModeActive => after_boot(&host, cx, async move |host, cx| {
            Ok(OpResult::Setting(Value::Bool(
                host.read_with(cx, |host, _| host.safe_mode()),
            )))
        }),
    }
}

fn after_boot(
    host: &Entity<PluginHost>,
    cx: &mut App,
    run: impl AsyncFnOnce(Entity<PluginHost>, &mut AsyncApp) -> Result<OpResult> + 'static,
) -> Task<Result<OpResult>> {
    let host = host.clone();
    let wait = host.update(cx, |host, _| host.wait_started());
    cx.spawn(async move |cx| {
        if let Some(wait) = wait {
            let _ = wait.await;
        }
        run(host, cx).await
    })
}

async fn logs(host: &Entity<PluginHost>, cx: &mut AsyncApp) -> Result<OpResult> {
    let (data_dir, ids) = host.read_with(cx, |host, _| {
        (
            host.data_dir.clone(),
            host.records.keys().cloned().collect::<Vec<PluginId>>(),
        )
    });
    let logs = blocking(cx, move || {
        ids.into_iter()
            .map(|id| {
                let counts = crate::log::counts(&data_dir, &id);
                PluginLog { id, counts }
            })
            .collect()
    })
    .await;
    Ok(OpResult::PluginLogs(logs))
}
