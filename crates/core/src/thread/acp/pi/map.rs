use kg_domain::{
    EventKind, NoticeSeverity, ThreadCommand, ThreadOption, ThreadOptionValue, ToolCall, ToolDiff,
    ToolKind, ToolLocation, ToolStatus, TurnOutcome,
};
use serde_json::Value;

use super::wire::{
    AssistantEvent, CommandInfo, Message, MessageContent, Model, SessionStats, State,
};

pub(super) const MODEL: &str = "model";
pub(super) const EFFORT: &str = "thought_level";

#[derive(Clone, Debug, Default)]
pub(super) struct AssistantEnd {
    pub(super) stop_reason: Option<String>,
    pub(super) error_message: Option<String>,
}

pub(super) fn delta(event: &AssistantEvent) -> Option<(bool, String)> {
    let text = event.delta.clone()?;
    match event.kind.as_str() {
        "text_delta" => Some((false, text)),
        "thinking_delta" => Some((true, text)),
        _ => None,
    }
}

pub(super) fn assistant_end(message: &Message) -> Option<AssistantEnd> {
    (message.role == "assistant").then(|| AssistantEnd {
        stop_reason: message.stop_reason.clone(),
        error_message: message.error.clone(),
    })
}

pub(super) fn custom_text(message: &Message) -> Option<String> {
    if message.role != "custom" || message.display != Some(true) {
        return None;
    }
    let text = match &message.content {
        MessageContent::Text(text) => text.clone(),
        MessageContent::Blocks(blocks) => blocks
            .iter()
            .filter(|block| block.kind == "text")
            .filter_map(|block| block.text.as_deref())
            .collect::<Vec<_>>()
            .join(""),
    };
    (!text.is_empty()).then_some(text)
}

pub(super) fn outcome(aborted: bool, last: Option<&AssistantEnd>) -> (TurnOutcome, Option<String>) {
    if aborted {
        return (TurnOutcome::Interrupted, None);
    }
    match last.and_then(|last| last.stop_reason.as_deref()) {
        Some("error") => (
            TurnOutcome::Failed,
            last.and_then(|last| last.error_message.clone()),
        ),
        Some("length") => (
            TurnOutcome::Failed,
            Some("the agent reached its token limit".into()),
        ),
        Some("aborted") => (TurnOutcome::Interrupted, None),
        _ => (TurnOutcome::Completed, None),
    }
}

fn tool_kind(name: &str) -> ToolKind {
    let name = name.to_lowercase();
    match name.as_str() {
        "read" => ToolKind::Read,
        "edit" | "write" => ToolKind::Edit,
        "bash" | "powershell" => ToolKind::Execute,
        "grep" | "find" | "ls" => ToolKind::Search,
        _ if name.contains("fetch") || name.starts_with("web") || name == "browse" => {
            ToolKind::Fetch
        }
        _ => ToolKind::Other,
    }
}

pub(super) fn tool_started(id: &str, name: &str, args: &Value) -> ToolCall {
    ToolCall {
        id: id.to_owned(),
        name: Some(name.to_owned()),
        kind: Some(tool_kind(name)),
        status: Some(ToolStatus::InProgress),
        input: Some(args.clone()),
        diff: tool_diffs(name, args),
        locations: locations(args),
        ..ToolCall::default()
    }
}

pub(super) fn tool_update(id: &str, partial: &Value) -> Option<ToolCall> {
    content_text(partial).map(|output| ToolCall {
        id: id.to_owned(),
        output: Some(output),
        ..ToolCall::default()
    })
}

pub(super) fn tool_end(id: &str, result: &Value, is_error: bool) -> ToolCall {
    ToolCall {
        id: id.to_owned(),
        status: Some(if is_error {
            ToolStatus::Failed
        } else {
            ToolStatus::Completed
        }),
        output: content_text(result),
        ..ToolCall::default()
    }
}

fn locations(args: &Value) -> Vec<ToolLocation> {
    args.get("path")
        .and_then(Value::as_str)
        .filter(|path| !path.is_empty())
        .map_or_default(|path| {
            vec![ToolLocation {
                path: path.to_owned(),
                line: None,
            }]
        })
}

fn tool_diffs(name: &str, args: &Value) -> Vec<ToolDiff> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    match name.to_lowercase().as_str() {
        "edit" => edits(args, &path),
        "write" => args
            .get("content")
            .and_then(Value::as_str)
            .map_or_else(Vec::new, |content| {
                vec![ToolDiff {
                    path,
                    old: None,
                    new: content.to_owned(),
                }]
            }),
        _ => Vec::new(),
    }
}

fn edits(args: &Value, path: &str) -> Vec<ToolDiff> {
    let mut diffs = Vec::new();
    if let Some(edits) = args.get("edits").and_then(Value::as_array) {
        for edit in edits {
            if let (Some(old), Some(new)) = (
                edit.get("oldText").and_then(Value::as_str),
                edit.get("newText").and_then(Value::as_str),
            ) {
                diffs.push(ToolDiff {
                    path: path.to_owned(),
                    old: Some(old.to_owned()),
                    new: new.to_owned(),
                });
            }
        }
        return diffs;
    }
    if let (Some(old), Some(new)) = (
        args.get("oldText").and_then(Value::as_str),
        args.get("newText").and_then(Value::as_str),
    ) {
        diffs.push(ToolDiff {
            path: path.to_owned(),
            old: Some(old.to_owned()),
            new: new.to_owned(),
        });
    }
    diffs
}

fn content_text(value: &Value) -> Option<String> {
    let content = value.get("content").unwrap_or(value);
    let text = match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| {
                (block.get("type").and_then(Value::as_str) == Some("text"))
                    .then(|| block.get("text").and_then(Value::as_str))
                    .flatten()
            })
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => return None,
    };
    (!text.trim().is_empty()).then_some(text)
}

fn model_value(model: &Model) -> String {
    format!("{}/{}", model.provider, model.id)
}

pub(super) fn options(
    models: &[Model],
    levels: &[String],
    state: &State,
    mode: &str,
) -> Vec<ThreadOption> {
    let mut options = vec![ThreadOption {
        id: MODEL.to_owned(),
        name: "Model".to_owned(),
        category: Some(MODEL.to_owned()),
        description: None,
        value: state.model.as_ref().map_or_default(model_value),
        values: models
            .iter()
            .map(|model| ThreadOptionValue {
                value: model_value(model),
                name: model.name.clone(),
                description: (!model.provider.is_empty()).then(|| model.provider.clone()),
            })
            .collect(),
    }];
    if levels.iter().any(|level| level != "off") {
        options.push(ThreadOption {
            id: EFFORT.to_owned(),
            name: "Effort".to_owned(),
            category: Some(EFFORT.to_owned()),
            description: None,
            value: state.thinking_level.clone(),
            values: levels
                .iter()
                .map(|level| ThreadOptionValue {
                    value: level.clone(),
                    name: level.clone(),
                    description: None,
                })
                .collect(),
        });
    }
    kg_domain::ensure_approve_all_mode(&mut options);
    if let Some(chosen) = options.iter_mut().find(|option| option.is_mode()) {
        mode.clone_into(&mut chosen.value);
    }
    options
}

pub(super) fn model_parts(value: &str) -> Option<(&str, &str)> {
    value.split_once('/')
}

pub(super) fn commands(commands: &[CommandInfo]) -> Vec<ThreadCommand> {
    commands
        .iter()
        .map(|command| ThreadCommand {
            name: command.name.clone(),
            description: command.description.clone(),
            hint: None,
        })
        .collect()
}

pub(super) fn usage(stats: &SessionStats) -> Option<(u64, u64)> {
    let usage = stats.context_usage.as_ref()?;
    let used = usage.tokens?;
    Some((used, usage.context_window))
}

pub(super) fn notice(severity: NoticeSeverity, text: impl Into<String>) -> EventKind {
    EventKind::Notice {
        severity,
        text: text.into(),
    }
}

pub(super) fn retry_notice(start: &super::wire::RetryStart) -> EventKind {
    notice(
        NoticeSeverity::Warning,
        format!(
            "Retrying ({}/{}): {}",
            start.attempt, start.max_attempts, start.error_message
        ),
    )
}

pub(super) fn compaction_end_notice(end: &super::wire::CompactionEnd) -> Option<EventKind> {
    if let Some(error) = end.error_message.as_deref().filter(|text| !text.is_empty()) {
        return Some(notice(NoticeSeverity::Error, error));
    }
    (!end.aborted && end.result.is_some()).then(|| notice(NoticeSeverity::Info, "Compacted"))
}

pub(super) fn has_images(model: Option<&Model>) -> bool {
    model.is_some_and(|model| model.input.iter().any(|input| input == "image"))
}
