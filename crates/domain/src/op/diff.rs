use clap::{Args, Subcommand, ValueEnum};
use serde::{Deserialize, Serialize};

use crate::{AnnotationKind, DiffSide, ThreadId};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
#[value(rename_all = "kebab-case")]
pub enum DiffScope {
    Uncommitted,
    Branch,
    Commit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Args)]
#[serde(rename_all = "camelCase")]
pub struct DiffQuery {
    #[arg(env = "KG_THREAD_ID")]
    pub thread_id: ThreadId,
    #[arg(long, value_enum)]
    pub scope: DiffScope,
    #[arg(long)]
    pub base: Option<String>,
    #[arg(long)]
    pub rev: Option<String>,
    #[arg(long = "worktree", value_name = "PATH")]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Subcommand)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum DiffOp {
    /// Changed files in a scope
    List {
        #[command(flatten)]
        #[serde(flatten)]
        query: DiffQuery,
    },
    /// One file's diff and its new side
    Show {
        #[command(flatten)]
        #[serde(flatten)]
        query: DiffQuery,
        path: String,
    },
    /// Commits that can be reviewed, newest first
    Commits {
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
    },
    #[command(about = "Open the Changes/Review view in the window")]
    Open {
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
        #[arg(long, value_enum)]
        scope: Option<DiffScope>,
        #[arg(long)]
        base: Option<String>,
        #[arg(long)]
        rev: Option<String>,
        #[arg(long = "worktree", value_name = "PATH")]
        worktree: Option<std::path::PathBuf>,
        path: Option<String>,
        #[arg(long)]
        line: Option<u32>,
        #[arg(long, value_enum)]
        side: Option<DiffSide>,
    },
    #[command(about = "Attach an inline annotation to a diff line or range")]
    Annotate {
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
        #[arg(long, value_enum, default_value = "uncommitted")]
        scope: DiffScope,
        path: String,
        #[arg(long)]
        line: u32,
        #[arg(long)]
        end: Option<u32>,
        #[arg(long, value_enum, default_value = "new")]
        side: DiffSide,
        #[arg(long, value_enum, default_value = "note")]
        kind: AnnotationKind,
        body: String,
    },
    #[command(about = "List active agent annotations")]
    Annotations {
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
        #[arg(long, value_enum)]
        scope: Option<DiffScope>,
        path: Option<String>,
    },
    #[command(about = "Remove agent annotations by id, path or all")]
    Clear {
        #[arg(env = "KG_THREAD_ID")]
        thread_id: ThreadId,
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        all: bool,
    },
}
