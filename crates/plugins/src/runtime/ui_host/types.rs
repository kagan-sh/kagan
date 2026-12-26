use std::collections::BTreeMap;

use kg_domain::{PluginId, ProjectId, ThreadId};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchColors {
    pub bg: String,
    pub sky: String,
    pub surface: String,
    pub sidebar: String,
    pub raised: String,
    pub hover: String,
    pub ink: String,
    pub muted: String,
    pub line: String,
    pub accent: String,
    pub action: String,
    pub action_ink: String,
    pub focus: String,
    pub needs: String,
    pub working: String,
    pub failed: String,
    pub idle: String,
    pub added: String,
    pub selection: String,
    pub input: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchTheme {
    pub id: String,
    pub mode: String,
    pub colors: WorkbenchColors,
    pub css_vars: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostContext {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) thread_id: Option<ThreadId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) project_id: Option<ProjectId>,
    pub(crate) focused: bool,
    pub(crate) theme: String,
    #[serde(skip)]
    pub(crate) props: BTreeMap<PluginId, Value>,
}
