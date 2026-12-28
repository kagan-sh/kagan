use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ProjectId;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum ProjectOp {
    List,
    Get {
        id: ProjectId,
    },
    Add {
        path: PathBuf,
    },
    Remove {
        id: ProjectId,
    },
    SetProgram {
        id: ProjectId,
        program: Option<String>,
    },
    Reorder {
        id: ProjectId,
        before: Option<ProjectId>,
    },
}
