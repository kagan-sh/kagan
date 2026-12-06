use std::path::PathBuf;

use gpui_kit::AsyncApp;
use kg_core::{Requester, Workspace};
use kg_domain::{ApprovalDetail, InteractionOption, OpError, OptionRole, ThreadId};
use serde_json::Value;

use crate::Result;
use crate::index::Origin;
use crate::manifest::Setting;

/// `origin` says where the code comes from, between the question and the powers.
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
    };
    choose(
        thread_id,
        requester,
        question,
        Some(detail),
        options(verb, false),
        cx,
    )
    .await
}

/// Cancel, and the one thing a person can agree to.
pub(in crate::runtime::ops) fn options(verb: &str, destructive: bool) -> Vec<InteractionOption> {
    vec![
        InteractionOption {
            id: InteractionOption::DECLINE.into(),
            label: "Cancel".into(),
            description: None,
            role: Some(OptionRole::Safe),
        },
        InteractionOption {
            id: InteractionOption::APPROVE.into(),
            label: verb.into(),
            description: None,
            role: if destructive {
                Some(OptionRole::Destructive)
            } else {
                Some(OptionRole::Primary)
            },
        },
    ]
}

pub(in crate::runtime::ops) fn refuse_in_preview(cx: &mut AsyncApp) -> Result<()> {
    if cx.update(|cx| Workspace::global(cx).read(cx).is_preview()) {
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
    let answer = cx
        .update(|cx| {
            Workspace::ask_for_person_detail(thread_id, requester, title, detail, options, cx)
        })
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
