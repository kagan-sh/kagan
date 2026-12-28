pub(crate) use content::*;
pub(crate) use options::*;
pub(crate) use update::*;

mod content {
    use std::path::{Path, PathBuf};

    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use super::options::{SessionConfigOption, SessionModeState};

    pub(crate) type Meta = serde_json::Map<String, Value>;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(transparent)]
    pub(crate) struct ProtocolVersion(pub(crate) u16);

    impl ProtocolVersion {
        pub(crate) const V1: Self = Self(1);
    }

    #[derive(Serialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct InitializeRequest {
        pub(crate) protocol_version: ProtocolVersion,
        pub(crate) client_capabilities: ClientCapabilities,
    }

    #[derive(Serialize, Debug, Clone, Default)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct ClientCapabilities {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub(crate) session: Option<ClientSessionCapabilities>,
    }

    #[derive(Serialize, Debug, Clone, Default)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct ClientSessionCapabilities {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub(crate) cursors: Option<SessionCursorsCapabilities>,
    }

    #[derive(Serialize, Debug, Clone, Default)]
    pub(crate) struct SessionCursorsCapabilities {}

    #[derive(Deserialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct InitializeResponse {
        #[serde(default)]
        pub(crate) agent_capabilities: AgentCapabilities,
    }

    #[derive(Deserialize, Debug, Clone, Default)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct AgentCapabilities {
        #[serde(default)]
        pub(crate) load_session: bool,
        #[serde(default)]
        pub(crate) prompt_capabilities: PromptCapabilities,
        #[serde(default)]
        pub(crate) session_capabilities: SessionCapabilities,
    }

    #[derive(Deserialize, Debug, Clone, Default)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct PromptCapabilities {
        #[serde(default)]
        pub(crate) image: bool,
        #[serde(default)]
        pub(crate) embedded_context: bool,
    }

    #[derive(Deserialize, Debug, Clone, Default)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct SessionCapabilities {
        #[serde(default)]
        pub(crate) system_prompt: Option<Value>,
        #[serde(default)]
        pub(crate) fork: Option<Value>,
    }

    #[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
    #[serde(rename_all = "snake_case")]
    pub(crate) enum SystemPromptMode {
        #[default]
        Append,
    }

    #[derive(Serialize, Debug, Clone, PartialEq, Eq)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct SystemPrompt {
        pub(crate) mode: SystemPromptMode,
        pub(crate) content: Vec<ContentBlock>,
    }

    impl SystemPrompt {
        pub(crate) fn new(content: Vec<ContentBlock>) -> Self {
            Self {
                mode: SystemPromptMode::Append,
                content,
            }
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub(crate) enum ContentBlock {
        Text(TextContent),
        Image(ImageContent),
        ResourceLink(ResourceLink),
        Resource(EmbeddedResource),
        #[serde(other)]
        Other,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
    pub(crate) struct TextContent {
        pub(crate) text: String,
    }

    impl TextContent {
        pub(crate) fn new(text: impl Into<String>) -> Self {
            Self { text: text.into() }
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct ImageContent {
        pub(crate) data: String,
        pub(crate) mime_type: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub(crate) uri: Option<String>,
    }

    impl ImageContent {
        pub(crate) fn new(data: impl Into<String>, mime_type: impl Into<String>) -> Self {
            Self {
                data: data.into(),
                mime_type: mime_type.into(),
                uri: None,
            }
        }

        pub(crate) fn uri(mut self, uri: impl Into<String>) -> Self {
            self.uri = Some(uri.into());
            self
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct EmbeddedResource {
        pub(crate) resource: EmbeddedResourceResource,
    }

    impl EmbeddedResource {
        pub(crate) fn new(resource: EmbeddedResourceResource) -> Self {
            Self { resource }
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(untagged)]
    pub(crate) enum EmbeddedResourceResource {
        TextResourceContents(TextResourceContents),
        BlobResourceContents(BlobResourceContents),
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct TextResourceContents {
        pub(crate) text: String,
        pub(crate) uri: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub(crate) mime_type: Option<String>,
    }

    impl TextResourceContents {
        pub(crate) fn new(text: impl Into<String>, uri: impl Into<String>) -> Self {
            Self {
                text: text.into(),
                uri: uri.into(),
                mime_type: None,
            }
        }

        pub(crate) fn mime_type(mut self, mime_type: impl Into<Option<String>>) -> Self {
            self.mime_type = mime_type.into();
            self
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct BlobResourceContents {
        pub(crate) blob: String,
        pub(crate) uri: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub(crate) mime_type: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct ResourceLink {
        pub(crate) name: String,
        pub(crate) uri: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub(crate) title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub(crate) description: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub(crate) mime_type: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub(crate) size: Option<i64>,
    }

    impl ResourceLink {
        pub(crate) fn new(name: impl Into<String>, uri: impl Into<String>) -> Self {
            Self {
                name: name.into(),
                uri: uri.into(),
                title: None,
                description: None,
                mime_type: None,
                size: None,
            }
        }

        pub(crate) fn title(mut self, title: impl Into<Option<String>>) -> Self {
            self.title = title.into();
            self
        }

        pub(crate) fn description(mut self, description: impl Into<Option<String>>) -> Self {
            self.description = description.into();
            self
        }
    }

    #[derive(Serialize, Debug, Clone, PartialEq, Eq)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct EnvVariable {
        pub(crate) name: String,
        pub(crate) value: String,
    }

    impl EnvVariable {
        pub(crate) fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
            Self {
                name: name.into(),
                value: value.into(),
            }
        }
    }

    #[derive(Serialize, Debug, Clone, PartialEq, Eq)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct McpServerStdio {
        pub(crate) name: String,
        pub(crate) command: PathBuf,
        pub(crate) args: Vec<String>,
        pub(crate) env: Vec<EnvVariable>,
    }

    impl McpServerStdio {
        pub(crate) fn new(name: impl Into<String>, command: impl Into<PathBuf>) -> Self {
            Self {
                name: name.into(),
                command: command.into(),
                args: Vec::new(),
                env: Vec::new(),
            }
        }

        pub(crate) fn args(mut self, args: Vec<String>) -> Self {
            self.args = args;
            self
        }

        pub(crate) fn env(mut self, env: Vec<EnvVariable>) -> Self {
            self.env = env;
            self
        }
    }

    #[derive(Serialize, Debug)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct NewSessionRequest<'a> {
        pub(crate) cwd: &'a Path,
        pub(crate) mcp_servers: &'a [McpServerStdio],
        #[serde(skip_serializing_if = "Option::is_none")]
        pub(crate) system_prompt: Option<&'a SystemPrompt>,
        #[serde(rename = "_meta", skip_serializing_if = "Option::is_none")]
        pub(crate) meta: Option<&'a Meta>,
    }

    #[derive(Serialize, Debug)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct LoadSessionRequest<'a> {
        pub(crate) cwd: &'a Path,
        pub(crate) session_id: &'a str,
        pub(crate) mcp_servers: &'a [McpServerStdio],
        #[serde(skip_serializing_if = "Option::is_none")]
        pub(crate) system_prompt: Option<&'a SystemPrompt>,
        #[serde(rename = "_meta", skip_serializing_if = "Option::is_none")]
        pub(crate) meta: Option<&'a Meta>,
    }

    #[derive(Serialize, Debug)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct ForkSessionRequest<'a> {
        pub(crate) session_id: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub(crate) cursor_id: Option<&'a str>,
        pub(crate) cwd: &'a Path,
        #[serde(skip_serializing_if = "<[_]>::is_empty")]
        pub(crate) mcp_servers: &'a [McpServerStdio],
        #[serde(skip_serializing_if = "Option::is_none")]
        pub(crate) system_prompt: Option<&'a SystemPrompt>,
        #[serde(rename = "_meta", skip_serializing_if = "Option::is_none")]
        pub(crate) meta: Option<&'a Meta>,
    }

    #[derive(Deserialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct NewSessionResponse {
        pub(crate) session_id: String,
        #[serde(default)]
        pub(crate) modes: Option<SessionModeState>,
        #[serde(default)]
        pub(crate) config_options: Option<Vec<SessionConfigOption>>,
    }

    pub(crate) type ForkSessionResponse = NewSessionResponse;

    #[derive(Deserialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct LoadSessionResponse {
        #[serde(default)]
        pub(crate) config_options: Option<Vec<SessionConfigOption>>,
        #[serde(default)]
        pub(crate) modes: Option<SessionModeState>,
    }

    #[derive(Serialize, Debug)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct SetSessionModeRequest<'a> {
        pub(crate) session_id: &'a str,
        pub(crate) mode_id: &'a str,
    }

    #[derive(Serialize, Debug)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct SetSessionConfigOptionRequest<'a> {
        pub(crate) session_id: &'a str,
        pub(crate) config_id: &'a str,
        pub(crate) value: &'a str,
    }

    #[derive(Serialize, Debug)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct PromptRequest {
        pub(crate) session_id: String,
        pub(crate) prompt: Vec<ContentBlock>,
    }

    #[derive(Serialize, Debug)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct CancelNotification {
        pub(crate) session_id: String,
    }
}

mod options {
    use serde::{Deserialize, Serialize};

    #[derive(Deserialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct PromptResponse {
        pub(crate) stop_reason: StopReason,
    }

    #[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    pub(crate) enum StopReason {
        EndTurn,
        MaxTokens,
        MaxTurnRequests,
        Refusal,
        Cancelled,
        #[serde(other)]
        Other,
    }

    #[derive(Deserialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct SessionModeState {
        pub(crate) current_mode_id: String,
        pub(crate) available_modes: Vec<SessionMode>,
    }

    impl SessionModeState {
        #[cfg(test)]
        pub(crate) fn new(
            current_mode_id: impl Into<String>,
            available_modes: Vec<SessionMode>,
        ) -> Self {
            Self {
                current_mode_id: current_mode_id.into(),
                available_modes,
            }
        }
    }

    #[derive(Deserialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct SessionMode {
        pub(crate) id: String,
        pub(crate) name: String,
        #[serde(default)]
        pub(crate) description: Option<String>,
    }

    impl SessionMode {
        #[cfg(test)]
        pub(crate) fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
            Self {
                id: id.into(),
                name: name.into(),
                description: None,
            }
        }

        #[cfg(test)]
        pub(crate) fn description(mut self, description: impl Into<String>) -> Self {
            self.description = Some(description.into());
            self
        }
    }

    #[derive(Deserialize, Serialize, Debug, Clone, PartialEq, Eq)]
    #[serde(rename_all = "snake_case")]
    pub(crate) enum SessionConfigOptionCategory {
        Mode,
        Model,
        ModelConfig,
        Speed,
        ThoughtLevel,
        #[serde(untagged)]
        Other(String),
    }

    #[derive(Deserialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct SessionConfigSelectOption {
        pub(crate) value: String,
        pub(crate) name: String,
        #[serde(default)]
        pub(crate) description: Option<String>,
    }

    impl SessionConfigSelectOption {
        #[cfg(test)]
        pub(crate) fn new(value: impl Into<String>, name: impl Into<String>) -> Self {
            Self {
                value: value.into(),
                name: name.into(),
                description: None,
            }
        }
    }

    #[derive(Deserialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct SessionConfigSelectGroup {
        pub(crate) options: Vec<SessionConfigSelectOption>,
    }

    #[derive(Deserialize, Debug, Clone)]
    #[serde(untagged)]
    pub(crate) enum SessionConfigSelectOptions {
        Ungrouped(Vec<SessionConfigSelectOption>),
        Grouped(Vec<SessionConfigSelectGroup>),
    }

    impl From<Vec<SessionConfigSelectOption>> for SessionConfigSelectOptions {
        fn from(options: Vec<SessionConfigSelectOption>) -> Self {
            Self::Ungrouped(options)
        }
    }

    #[derive(Deserialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct SessionConfigSelect {
        pub(crate) current_value: String,
        pub(crate) options: SessionConfigSelectOptions,
    }

    #[derive(Deserialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct SessionConfigBoolean {}

    impl SessionConfigBoolean {
        #[cfg(test)]
        pub(crate) fn new(_current_value: bool) -> Self {
            Self {}
        }
    }

    #[derive(Deserialize, Debug, Clone)]
    #[serde(tag = "type", rename_all = "snake_case")]
    pub(crate) enum SessionConfigKind {
        Select(SessionConfigSelect),
        Boolean(SessionConfigBoolean),
        #[serde(other)]
        Other,
    }

    #[derive(Deserialize, Debug, Clone)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct SessionConfigOption {
        pub(crate) id: String,
        pub(crate) name: String,
        #[serde(default)]
        pub(crate) description: Option<String>,
        #[serde(default)]
        pub(crate) category: Option<SessionConfigOptionCategory>,
        #[serde(flatten)]
        pub(crate) kind: SessionConfigKind,
    }

    impl SessionConfigOption {
        #[cfg(test)]
        pub(crate) fn new(
            id: impl Into<String>,
            name: impl Into<String>,
            kind: SessionConfigKind,
        ) -> Self {
            Self {
                id: id.into(),
                name: name.into(),
                description: None,
                category: None,
                kind,
            }
        }

        #[cfg(test)]
        pub(crate) fn select(
            id: impl Into<String>,
            name: impl Into<String>,
            current_value: impl Into<String>,
            options: impl Into<SessionConfigSelectOptions>,
        ) -> Self {
            Self::new(
                id,
                name,
                SessionConfigKind::Select(SessionConfigSelect {
                    current_value: current_value.into(),
                    options: options.into(),
                }),
            )
        }
    }
}

mod update {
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
}
