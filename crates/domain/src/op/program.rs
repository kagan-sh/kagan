use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ProjectId;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum ProgramOp {
    Discover {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<ProjectId>,
    },
    AcpCatalog,
    List {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project_id: Option<ProjectId>,
    },
    Save {
        name: String,
        line: String,
        #[serde(default)]
        acp: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<PathBuf>,
    },
    Rename {
        name: String,
        to: String,
    },
    Remove {
        name: String,
    },
    Pin {
        name: String,
        pinned: bool,
    },
}
