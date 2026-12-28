use serde::{Deserialize, Serialize};

use crate::{SectionId, ThreadId};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum SectionOp {
    Create {
        name: String,
        thread_id: Option<ThreadId>,
    },
    Rename {
        id: SectionId,
        name: String,
    },
    Delete {
        id: SectionId,
    },
    File {
        thread_id: ThreadId,
        section_id: Option<SectionId>,
    },
}
