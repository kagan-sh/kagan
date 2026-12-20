use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum Command {
    Prompt {
        message: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        images: Vec<PromptImage>,
    },
    Abort,
    GetState,
    GetAvailableModels,
    GetAvailableThinkingLevels,
    GetCommands,
    SetModel {
        provider: String,
        #[serde(rename = "modelId")]
        model_id: String,
    },
    SetThinkingLevel {
        level: String,
    },
    GetSessionStats,
    #[serde(rename = "extension_ui_response")]
    ExtensionUiResponse {
        id: String,
        cancelled: bool,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PromptImage {
    #[serde(rename = "type")]
    pub(super) kind: &'static str,
    pub(super) data: String,
    pub(super) mime_type: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Response {
    #[serde(default)]
    pub(super) id: Option<String>,
    #[serde(default)]
    pub(super) success: bool,
    #[serde(default)]
    pub(super) data: Value,
    #[serde(default)]
    pub(super) error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Model {
    #[serde(default)]
    pub(super) id: String,
    #[serde(default)]
    pub(super) name: String,
    #[serde(default)]
    pub(super) provider: String,
    #[serde(default)]
    pub(super) input: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct State {
    #[serde(default)]
    pub(super) model: Option<Model>,
    #[serde(default)]
    pub(super) thinking_level: String,
    #[serde(default)]
    pub(super) session_id: String,
    #[serde(default)]
    pub(super) message_count: u64,
}

#[derive(Debug, Deserialize)]
pub(super) struct Models {
    #[serde(default)]
    pub(super) models: Vec<Model>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Levels {
    #[serde(default)]
    pub(super) levels: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct Commands {
    #[serde(default)]
    pub(super) commands: Vec<CommandInfo>,
}

#[derive(Debug, Deserialize)]
pub(super) struct CommandInfo {
    #[serde(default)]
    pub(super) name: String,
    #[serde(default)]
    pub(super) description: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SessionStats {
    #[serde(default)]
    pub(super) context_usage: Option<ContextUsage>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ContextUsage {
    #[serde(default)]
    pub(super) tokens: Option<u64>,
    #[serde(default)]
    pub(super) context_window: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MessageUpdate {
    pub(super) assistant_message_event: AssistantEvent,
}

#[derive(Debug, Deserialize)]
pub(super) struct AssistantEvent {
    #[serde(rename = "type")]
    pub(super) kind: String,
    #[serde(default)]
    pub(super) delta: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct MessageEvent {
    pub(super) message: Message,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Message {
    #[serde(default)]
    pub(super) role: String,
    #[serde(default)]
    pub(super) content: MessageContent,
    #[serde(default)]
    pub(super) stop_reason: Option<String>,
    #[serde(rename = "errorMessage", default)]
    pub(super) error: Option<String>,
    #[serde(default)]
    pub(super) display: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum MessageContent {
    Text(String),
    Blocks(Vec<ContentBlock>),
}

impl Default for MessageContent {
    fn default() -> Self {
        Self::Text(String::new())
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct ContentBlock {
    #[serde(rename = "type")]
    pub(super) kind: String,
    #[serde(default)]
    pub(super) text: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ToolStart {
    pub(super) tool_call_id: String,
    pub(super) tool_name: String,
    #[serde(default)]
    pub(super) args: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ToolUpdate {
    pub(super) tool_call_id: String,
    #[serde(default)]
    pub(super) partial_result: Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ToolEnd {
    pub(super) tool_call_id: String,
    #[serde(default)]
    pub(super) result: Value,
    #[serde(default)]
    pub(super) is_error: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct Settled {
    #[serde(default)]
    pub(super) aborted: bool,
}

#[derive(Debug, Deserialize)]
pub(super) struct ThinkingLevel {
    pub(super) level: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RetryStart {
    #[serde(default)]
    pub(super) attempt: u64,
    #[serde(default)]
    pub(super) max_attempts: u64,
    #[serde(default)]
    pub(super) error_message: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RetryEnd {
    #[serde(default)]
    pub(super) success: bool,
    #[serde(default)]
    pub(super) final_error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CompactionEnd {
    #[serde(default)]
    pub(super) result: Option<Value>,
    #[serde(default)]
    pub(super) aborted: bool,
    #[serde(default)]
    pub(super) error_message: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ExtensionError {
    #[serde(default)]
    pub(super) extension_path: String,
    #[serde(default)]
    pub(super) error: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ExtensionUi {
    #[serde(default)]
    pub(super) id: String,
    #[serde(default)]
    pub(super) method: String,
    #[serde(default)]
    pub(super) message: Option<String>,
    #[serde(default)]
    pub(super) notify_type: Option<String>,
}

#[derive(Debug)]
pub(super) enum Record {
    Response(Response),
    MessageUpdate(MessageUpdate),
    MessageEnd(Message),
    ToolStart(ToolStart),
    ToolUpdate(ToolUpdate),
    ToolEnd(ToolEnd),
    Settled(Settled),
    ThinkingLevel(ThinkingLevel),
    RetryStart(RetryStart),
    RetryEnd(RetryEnd),
    CompactionStart,
    CompactionEnd(CompactionEnd),
    ExtensionError(ExtensionError),
    ExtensionUi(ExtensionUi),
    Ignored,
    Unreadable { too_long: bool },
    Unknown(String),
}

pub(super) fn parse(line: &str) -> Option<Record> {
    let value = match serde_json::from_str::<Value>(line) {
        Ok(value) => value,
        Err(_) if line.len() >= kg_domain::TEXT_MAX => {
            return Some(Record::Unreadable { too_long: true });
        }
        Err(_) => return None,
    };
    let Some(kind) = value.get("type").and_then(Value::as_str) else {
        return (line.len() >= kg_domain::TEXT_MAX)
            .then_some(Record::Unreadable { too_long: true });
    };
    let too_long = line.len() >= kg_domain::TEXT_MAX;
    let parsed = |record| match record {
        Ok(record) => record,
        Err(_) => Record::Unreadable { too_long },
    };
    Some(match kind {
        "response" => parsed(serde_json::from_value(value).map(Record::Response)),
        "message_update" => parsed(serde_json::from_value(value).map(Record::MessageUpdate)),
        "message_end" => parsed(
            serde_json::from_value::<MessageEvent>(value)
                .map(|event| Record::MessageEnd(event.message)),
        ),
        "tool_execution_start" => parsed(serde_json::from_value(value).map(Record::ToolStart)),
        "tool_execution_update" => parsed(serde_json::from_value(value).map(Record::ToolUpdate)),
        "tool_execution_end" => parsed(serde_json::from_value(value).map(Record::ToolEnd)),
        "agent_settled" => parsed(serde_json::from_value(value).map(Record::Settled)),
        "thinking_level_changed" => {
            parsed(serde_json::from_value(value).map(Record::ThinkingLevel))
        }
        "auto_retry_start" => parsed(serde_json::from_value(value).map(Record::RetryStart)),
        "auto_retry_end" => parsed(serde_json::from_value(value).map(Record::RetryEnd)),
        "compaction_start" => Record::CompactionStart,
        "compaction_end" => parsed(serde_json::from_value(value).map(Record::CompactionEnd)),
        "extension_error" => parsed(serde_json::from_value(value).map(Record::ExtensionError)),
        "extension_ui_request" => parsed(serde_json::from_value(value).map(Record::ExtensionUi)),
        "message_start"
        | "agent_start"
        | "agent_end"
        | "turn_start"
        | "turn_end"
        | "queue_update"
        | "entry_appended"
        | "session_info_changed"
        | "bash_execution_update"
        | "summarization_retry_scheduled"
        | "summarization_retry_attempt_start"
        | "summarization_retry_finished"
        | "extension_ui_response" => Record::Ignored,
        other => Record::Unknown(other.to_owned()),
    })
}
