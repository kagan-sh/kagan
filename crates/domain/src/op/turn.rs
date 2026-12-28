use serde::{Deserialize, Serialize};

use crate::ThreadId;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum TurnOp {
    Start { id: ThreadId },
    End { id: ThreadId },
}
