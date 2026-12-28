use serde::{Deserialize, Serialize};

use crate::{EnvironmentId, ProjectId, ThreadId};

/// A project-folder branch change would move a checkout another unarchived thread still uses.
pub const FOLDER_IN_USE: &str = "Another thread is using this folder.";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum EnvironmentOp {
    Get { id: EnvironmentId },
    Restore { thread_id: ThreadId },
    Branches { project_id: ProjectId },
    Setup { project_id: ProjectId, rev: String },
    SetBase { id: EnvironmentId, base: String },
    Remove { id: EnvironmentId },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum EnvironmentSpec {
    ProjectDefault,
    /// The project folder, after checking out an existing branch or creating one.
    ProjectOn {
        branch: ProjectBranch,
    },
    Reuse {
        environment_id: EnvironmentId,
    },
    Worktree {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        base_branch: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
    },
    Personal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchList {
    /// The checked-out branch; None when HEAD is detached
    pub current: Option<String>,
    /// The commit HEAD points at, the base a worktree starts from when no branch is checked out
    pub head: Option<String>,
    pub names: Vec<String>,
    /// Why the project folder cannot change branches. None when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout_block: Option<String>,
}

/// What the setup file at a commit is. A link is never run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SetupFile {
    Link,
    Script,
}

/// A commit, and the setup script at it. `mode` is None when the commit has no setup file. `text` is
/// cut to the lines the Start screen shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinnedSetup {
    pub commit: String,
    pub mode: Option<SetupFile>,
    /// The first lines, for the collapsed line on the start screen.
    pub text: String,
    pub truncated: bool,
    /// The script, cut at the screen's character cap so the person can read what they approve.
    pub body: String,
    /// Whether `body` is shorter than the script, which the card must say.
    pub body_truncated: bool,
    /// The script's content hash, which a consent names.
    pub hash: Option<String>,
    /// The answer the window stored for this hash, when there is one.
    pub consent: Option<SetupConsent>,
}

/// The window's answer for one repository's setup script: run it for this content, or skip it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupConsent {
    pub hash: String,
    pub run: bool,
}

/// A branch to check out in the project folder, or the base of a branch to create there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ProjectBranch {
    Checkout { name: String },
    New { base: String },
}
