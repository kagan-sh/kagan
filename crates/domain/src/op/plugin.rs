use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{PluginId, ProjectId, ThreadId};

use super::ConfigOp;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum PluginOp {
    CancelInstall,
    Start,
    Cli {
        name: String,
        command: String,
        argv: Vec<String>,
        cwd: PathBuf,
        thread_id: Option<ThreadId>,
        project_id: Option<ProjectId>,
    },
    Command {
        id: PluginId,
        command: String,
        thread_id: Option<ThreadId>,
        project_id: Option<ProjectId>,
    },
    New {
        name: String,
        dir: Option<PathBuf>,
    },
    Check {
        path: PathBuf,
    },
    Share {
        path: PathBuf,
    },
    Reload {
        id: PluginId,
        thread_id: Option<ThreadId>,
    },
    Dev {
        path: PathBuf,
        thread_id: Option<ThreadId>,
    },
    Logs {
        id: PluginId,
        #[serde(skip)]
        follow: bool,
        after: Option<u64>,
    },
    Types {
        path: PathBuf,
    },
    List,
    Remove {
        id: PluginId,
        #[serde(default)]
        thread_id: Option<ThreadId>,
    },
    Install {
        source: String,
        plugin: Option<String>,
        thread_id: Option<ThreadId>,
    },
    Update {
        target: UpdateTarget,
        thread_id: Option<ThreadId>,
    },
    Outdated,
    Enable {
        id: PluginId,
    },
    Disable {
        id: PluginId,
    },
    Rail {
        id: PluginId,
        action: RailAction,
    },
    Config {
        id: PluginId,
        op: ConfigOp,
        thread_id: Option<ThreadId>,
    },
}

// `sockaddr_un.sun_path` holds the path and NUL (108 bytes on Linux, 104 on macOS).
#[cfg(unix)]
pub const SOCKET_PATH_MAX: usize = if cfg!(target_os = "linux") { 107 } else { 103 };

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RailAction {
    Hide,
    Show,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateTarget {
    One(PluginId),
    All,
}

/// A git plugin whose ref names a newer commit than the one kagan installed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutdatedPlugin {
    pub id: PluginId,
    pub name: String,
    pub current: String,
    pub latest: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::PluginOp;

    #[test]
    fn an_update_names_one_plugin_or_all_and_never_both() {
        let all: PluginOp =
            serde_json::from_value(json!({ "update": { "target": "all", "threadId": null } }))
                .unwrap();
        assert!(matches!(all, PluginOp::Update { .. }));
        let both = serde_json::from_value::<PluginOp>(
            json!({ "update": { "id": "echo", "all": true, "threadId": null } }),
        );
        assert!(both.is_err(), "an id and all were both accepted");
        let neither = serde_json::from_value::<PluginOp>(
            json!({ "update": { "id": null, "all": false, "threadId": null } }),
        );
        assert!(neither.is_err(), "neither an id nor all was accepted");
    }
}
