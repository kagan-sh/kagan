use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{SavedPromptId, ThreadId};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum SavedPromptOp {
    Add {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<PathBuf>,
    },
    Edit {
        id: SavedPromptId,
        title: String,
        body: String,
    },
    Search {
        text: String,
    },
    Star {
        id: SavedPromptId,
        starred: bool,
    },
    Delete {
        id: SavedPromptId,
    },
    Send {
        id: SavedPromptId,
        thread_id: ThreadId,
    },
}
