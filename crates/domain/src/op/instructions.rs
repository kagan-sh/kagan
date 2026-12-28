use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ProjectId;

/// Bytes one rules file may hold: the global file, and each project's file, each up to this.
pub const INSTRUCTIONS_MAX: usize = 16 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum InstructionsOp {
    Get {
        project: Option<ProjectId>,
    },
    Set {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<PathBuf>,
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<String>,
    },
    Clear {
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected: Option<String>,
    },
}
