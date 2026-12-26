use std::path::PathBuf;

use kg_core::{ConfirmRole, Requester};
use kg_domain::{ApprovalDetail, InteractionOption, OpError, ThreadId};
use serde_json::Value;

use crate::Result;
use crate::index::Origin;
use crate::manifest::Setting;
use crate::runtime::host::PluginHostHandle;

pub(in crate::runtime::ops) async fn approve(
    host: &PluginHostHandle,
    thread_id: Option<&ThreadId>,
    requester: Option<Requester>,
    question: String,
    origin: Option<Origin>,
    lines: Vec<String>,
    verb: &str,
) -> Result<()> {
    let (source, path, caution) = origin.map_or((None, None, None), |origin| {
        (Some(origin.source), origin.path, origin.caution)
    });
    let detail = ApprovalDetail {
        source,
        path,
        powers: lines,
        caution,
        command: None,
    };
    let workspace = host.workspace();
    workspace
        .confirm(
            thread_id,
            requester,
            question,
            Some(detail),
            verb,
            ConfirmRole::Primary,
        )
        .await
}

pub(in crate::runtime::ops) fn options(verb: &str, role: ConfirmRole) -> Vec<InteractionOption> {
    kg_core::Workspace::confirm_options(verb, role)
}

pub(in crate::runtime::ops) fn refuse_in_preview(host: &PluginHostHandle) -> Result<()> {
    let workspace = host.workspace();
    if workspace.read(|workspace, _| workspace.blocks_approvals())? {
        return Err(OpError::Invalid(kg_core::NO_ONE_HERE.into()));
    }
    Ok(())
}

pub(in crate::runtime::ops) async fn choose(
    host: &PluginHostHandle,
    thread_id: Option<&ThreadId>,
    requester: Option<Requester>,
    title: String,
    detail: Option<ApprovalDetail>,
    options: Vec<InteractionOption>,
) -> Result<()> {
    let refusal = format!("declined: {title}");
    let workspace = host.workspace();
    let answer = workspace
        .ask_for_person_detail(thread_id, requester, title, detail, options)
        .await?;
    if answer == InteractionOption::APPROVE {
        Ok(())
    } else {
        Err(OpError::Invalid(refusal))
    }
}

pub(in crate::runtime::ops) async fn approve_folder(
    host: &PluginHostHandle,
    setting: &Setting,
    value: &Value,
    question: String,
    thread_id: Option<ThreadId>,
    requester: Option<Requester>,
) -> Result<Option<PathBuf>> {
    let (Setting::Folder { title }, Some(path)) = (setting, value.as_str()) else {
        return Ok(None);
    };
    let reads = vec![format!("reads {path} ({title})")];
    approve(
        host,
        thread_id.as_ref(),
        requester,
        question,
        None,
        reads,
        "Approve",
    )
    .await?;
    Ok(Some(PathBuf::from(path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_approval_is_refused_without_a_plugin_host() {
        let Some(host) = crate::PluginHost::try_global(&()) else {
            return;
        };
        let _ = refuse_in_preview(&host);
    }
}
