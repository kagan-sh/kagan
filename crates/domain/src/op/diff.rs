use serde::{Deserialize, Serialize};

use crate::{AnnotationKind, DiffScope, DiffSide, ThreadId};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffQuery {
    pub thread_id: ThreadId,
    pub scope: DiffScope,
    pub base: Option<String>,
    pub rev: Option<String>,
    #[serde(default)]
    pub worktrees: Vec<std::path::PathBuf>,
}

impl DiffQuery {
    #[must_use]
    pub fn new(thread_id: ThreadId, scope: DiffScope) -> Self {
        Self {
            thread_id,
            scope,
            base: None,
            rev: (scope == DiffScope::Commit).then(|| "HEAD".to_owned()),
            worktrees: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum DiffOp {
    List {
        #[serde(flatten)]
        query: DiffQuery,
    },
    Show {
        #[serde(flatten)]
        query: DiffQuery,
        path: String,
    },
    Commits {
        thread_id: ThreadId,
    },
    Open {
        thread_id: ThreadId,
        scope: Option<DiffScope>,
        base: Option<String>,
        rev: Option<String>,
        worktree: Option<std::path::PathBuf>,
        path: Option<String>,
        line: Option<u32>,
        side: Option<DiffSide>,
    },
    Annotate {
        thread_id: ThreadId,
        scope: DiffScope,
        path: String,
        line: u32,
        end: Option<u32>,
        side: DiffSide,
        kind: AnnotationKind,
        body: String,
    },
    Annotations {
        thread_id: ThreadId,
        scope: Option<DiffScope>,
        path: Option<String>,
    },
    Clear {
        thread_id: ThreadId,
        id: Option<String>,
        path: Option<String>,
        all: bool,
    },
}
