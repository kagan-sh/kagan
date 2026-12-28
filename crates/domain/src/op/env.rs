use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{ProjectId, ThreadId};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum EnvOp {
    List {
        project_id: Option<ProjectId>,
    },
    Set {
        name: String,
        project_id: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_id: Option<ThreadId>,
    },
    Remove {
        name: String,
        project_id: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_id: Option<ThreadId>,
    },
}

// A value may be a secret, so a debug print never shows it.
impl fmt::Debug for EnvOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::List { project_id } => f
                .debug_struct("List")
                .field("project_id", project_id)
                .finish(),
            Self::Set {
                name,
                project_id,
                value,
                ..
            } => f
                .debug_struct("Set")
                .field("name", name)
                .field("project_id", project_id)
                .field("value", &value.as_ref().map(|_| "<hidden>"))
                .finish(),
            Self::Remove {
                name, project_id, ..
            } => f
                .debug_struct("Remove")
                .field("name", name)
                .field("project_id", project_id)
                .finish(),
        }
    }
}
