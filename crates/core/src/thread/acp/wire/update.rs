use std::borrow::Cow;
use std::fmt;
use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::content::ContentBlock;
use super::options::SessionConfigOption;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct PermissionOptionId(pub(crate) String);

impl PermissionOptionId {
    pub(crate) fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }
}

impl fmt::Display for PermissionOptionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for PermissionOptionId {
    fn from(id: &str) -> Self {
        Self(id.to_owned())
    }
}

impl From<String> for PermissionOptionId {
    fn from(id: String) -> Self {
        Self(id)
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ContentChunk {
    pub(crate) content: ContentBlock,
    #[serde(default)]
    pub(crate) message_id: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToolCall {
    #[serde(rename = "toolCallId")]
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) kind: ToolKind,
    #[serde(default)]
    pub(crate) status: ToolCallStatus,
    #[serde(default)]
    pub(crate) content: Vec<ToolCallContent>,
    #[serde(default)]
    pub(crate) locations: Vec<ToolCallLocation>,
    #[serde(default)]
    pub(crate) raw_input: Option<Value>,
    #[serde(default)]
    pub(crate) raw_output: Option<Value>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToolCallUpdate {
    #[serde(rename = "toolCallId")]
    pub(crate) id: String,
    #[serde(flatten)]
    pub(crate) fields: ToolCallUpdateFields,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToolCallUpdateFields {
    #[serde(default)]
    pub(crate) kind: Option<ToolKind>,
    #[serde(default)]
    pub(crate) status: Option<ToolCallStatus>,
    #[serde(default)]
    pub(crate) title: Option<String>,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) content: Option<Vec<ToolCallContent>>,
    #[serde(default)]
    pub(crate) locations: Option<Vec<ToolCallLocation>>,
    #[serde(default)]
    pub(crate) raw_input: Option<Value>,
    #[serde(default)]
    pub(crate) raw_output: Option<Value>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum ToolCallContent {
    Content(Content),
    Diff(Diff),
    #[serde(other)]
    Other,
}

#[derive(Deserialize, Debug, Clone)]
pub(crate) struct Content {
    pub(crate) content: ContentBlock,
}

impl Content {
    #[cfg(test)]
    pub(crate) fn new(content: ContentBlock) -> Self {
        Self { content }
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Diff {
    pub(crate) path: PathBuf,
    #[serde(default)]
    pub(crate) old_text: Option<String>,
    pub(crate) new_text: String,
}

impl Diff {
    #[cfg(test)]
    pub(crate) fn new(path: impl Into<PathBuf>, new_text: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            old_text: None,
            new_text: new_text.into(),
        }
    }

    #[cfg(test)]
    pub(crate) fn old_text(mut self, old_text: impl Into<String>) -> Self {
        self.old_text = Some(old_text.into());
        self
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ToolCallLocation {
    pub(crate) path: PathBuf,
    #[serde(default)]
    pub(crate) line: Option<u32>,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    SwitchMode,
    #[default]
    #[serde(other)]
    Other,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ToolCallStatus {
    #[default]
    Pending,
    InProgress,
    Completed,
    Failed,
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Plan {
    #[serde(default)]
    pub(crate) entries: Vec<PlanEntry>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlanEntry {
    pub(crate) content: String,
    pub(crate) status: PlanEntryStatus,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlanEntryStatus {
    Pending,
    InProgress,
    Completed,
    #[serde(other)]
    Unknown,
}

#[derive(Deserialize, Debug, Clone)]
pub(crate) struct UsageUpdate {
    pub(crate) used: u64,
    pub(crate) size: u64,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CurrentModeUpdate {
    pub(crate) current_mode_id: String,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConfigOptionUpdate {
    #[serde(default)]
    pub(crate) config_options: Vec<SessionConfigOption>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AvailableCommandsUpdate {
    #[serde(default)]
    pub(crate) available_commands: Vec<AvailableCommand>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AvailableCommand {
    pub(crate) name: String,
    pub(crate) description: String,
    #[serde(default)]
    pub(crate) input: Option<AvailableCommandInput>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AvailableCommandInput {
    #[serde(default)]
    pub(crate) hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum MaybeUndefined<T> {
    #[default]
    Undefined,
    Null,
    Value(T),
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for MaybeUndefined<T> {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Ok(match Option::<T>::deserialize(deserializer)? {
            Some(value) => Self::Value(value),
            None => Self::Null,
        })
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CursorUpdate {
    pub(crate) cursor_id: String,
    #[serde(default)]
    pub(crate) capabilities: MaybeUndefined<CursorCapabilities>,
    #[serde(default)]
    pub(crate) anchor: Option<CursorAnchor>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct CursorCapabilities {
    #[serde(default)]
    pub(crate) fork: Option<CursorForkCapabilities>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
pub(crate) struct CursorForkCapabilities {}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum CursorAnchor {
    UserMessage(CursorMessageAnchor),
    #[serde(other)]
    Other,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CursorMessageAnchor {
    pub(crate) message_id: String,
    pub(crate) position: CursorAnchorPosition,
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CursorAnchorPosition {
    Before,
    After,
    #[serde(other)]
    Other,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionNotification {
    #[serde(rename = "sessionId")]
    pub(crate) _session_id: String,
    pub(crate) update: SessionUpdate,
}

#[derive(Debug, Clone)]
pub(crate) enum SessionUpdate {
    UserMessageChunk(ContentChunk),
    AgentMessageChunk(ContentChunk),
    AgentThoughtChunk(ContentChunk),
    ToolCall(ToolCall),
    ToolCallUpdate(ToolCallUpdate),
    Plan(Plan),
    UsageUpdate(UsageUpdate),
    CurrentModeUpdate(CurrentModeUpdate),
    ConfigOptionUpdate(ConfigOptionUpdate),
    AvailableCommandsUpdate(AvailableCommandsUpdate),
    CursorUpdate(CursorUpdate),
    Other(String),
}

impl SessionUpdate {
    pub(crate) fn kind(&self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Self::UserMessageChunk(_) => "user_message_chunk",
            Self::AgentMessageChunk(_) => "agent_message_chunk",
            Self::AgentThoughtChunk(_) => "agent_thought_chunk",
            Self::ToolCall(_) => "tool_call",
            Self::ToolCallUpdate(_) => "tool_call_update",
            Self::Plan(_) => "plan",
            Self::UsageUpdate(_) => "usage_update",
            Self::CurrentModeUpdate(_) => "current_mode_update",
            Self::ConfigOptionUpdate(_) => "config_option_update",
            Self::AvailableCommandsUpdate(_) => "available_commands_update",
            Self::CursorUpdate(_) => "cursor_update",
            Self::Other(kind) => return Cow::Owned(kind.clone()),
        })
    }
}

impl<'de> Deserialize<'de> for SessionUpdate {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        let value = Value::deserialize(deserializer)?;
        let kind = value
            .get("sessionUpdate")
            .and_then(Value::as_str)
            .ok_or_else(|| D::Error::custom("missing sessionUpdate"))?
            .to_owned();
        match kind.as_str() {
            "user_message_chunk" => parse(value).map(Self::UserMessageChunk),
            "agent_message_chunk" => parse(value).map(Self::AgentMessageChunk),
            "agent_thought_chunk" => parse(value).map(Self::AgentThoughtChunk),
            "tool_call" => parse(value).map(Self::ToolCall),
            "tool_call_update" => parse(value).map(Self::ToolCallUpdate),
            "plan" => parse(value).map(Self::Plan),
            "usage_update" => parse(value).map(Self::UsageUpdate),
            "current_mode_update" => parse(value).map(Self::CurrentModeUpdate),
            "config_option_update" => parse(value).map(Self::ConfigOptionUpdate),
            "available_commands_update" => parse(value).map(Self::AvailableCommandsUpdate),
            "cursor_update" => parse(value).map(Self::CursorUpdate),
            _ => Ok(Self::Other(kind)),
        }
    }
}

fn parse<T: DeserializeOwned, E: serde::de::Error>(value: Value) -> Result<T, E> {
    serde_json::from_value(value).map_err(E::custom)
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RequestPermissionRequest {
    #[serde(rename = "sessionId")]
    pub(crate) _session_id: String,
    pub(crate) tool_call: ToolCallUpdate,
    pub(crate) options: Vec<PermissionOption>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PermissionOption {
    pub(crate) option_id: PermissionOptionId,
    pub(crate) name: String,
    pub(crate) kind: PermissionOptionKind,
}

impl PermissionOption {
    #[cfg(test)]
    pub(crate) fn new(
        option_id: impl Into<PermissionOptionId>,
        name: impl Into<String>,
        kind: PermissionOptionKind,
    ) -> Self {
        Self {
            option_id: option_id.into(),
            name: name.into(),
            kind,
        }
    }
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PermissionOptionKind {
    AllowOnce,
    AllowAlways,
    RejectOnce,
    RejectAlways,
    #[serde(other)]
    Other,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RequestPermissionResponse {
    pub(crate) outcome: RequestPermissionOutcome,
}

impl RequestPermissionResponse {
    pub(crate) fn new(outcome: RequestPermissionOutcome) -> Self {
        Self { outcome }
    }
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub(crate) enum RequestPermissionOutcome {
    Cancelled,
    #[serde(rename_all = "camelCase")]
    Selected(SelectedPermissionOutcome),
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SelectedPermissionOutcome {
    pub(crate) option_id: PermissionOptionId,
}

impl SelectedPermissionOutcome {
    pub(crate) fn new(option_id: impl Into<PermissionOptionId>) -> Self {
        Self {
            option_id: option_id.into(),
        }
    }
}
