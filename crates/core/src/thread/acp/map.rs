use agent_client_protocol::schema::MaybeUndefined;
use agent_client_protocol::v1::schema::{
    AvailableCommand, Content, ContentBlock, ContentChunk, CursorAnchor, CursorAnchorPosition,
    CursorUpdate as AcpCursor, PermissionOption, PermissionOptionKind, PlanEntry as AcpPlanEntry,
    SessionConfigKind, SessionConfigOption, SessionConfigOptionCategory,
    SessionConfigSelectOptions, SessionModeState, SessionUpdate, StopReason, TextContent,
    ToolCall as AcpToolCall, ToolCallContent, ToolCallLocation, ToolCallStatus,
    ToolCallUpdateFields, ToolKind as AcpToolKind,
};
use kg_domain::{
    ApprovalDetail, InteractionOption, MODE_CATEGORY, OptionRole, PlanEntry, PlanStatus,
    ThreadCommand, ThreadOption, ThreadOptionValue, ToolCall, ToolDiff, ToolKind, ToolLocation,
    ToolStatus, TurnOutcome,
};

const TOOL_TEXT_MAX: usize = 64 * 1024;
const DETAIL_TEXT_MAX: usize = 2000;
// A write tool's input is the whole file, and the log, `kg thread events` and every chat read it.
const TOOL_INPUT_MAX: usize = 8 * 1024;
const CUT: &str = "\n… (truncated)";
const DIFF_CONTEXT: usize = 3;

#[derive(Debug)]
pub(super) struct Chunk {
    pub(super) text: String,
    pub(super) message_id: Option<String>,
}

#[derive(Debug)]
pub(super) enum Update {
    Message(Chunk),
    Thought(Chunk),
    Tool(ToolCall),
    Plan(Vec<PlanEntry>),
    Usage { used: u64, size: u64 },
    Mode(String),
    Config(Vec<ThreadOption>),
    Commands(Vec<ThreadCommand>),
    Cursor(Cursor),
}

#[derive(Debug)]
pub(super) struct Cursor {
    pub(super) message: String,
    pub(super) point: kg_domain::Cursor,
    pub(super) fork: bool,
}

pub(super) fn read(update: &SessionUpdate) -> Option<Update> {
    match update {
        SessionUpdate::AgentMessageChunk(content) => Some(Update::Message(chunk(content)?)),
        SessionUpdate::AgentThoughtChunk(content) => Some(Update::Thought(chunk(content)?)),
        SessionUpdate::ToolCall(call) => Some(Update::Tool(tool_call(call))),
        SessionUpdate::ToolCallUpdate(update) => Some(Update::Tool(tool_delta(
            update.tool_call_id.to_string(),
            &update.fields,
        ))),
        SessionUpdate::Plan(plan) => Some(Update::Plan(plan.entries.iter().map(entry).collect())),
        SessionUpdate::UsageUpdate(usage) => Some(Update::Usage {
            used: usage.used,
            size: usage.size,
        }),
        SessionUpdate::CurrentModeUpdate(update) => {
            Some(Update::Mode(update.current_mode_id.to_string()))
        }
        SessionUpdate::ConfigOptionUpdate(update) => {
            Some(Update::Config(config_options(&update.config_options)))
        }
        SessionUpdate::AvailableCommandsUpdate(update) => Some(Update::Commands(
            update.available_commands.iter().map(command).collect(),
        )),
        SessionUpdate::CursorUpdate(update) => cursor(update).map(Update::Cursor),
        _ => None,
    }
}

fn cursor(update: &AcpCursor) -> Option<Cursor> {
    let CursorAnchor::UserMessage(anchor) = update.anchor.as_ref()? else {
        return None;
    };
    if anchor.position != CursorAnchorPosition::Before {
        return None;
    }
    let fork = matches!(
        update.capabilities,
        MaybeUndefined::Value(ref capabilities) if capabilities.fork.is_some()
    );
    let point = update.cursor_id.to_string().parse().ok()?;
    Some(Cursor {
        message: anchor.message_id.to_string(),
        point,
        fork,
    })
}

pub(super) fn user_message(update: &SessionUpdate) -> Option<Chunk> {
    let SessionUpdate::UserMessageChunk(content) = update else {
        return None;
    };
    chunk(content)
}

fn command(command: &AvailableCommand) -> ThreadCommand {
    let hint = match command.input.as_ref() {
        Some(agent_client_protocol::v1::schema::AvailableCommandInput::Unstructured(input)) => {
            Some(input.hint.clone())
        }
        _ => None,
    };
    ThreadCommand {
        name: command.name.clone(),
        description: command.description.clone(),
        hint,
    }
}

// The session answer's `modes` and `configOptions`, as the chip and its menu draw them. `modes`
// becomes the option `mode`, and a configuration option that names itself `mode` replaces it.
pub(super) fn session_options(
    modes: Option<&SessionModeState>,
    config: Vec<ThreadOption>,
) -> Vec<ThreadOption> {
    let mut options: Vec<ThreadOption> = modes.map(mode_state).into_iter().collect();
    for option in config {
        match options.iter_mut().find(|known| known.id == option.id) {
            Some(slot) => *slot = option,
            None => options.push(option),
        }
    }
    options
}

pub(super) fn config_options(config: &[SessionConfigOption]) -> Vec<ThreadOption> {
    config.iter().filter_map(option).collect()
}

fn mode_state(modes: &SessionModeState) -> ThreadOption {
    ThreadOption {
        id: MODE_CATEGORY.to_owned(),
        name: "Mode".to_owned(),
        category: Some(MODE_CATEGORY.to_owned()),
        description: None,
        value: modes.current_mode_id.to_string(),
        values: modes
            .available_modes
            .iter()
            .map(|mode| ThreadOptionValue {
                value: mode.id.to_string(),
                name: mode.name.clone(),
                description: mode.description.clone(),
            })
            .collect(),
    }
}

fn option(option: &SessionConfigOption) -> Option<ThreadOption> {
    let SessionConfigKind::Select(select) = &option.kind else {
        return None;
    };
    let values = match &select.options {
        SessionConfigSelectOptions::Ungrouped(values) => values.iter().collect::<Vec<_>>(),
        SessionConfigSelectOptions::Grouped(groups) => groups
            .iter()
            .flat_map(|group| &group.options)
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    Some(ThreadOption {
        id: option.id.to_string(),
        name: option.name.clone(),
        category: option.category.as_ref().map(category),
        description: option.description.clone(),
        value: select.current_value.to_string(),
        values: values
            .into_iter()
            .map(|value| ThreadOptionValue {
                value: value.value.to_string(),
                name: value.name.clone(),
                description: value.description.clone(),
            })
            .collect(),
    })
}

fn category(category: &SessionConfigOptionCategory) -> String {
    match category {
        SessionConfigOptionCategory::Mode => MODE_CATEGORY.to_owned(),
        SessionConfigOptionCategory::Model => "model".to_owned(),
        SessionConfigOptionCategory::ModelConfig => "model_config".to_owned(),
        SessionConfigOptionCategory::ThoughtLevel => "thought_level".to_owned(),
        SessionConfigOptionCategory::Other(other) => other.clone(),
        _ => "other".to_owned(),
    }
}

fn chunk(content: &ContentChunk) -> Option<Chunk> {
    let ContentBlock::Text(TextContent { text, .. }) = &content.content else {
        return None;
    };
    Some(Chunk {
        text: text.clone(),
        message_id: content.message_id.as_ref().map(ToString::to_string),
    })
}

fn entry(entry: &AcpPlanEntry) -> PlanEntry {
    PlanEntry {
        text: entry.content.clone(),
        status: match entry.status {
            agent_client_protocol::v1::schema::PlanEntryStatus::Completed => PlanStatus::Completed,
            agent_client_protocol::v1::schema::PlanEntryStatus::InProgress => {
                PlanStatus::InProgress
            }
            _ => PlanStatus::Pending,
        },
    }
}

fn tool_call(call: &AcpToolCall) -> ToolCall {
    ToolCall {
        id: call.tool_call_id.to_string(),
        name: call.name.clone(),
        kind: Some(kind(call.kind)),
        title: Some(call.title.clone()),
        status: Some(status(call.status)),
        input: call.raw_input.as_ref().map(input),
        output: output(&call.content, call.raw_output.as_ref()),
        diff: diffs(&call.content),
        locations: call.locations.iter().map(location).collect(),
        approval: None,
    }
}

pub(super) fn tool_delta(id: String, fields: &ToolCallUpdateFields) -> ToolCall {
    ToolCall {
        id,
        name: fields.name.clone(),
        kind: fields.kind.map(kind),
        title: fields.title.clone(),
        status: fields.status.map(status),
        input: fields.raw_input.as_ref().map(input),
        output: fields
            .content
            .as_deref()
            .and_then(|content| output(content, fields.raw_output.as_ref())),
        diff: fields.content.as_deref().map_or_else(Vec::new, diffs),
        locations: fields
            .locations
            .as_deref()
            .map_or_else(Vec::new, |locations| {
                locations.iter().map(location).collect()
            }),
        approval: None,
    }
}

fn output(content: &[ToolCallContent], raw: Option<&serde_json::Value>) -> Option<String> {
    let parts: Vec<String> = content
        .iter()
        .filter_map(|content| match content {
            ToolCallContent::Content(Content {
                content: ContentBlock::Text(TextContent { text, .. }),
                ..
            }) => Some(text.clone()),
            _ => None,
        })
        .collect();
    let text = match (parts.is_empty(), raw) {
        (true, Some(raw)) => match raw {
            serde_json::Value::String(text) => text.clone(),
            other => other.to_string(),
        },
        (true, None) => return None,
        (false, _) => parts.join("\n\n"),
    };
    (!text.trim().is_empty()).then(|| cap(text))
}

fn input(value: &serde_json::Value) -> serde_json::Value {
    let text = value.to_string();
    if text.len() <= TOOL_INPUT_MAX {
        return value.clone();
    }
    serde_json::Value::String(cut(&text, TOOL_INPUT_MAX))
}

fn diffs(content: &[ToolCallContent]) -> Vec<ToolDiff> {
    content
        .iter()
        .filter_map(|content| match content {
            ToolCallContent::Diff(diff) => {
                let (old, new) = trim(diff.old_text.as_deref(), &diff.new_text);
                Some(ToolDiff {
                    path: diff.path.display().to_string(),
                    old: old.map(cap),
                    new: cap(new),
                })
            }
            _ => None,
        })
        .collect()
}

fn trim(old: Option<&str>, new: &str) -> (Option<String>, String) {
    let Some(old) = old else {
        return (None, new.to_owned());
    };
    if old == new {
        if old.len() > 1_024 {
            return (Some(String::new()), String::new());
        }
        return (Some(old.to_owned()), new.to_owned());
    }
    let before: Vec<&str> = old.split('\n').collect();
    let after: Vec<&str> = new.split('\n').collect();
    let mut same = 0;
    while same < before.len() && same < after.len() && before[same] == after[same] {
        same += 1;
    }
    let mut tail = 0;
    while tail < before.len() - same
        && tail < after.len() - same
        && before[before.len() - 1 - tail] == after[after.len() - 1 - tail]
    {
        tail += 1;
    }
    if same == 0 && tail == 0 {
        return (Some(old.to_owned()), new.to_owned());
    }
    let start = same.saturating_sub(DIFF_CONTEXT);
    let old_end = (before.len() - tail + DIFF_CONTEXT).min(before.len());
    let new_end = (after.len() - tail + DIFF_CONTEXT).min(after.len());
    (
        Some(before[start..old_end].join("\n")),
        after[start..new_end].join("\n"),
    )
}

fn location(location: &ToolCallLocation) -> ToolLocation {
    ToolLocation {
        path: location.path.display().to_string(),
        line: location.line,
    }
}

fn cap(text: String) -> String {
    if text.len() <= TOOL_TEXT_MAX {
        return text;
    }
    cut(&text, TOOL_TEXT_MAX)
}

fn cut(text: &str, max: usize) -> String {
    text[..text.floor_char_boundary(max)].to_owned() + CUT
}

fn kind(kind: AcpToolKind) -> ToolKind {
    match kind {
        AcpToolKind::Read => ToolKind::Read,
        AcpToolKind::Edit => ToolKind::Edit,
        AcpToolKind::Delete => ToolKind::Delete,
        AcpToolKind::Move => ToolKind::Move,
        AcpToolKind::Search => ToolKind::Search,
        AcpToolKind::Execute => ToolKind::Execute,
        AcpToolKind::Think => ToolKind::Think,
        AcpToolKind::Fetch => ToolKind::Fetch,
        AcpToolKind::SwitchMode => ToolKind::SwitchMode,
        _ => ToolKind::Other,
    }
}

fn status(status: ToolCallStatus) -> ToolStatus {
    match status {
        ToolCallStatus::InProgress => ToolStatus::InProgress,
        ToolCallStatus::Completed => ToolStatus::Completed,
        ToolCallStatus::Failed => ToolStatus::Failed,
        // Pending, and any status kagan has not met, is read as still to come: nothing is called
        // failed on the strength of a word kagan does not know.
        _ => ToolStatus::Pending,
    }
}

pub(super) fn options(options: &[PermissionOption]) -> Vec<InteractionOption> {
    options
        .iter()
        .map(|option| InteractionOption {
            id: option.option_id.to_string(),
            label: option.name.clone(),
            description: None,
            role: match option.kind {
                PermissionOptionKind::AllowOnce => Some(OptionRole::Primary),
                // Always allow is a grant the agent remembers, and the card must not open on it.
                PermissionOptionKind::AllowAlways => None,
                _ => Some(OptionRole::Destructive),
            },
        })
        .collect()
}

pub(super) fn detail(call: &ToolCall) -> Option<ApprovalDetail> {
    let target = [
        "CommandLine",
        "command",
        "cmd",
        "file_path",
        "path",
        "pattern",
        "query",
        "glob",
        "url",
    ]
    .into_iter()
    .find_map(|key| {
        call.input
            .as_ref()
            .and_then(|input| input.get(key)?.as_str())
    })
    .filter(|text| !text.trim().is_empty())
    .or_else(|| call.diff.first().map(|diff| diff.path.as_str()))
    .filter(|text| !text.trim().is_empty())
    .map(str::to_owned)
    .or_else(|| {
        call.title
            .as_deref()
            .filter(|title| !title.trim().is_empty())
            .map(str::to_owned)
    })
    .map(|target| {
        if target.len() > DETAIL_TEXT_MAX {
            cut(&target, DETAIL_TEXT_MAX)
        } else {
            target
        }
    });
    let path = call
        .locations
        .first()
        .map(|location| location.path.clone())
        .filter(|path| !path.trim().is_empty());
    match (&target, &path) {
        (None, None) => None,
        _ => Some(ApprovalDetail {
            source: None,
            path,
            powers: Vec::new(),
            caution: None,
            command: target,
        }),
    }
}

pub(super) fn phrase(kind: Option<ToolKind>) -> &'static str {
    match kind {
        Some(ToolKind::Read) => "read a file",
        Some(ToolKind::Edit) => "edit a file",
        Some(ToolKind::Delete) => "delete a file",
        Some(ToolKind::Move) => "move a file",
        Some(ToolKind::Search) => "search the folder",
        Some(ToolKind::Execute) => "run a command",
        Some(ToolKind::Fetch) => "fetch a page",
        _ => "use a tool",
    }
}

pub(super) fn name(update: &SessionUpdate) -> String {
    serde_json::to_value(update)
        .ok()
        .and_then(|value| {
            value
                .get("sessionUpdate")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "an update with no name".into())
}

pub(super) fn outcome(reason: StopReason) -> (TurnOutcome, Option<String>) {
    match reason {
        StopReason::EndTurn => (TurnOutcome::Completed, None),
        StopReason::Cancelled => (TurnOutcome::Interrupted, None),
        StopReason::MaxTokens => (
            TurnOutcome::Failed,
            Some("the agent reached its token limit".into()),
        ),
        StopReason::MaxTurnRequests => (
            TurnOutcome::Failed,
            Some("the agent reached its turn limit".into()),
        ),
        StopReason::Refusal => (
            TurnOutcome::Failed,
            Some("the agent refused to continue".into()),
        ),
        _ => (
            TurnOutcome::Failed,
            Some("the agent stopped for a reason kagan does not know".into()),
        ),
    }
}

#[cfg(test)]
#[path = "map_test.rs"]
mod tests;
