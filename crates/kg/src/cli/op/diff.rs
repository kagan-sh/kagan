use super::value::{AnnotationKind, DiffScope, DiffSide};
use clap::{Args, Subcommand};
use kg_domain::ThreadId;

#[derive(Clone, Debug, PartialEq, Eq, Args)]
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
    pub worktrees: Vec<std::path::PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Subcommand)]
pub enum DiffOp {
    /// Changed files in a scope
    List {
        #[command(flatten)]
        query: DiffQuery,
    },
    /// One file's diff and its new side
    Show {
        #[command(flatten)]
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

#[derive(Clone, Debug, PartialEq, Eq, Subcommand)]
pub enum PreviewOp {
    /// Show one file in the Preview tab
    Show {
        /// File to show. A relative name joins the thread's folder; without a thread it must be absolute
        path: String,
        /// Thread whose folder a relative path joins (defaults to `KG_THREAD_ID`)
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: Option<ThreadId>,
    },
    /// Read the bytes of an image Preview can show
    Image {
        /// File to read. A relative name joins the thread's folder; without a thread it must be absolute
        path: String,
        /// Thread whose folder a relative path joins (defaults to `KG_THREAD_ID`)
        #[arg(long, env = "KG_THREAD_ID")]
        thread_id: Option<ThreadId>,
    },
}

forward_struct! {
    DiffQuery => kg_domain::DiffQuery {
        thread_id,
        scope: into,
        base,
        rev,
        worktrees,
    }
}

forward_enum! {
    DiffOp => kg_domain::DiffOp {
        List { query: into };
        Show { query: into, path };
        Commits { thread_id };
        Open { thread_id, scope: map, base, rev, worktree, path, line, side: map };
        Annotate { thread_id, scope: into, path, line, end, side: into, kind: into, body };
        Annotations { thread_id, scope: map, path };
        Clear { thread_id, id, path, all };
    }
}

forward_enum! {
    PreviewOp => kg_domain::PreviewOp {
        Show { path, thread_id };
        Image { path, thread_id };
    }
}
