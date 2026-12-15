use std::path::PathBuf;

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
pub(crate) struct NewSessionRequest {
    pub(crate) cwd: PathBuf,
    pub(crate) mcp_servers: Vec<McpServerStdio>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) system_prompt: Option<SystemPrompt>,
    #[serde(rename = "_meta", skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Meta>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LoadSessionRequest {
    pub(crate) session_id: String,
    pub(crate) cwd: PathBuf,
    pub(crate) mcp_servers: Vec<McpServerStdio>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) system_prompt: Option<SystemPrompt>,
    #[serde(rename = "_meta", skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Meta>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ForkSessionRequest {
    pub(crate) session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cursor_id: Option<String>,
    pub(crate) cwd: PathBuf,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) mcp_servers: Vec<McpServerStdio>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) system_prompt: Option<SystemPrompt>,
    #[serde(rename = "_meta", skip_serializing_if = "Option::is_none")]
    pub(crate) meta: Option<Meta>,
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

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ForkSessionResponse {
    pub(crate) session_id: String,
    #[serde(default)]
    pub(crate) modes: Option<SessionModeState>,
    #[serde(default)]
    pub(crate) config_options: Option<Vec<SessionConfigOption>>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LoadSessionResponse {
    #[serde(default)]
    pub(crate) modes: Option<SessionModeState>,
    #[serde(default)]
    pub(crate) config_options: Option<Vec<SessionConfigOption>>,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetSessionModeRequest {
    pub(crate) session_id: String,
    pub(crate) mode_id: String,
}

impl SetSessionModeRequest {
    pub(crate) fn new(session_id: impl Into<String>, mode_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            mode_id: mode_id.into(),
        }
    }
}

#[derive(Serialize, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum SessionConfigOptionValue {
    ValueId { value: String },
}

impl SessionConfigOptionValue {
    pub(crate) fn value_id(value: impl Into<String>) -> Self {
        Self::ValueId {
            value: value.into(),
        }
    }
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SetSessionConfigOptionRequest {
    pub(crate) session_id: String,
    pub(crate) config_id: String,
    #[serde(flatten)]
    pub(crate) value: SessionConfigOptionValue,
}

impl SetSessionConfigOptionRequest {
    pub(crate) fn new(
        session_id: impl Into<String>,
        config_id: impl Into<String>,
        value: SessionConfigOptionValue,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            config_id: config_id.into(),
            value,
        }
    }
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
