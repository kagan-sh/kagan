use kg_core::{PluginRequest, RuntimeTask};
use kg_domain::{OpResult, PluginId};
use serde_json::Value;

use super::tools::{call_tool, instruct, tools};
use super::{HostCx, PluginHostHandle, plugin_commands};
use crate::runtime::blocking;
use crate::{Result, commands, ops};

pub(crate) fn dispatch(
    host: &PluginHostHandle,
    request: PluginRequest,
) -> RuntimeTask<Result<OpResult>> {
    let host = host.clone();
    host.clone().spawn(async move {
        if !wait_started(&host).await {
            return Ok(OpResult::Done);
        }
        match request {
            PluginRequest::Warnings => {
                let warnings = {
                    let state = host.read(&());
                    let tool_notes = state.tool_notes();
                    state
                        .records
                        .keys()
                        .filter_map(|id| {
                            state
                                .outdated
                                .get(id)
                                .map(|reason| format!("plugin {id}: outdated: {reason}"))
                                .or_else(|| {
                                    state
                                        .failure(id)
                                        .or_else(|| tool_notes.get(id).cloned())
                                        .map(|error| format!("plugin {id}: {error}"))
                                })
                        })
                        .collect()
                };
                Ok(OpResult::Warnings(warnings))
            }
            PluginRequest::Commands => Ok(OpResult::PluginCommands(plugin_commands::running(
                &host.read(&()),
            ))),
            PluginRequest::Tools { thread_id } => tools(&host, &thread_id).await,
            PluginRequest::CallTool {
                thread_id,
                name,
                input,
            } => call_tool(&host, &thread_id, &name, input).await,
            PluginRequest::Instruct {
                thread_id,
                project_id,
            } => instruct(&host, &thread_id, &project_id).await,
            PluginRequest::Logs => logs(&host).await,
            PluginRequest::Plugin(op, requester) => ops::run(&host, op, requester).await,
            PluginRequest::Keymap(op) => commands::keymap(&host, op).await,
            PluginRequest::SafeMode(on) => {
                host.update(&mut (), |host, cx: &mut HostCx| {
                    host.set_safe_mode_preference(on, cx);
                });
                Ok(OpResult::Done)
            }
            PluginRequest::SafeModeActive => {
                Ok(OpResult::Setting(Value::Bool(host.read(&()).safe_mode())))
            }
        }
    })
}

async fn wait_started(host: &PluginHostHandle) -> bool {
    let wait = host.update(&mut (), |host, _| host.wait_started());
    if let Some(wait) = wait {
        let _ = wait.await;
    }
    true
}

async fn logs(host: &PluginHostHandle) -> Result<OpResult> {
    let (data_dir, ids) = {
        let state = host.read(&());
        (
            state.data_dir.clone(),
            state.records.keys().cloned().collect::<Vec<PluginId>>(),
        )
    };
    let logs = blocking(host, move || {
        ids.into_iter()
            .map(|id| {
                let counts = crate::log::counts(&data_dir, &id);
                kg_domain::PluginLog { id, counts }
            })
            .collect()
    })
    .await;
    Ok(OpResult::PluginLogs(logs))
}
