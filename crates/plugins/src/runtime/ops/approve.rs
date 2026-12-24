use std::path::PathBuf;

use gpui::AsyncApp;
use kg_core::{ConfirmRole, Requester, Workspace};
use kg_domain::{ApprovalDetail, InteractionOption, OpError, ThreadId};
use serde_json::Value;

use crate::Result;
use crate::index::Origin;
use crate::manifest::Setting;

pub(in crate::runtime::ops) async fn approve(
    thread_id: Option<&ThreadId>,
    requester: Option<Requester>,
    question: String,
    origin: Option<Origin>,
    lines: Vec<String>,
    verb: &str,
    cx: &mut AsyncApp,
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
    let workspace = cx
        .update(|cx| crate::runtime::workspace(cx))
        .ok_or_else(|| OpError::Failed("the plugin host is unavailable".into()))?;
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
    Workspace::confirm_options(verb, role)
}

pub(in crate::runtime::ops) fn refuse_in_preview(cx: &mut AsyncApp) -> Result<()> {
    let workspace = cx
        .update(|cx| crate::runtime::workspace(cx))
        .ok_or_else(|| OpError::Failed("the plugin host is unavailable".into()))?;
    if workspace.read(|workspace, _| workspace.blocks_approvals())? {
        return Err(OpError::Invalid(kg_core::NO_ONE_HERE.into()));
    }
    Ok(())
}

pub(in crate::runtime::ops) async fn choose(
    thread_id: Option<&ThreadId>,
    requester: Option<Requester>,
    title: String,
    detail: Option<ApprovalDetail>,
    options: Vec<InteractionOption>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let refusal = format!("declined: {title}");
    let workspace = cx
        .update(|cx| crate::runtime::workspace(cx))
        .ok_or_else(|| OpError::Failed("the plugin host is unavailable".into()))?;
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
    setting: &Setting,
    value: &Value,
    question: String,
    thread_id: Option<ThreadId>,
    requester: Option<Requester>,
    cx: &mut AsyncApp,
) -> Result<Option<PathBuf>> {
    let (Setting::Folder { title }, Some(path)) = (setting, value.as_str()) else {
        return Ok(None);
    };
    let reads = vec![format!("reads {path} ({title})")];
    approve(
        thread_id.as_ref(),
        requester,
        question,
        None,
        reads,
        "Approve",
        cx,
    )
    .await?;
    Ok(Some(PathBuf::from(path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn an_approval_is_refused_without_a_plugin_host(cx: &mut gpui::TestAppContext) {
        let refused = refuse_in_preview(&mut cx.to_async());
        assert!(matches!(refused, Err(OpError::Failed(_))), "{refused:?}");
    }
}
