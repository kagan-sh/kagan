use serde::{Deserialize, Serialize};

use crate::{ThreadId, Timestamp};

/// One thing a parent thread is owed about a child: its reply ended, it asked the person, it
/// failed, or its program exited. A parent reads these from its inbox; a terminal parent is also
/// typed a line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChildOutcome {
    pub thread_id: ThreadId,
    pub title: String,
    pub outcome: ChildOutcomeKind,
    /// The agent's own words for a failure, the exit code, or the question's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChildOutcomeKind {
    Done,
    Asked,
    Failed,
    Exited,
}

impl ChildOutcomeKind {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Asked => "asked",
            Self::Failed => "failed",
            Self::Exited => "exited",
        }
    }
}
