use clap::ValueEnum;
use serde::{Deserialize, Serialize};

/// The largest annotation body, in bytes.
pub const ANNOTATION_BODY_MAX: usize = 4096;
/// The most active annotations one thread holds.
pub const ANNOTATIONS_PER_THREAD_MAX: usize = 200;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
#[value(rename_all = "kebab-case")]
pub enum DiffScope {
    Uncommitted,
    Branch,
    Commit,
}

/// One review note on a line or a range. Line numbers are 1-based.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffNote {
    pub scope: DiffScope,
    #[doc = "The commit, when the scope is a commit."]
    pub rev: Option<String>,
    pub path: String,
    #[serde(default)]
    pub side: DiffSide,
    pub start: u32,
    pub end: u32,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
#[value(rename_all = "kebab-case")]
pub enum DiffSide {
    Old,
    #[default]
    New,
}

/// How an agent annotation is styled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
#[value(rename_all = "kebab-case")]
pub enum AnnotationKind {
    #[default]
    Note,
    Warn,
    Issue,
}

/// An agent's inline note attached to one side of a changed file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffAnnotation {
    pub id: String,
    pub scope: DiffScope,
    pub path: String,
    pub side: DiffSide,
    pub start: u32,
    pub end: u32,
    #[serde(default)]
    pub kind: AnnotationKind,
    pub body: String,
}

#[doc = "Formats notes as one user message."]
#[must_use]
pub fn format_notes(notes: &[DiffNote]) -> String {
    let mut text = String::from("Review notes\n");
    for note in notes {
        text.push_str("\nscope: ");
        text.push_str(match note.scope {
            DiffScope::Uncommitted => "uncommitted",
            DiffScope::Branch => "branch",
            DiffScope::Commit => "commit",
        });
        if let Some(rev) = &note.rev {
            text.push(' ');
            text.push_str(rev);
        }
        text.push_str("\nfile: ");
        text.push_str(&note.path);
        text.push_str(match note.side {
            DiffSide::Old => "\nside: old\nlines: ",
            DiffSide::New => "\nside: new\nlines: ",
        });
        text.push_str(&note.start.to_string());
        if note.end != note.start {
            text.push('-');
            text.push_str(&note.end.to_string());
        }
        text.push('\n');
        for line in note.text.trim_end().split('\n') {
            text.push_str("  ");
            text.push_str(line);
            text.push('\n');
        }
    }
    text
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffFile {
    pub path: String,
    pub old_path: Option<String>,
    pub added: u32,
    pub removed: u32,
    pub binary: bool,
    pub status: DiffStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoWorktree {
    pub path: std::path::PathBuf,
    pub branch: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "reason", rename_all = "camelCase")]
pub enum RepoNote {
    NoBase,
    Failed(String),
}

impl std::fmt::Display for RepoNote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoBase => f.write_str(
                "This repository has no base branch. Switch to Uncommitted to review its edits.",
            ),
            Self::Failed(reason) => write!(
                f,
                "Could not read the changes: {reason}. Check this repository or switch to Uncommitted."
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoChanges {
    pub name: String,
    pub worktree: std::path::PathBuf,
    pub worktrees: Vec<RepoWorktree>,
    pub files: Vec<DiffFile>,
    pub added: u32,
    pub removed: u32,
    pub base: Option<String>,
    #[serde(default)]
    pub note: Option<RepoNote>,
}

#[doc = "Changed files for one scope."]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffList {
    pub files: Vec<DiffFile>,
    pub added: u32,
    pub removed: u32,
    #[doc = "The base branch, when the scope is the branch."]
    pub base: Option<String>,
    /// Whether the folder is a git repository. A folder that is not has no changes to list.
    pub repository: bool,
    #[serde(default)]
    pub repos: Vec<RepoChanges>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffLineKind {
    Context,
    Add,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffHunk {
    pub old_start: u32,
    pub new_start: u32,
    pub lines: Vec<DiffLine>,
}

/// One file's patch and, when it fits, the whole new side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffFileView {
    pub path: String,
    /// Identity of both compared versions of this file.
    pub revision: String,
    pub binary: bool,
    /// The patch is too large to return line by line.
    pub truncated: bool,
    /// The new side is too large to return as text.
    pub too_large: bool,
    pub hunks: Vec<DiffHunk>,
    /// The new side's text, when the patch is too large to return as hunks.
    pub file: Option<String>,
    pub added: u32,
    pub removed: u32,
}

impl DiffFileView {
    /// A file with no patch: no revision, no hunks, and no changed lines.
    #[must_use]
    pub fn empty(path: &str) -> Self {
        Self {
            path: path.to_owned(),
            revision: String::new(),
            binary: false,
            truncated: false,
            too_large: false,
            hunks: Vec::new(),
            file: None,
            added: 0,
            removed: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffCommit {
    pub rev: String,
    pub summary: String,
}

/// A thread's folder, program and git state, as the Details panel shows them. Read locally; nothing is fetched.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadDetails {
    pub folder: std::path::PathBuf,
    pub environment: crate::EnvironmentProvider,
    pub program: String,
    /// `None` outside a git folder
    pub git: Option<GitDetails>,
    #[serde(default)]
    pub repos: Vec<ThreadRepo>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRepo {
    pub name: String,
    pub branch: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDetails {
    /// `None` on a detached HEAD
    pub branch: Option<String>,
    /// `None` when the repository has no base branch
    pub base: Option<BaseBranch>,
    /// The last few commits, newest first, with short revs
    pub commits: Vec<DiffCommit>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BaseBranch {
    pub name: String,
    pub ahead: u32,
    pub behind: u32,
}
