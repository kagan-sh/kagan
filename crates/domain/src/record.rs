use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    EnvironmentId, PendingInteractionId, PluginId, ProjectId, SavedPromptId, SectionId, ThreadId,
    ThreadNotify, Timestamp,
};

/// The start of a plugin source that is a git address: `git:<url>@<ref>`.
pub const GIT_SOURCE: &str = "git:";

#[must_use]
pub fn is_git_source(source: &str) -> bool {
    source.starts_with(GIT_SOURCE)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectKind {
    Standard,
    Personal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvironmentStatus {
    Creating,
    Provisioning,
    Ready,
    Error,
    Destroyed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvironmentProvider {
    Project,
    Worktree,
    Personal,
}

impl EnvironmentProvider {
    /// Kagan created the folder. A worktree is removed after its last thread is archived; a personal folder stays until Delete removes it.
    #[must_use]
    pub fn managed(self) -> bool {
        matches!(self, Self::Worktree | Self::Personal)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThreadStatus {
    Pending,
    Idle,
    Starting,
    Active,
    Stopping,
    Error,
}

impl ThreadStatus {
    #[must_use]
    pub fn running(self) -> bool {
        matches!(self, Self::Starting | Self::Active | Self::Stopping)
    }

    #[must_use]
    pub fn live(self) -> bool {
        matches!(self, Self::Starting | Self::Active)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Link {
    /// A pty: the program draws its own screen.
    #[default]
    Terminal,
    /// The agent protocol on the program's stdin and stdout; the center shows the transcript.
    Acp,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    #[default]
    Visible,
    Hidden,
}

/// A thread whose title or kept terminal lines hold the searched text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub thread_id: ThreadId,
    pub title: String,
    pub project_id: ProjectId,
    pub project: String,
    pub archived: bool,
    /// The last kept line that holds the text; none when only the title does.
    pub snippet: Option<Snippet>,
}

/// One kept terminal line around the match, and how many lines to scroll back to show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snippet {
    pub text: String,
    pub scroll: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: ProjectId,
    pub kind: ProjectKind,
    pub name: String,
    pub path: PathBuf,
    pub git_remote_url: Option<String>,
    /// Rank among standard projects; Personal stays last regardless.
    #[serde(default)]
    pub sort: i64,
    /// The command line a new thread here starts with, when it is installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
}

pub fn order_sidebar_projects(projects: &mut [Project]) {
    projects.sort_by(|left, right| {
        let personal = |project: &Project| u8::from(matches!(project.kind, ProjectKind::Personal));
        personal(left)
            .cmp(&personal(right))
            .then_with(|| left.sort.cmp(&right.sort))
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.id.0.cmp(&right.id.0))
    });
}

/// Newest first, then by id, so two threads created in the same tick keep one order.
#[must_use]
pub fn newest_first(left: &Thread, right: &Thread) -> Ordering {
    right
        .created_at
        .cmp(&left.created_at)
        .then_with(|| right.id.cmp(&left.id))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Environment {
    pub id: EnvironmentId,
    pub project_id: ProjectId,
    pub path: PathBuf,
    pub status: EnvironmentStatus,
    pub provider: EnvironmentProvider,
    pub branch: Option<String>,
    pub base_branch: Option<String>,
    pub retire_at: Option<Timestamp>,
    /// The reason a removal is refused. Nothing else sets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThreadMark {
    #[default]
    None,
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: ThreadId,
    pub project_id: ProjectId,
    pub environment_id: Option<EnvironmentId>,
    pub title: String,
    /// A socket rename leaves a locked title unchanged and fails. Any other rename still replaces it.
    pub title_locked: bool,
    pub provider: String,
    /// What runs the provider: a terminal, or its own ACP connection. Fixed when the thread starts.
    pub link: Link,
    pub status: ThreadStatus,
    pub visibility: Visibility,
    pub parent_thread_id: Option<ThreadId>,
    /// The parent is not told when this thread's turn ends, asks the person, exits or fails.
    #[serde(default)]
    pub quiet: bool,
    /// This thread's own notification level; `Default` follows the global one.
    #[serde(default)]
    pub notify: ThreadNotify,
    pub lifecycle_owner_thread_id: Option<ThreadId>,
    pub section_id: Option<SectionId>,
    pub pinned: bool,
    pub last_read_at: Option<Timestamp>,
    pub latest_attention_at: Timestamp,
    pub mark: ThreadMark,
    pub archived_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Thread {
    #[must_use]
    pub fn unread(&self) -> bool {
        self.last_read_at
            .is_none_or(|read| self.latest_attention_at > read)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRuntime {
    pub busy: bool,
    pub resting: bool,
    pub ended: bool,
    pub recovery: Option<String>,
    pub end_line: Option<String>,
    pub stopped_line: Option<String>,
    pub queued: usize,
    pub extras: Vec<u32>,
    pub forks: usize,
}

/// `id` first, then every thread archived with it: the ones nested under it in the sidebar and
/// the ones whose lifecycle owner is already in the list.
#[must_use]
pub fn leaving_thread_ids(threads: &[Thread], id: &ThreadId) -> Vec<ThreadId> {
    let mut placed = BTreeSet::from([id.clone()]);
    let mut ids = vec![id.clone()];
    loop {
        let mut progressed = false;
        for thread in threads {
            if placed.contains(&thread.id) {
                continue;
            }
            let below = thread
                .parent_thread_id
                .as_ref()
                .is_some_and(|parent| placed.contains(parent))
                || thread
                    .lifecycle_owner_thread_id
                    .as_ref()
                    .is_some_and(|owner| placed.contains(owner));
            if below {
                placed.insert(thread.id.clone());
                ids.push(thread.id.clone());
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }
    ids
}

/// Visible, unarchived threads archived with `id`.
/// A hidden or archived thread is not counted, and still links its visible descendants.
#[must_use]
pub fn archive_span(threads: &[Thread], id: &ThreadId) -> usize {
    let leaving = leaving_thread_ids(threads, id);
    threads
        .iter()
        .filter(|thread| {
            thread.id != *id
                && leaving.contains(&thread.id)
                && thread.archived_at.is_none()
                && thread.visibility == Visibility::Visible
        })
        .count()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub id: SectionId,
    pub name: String,
}

/// Stored text the person can send. Not a question waiting for an answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedPrompt {
    pub id: SavedPromptId,
    pub title: String,
    pub body: String,
    pub starred: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingInteraction {
    pub id: PendingInteractionId,
    pub thread_id: ThreadId,
    pub title: String,
    pub options: Vec<InteractionOption>,
    /// Set for `threads.ask` (even when empty): the host may draw a popup. Absent for
    /// install, delete, and other person-only approvals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<AskField>>,
    /// The card's parts for an approval: where the code comes from, what it may do and the
    /// caution. Absent for a question, and for an approval that is only its title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<ApprovalDetail>,
    /// The card offers an `Other` row that answers with typed text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub other: bool,
    pub created_at: Timestamp,
}

/// The parts of an approval card under its question. The card draws each on its own line, so the
/// person reads where a plugin comes from and what it may do before allowing it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalDetail {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// A folder the person can point at. The card cuts it from its start and keeps it whole in
    /// the tooltip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub powers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caution: Option<String>,
}

impl PendingInteraction {
    /// Whether the person answers it in the chat's card: an approval, not a `threads.ask` question.
    #[must_use]
    pub fn is_permission(&self) -> bool {
        self.fields.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InteractionOption {
    pub id: String,
    pub label: String,
    /// One line under the label on a card, when the asker gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<OptionRole>,
}

/// What an option does, for the host to draw: the primary choice is filled, the safe choice takes
/// focus when there is no primary, and the destructive one is drawn as a danger.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OptionRole {
    Primary,
    Safe,
    Destructive,
}

/// The longest text an ask field or answer holds, in characters.
pub const ASK_TEXT_MAX_CHARS: usize = 4096;

impl InteractionOption {
    /// The answer that lets a permission question proceed.
    pub const APPROVE: &str = "approve";
    /// The answer that cancels a permission question.
    pub const DECLINE: &str = "decline";
    /// The answer a card's Cancel resolves a question as.
    pub const CANCEL: &str = "cancel";
    /// The answer a card's Other row resolves, with its words in the `other` field.
    pub const OTHER: &str = "other";
}

/// One host-drawn control on an ask.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AskField {
    String {
        id: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placeholder: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<String>,
    },
    Boolean {
        id: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<bool>,
    },
    Number {
        id: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<i64>,
    },
    Select {
        id: String,
        label: String,
        choices: Vec<InteractionOption>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        default: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        required: bool,
    },
}

impl AskField {
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::String { id, .. }
            | Self::Boolean { id, .. }
            | Self::Number { id, .. }
            | Self::Select { id, .. } => id,
        }
    }

    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Self::String { label, .. }
            | Self::Boolean { label, .. }
            | Self::Number { label, .. }
            | Self::Select { label, .. } => label,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sidebar {
    pub projects: Vec<Project>,
    pub sections: Vec<Section>,
    pub threads: Vec<Thread>,
}

impl Sidebar {
    #[must_use]
    pub fn new(projects: Vec<Project>, sections: Vec<Section>, threads: Vec<Thread>) -> Self {
        let mut projects = projects;
        order_sidebar_projects(&mut projects);
        let mut threads: Vec<Thread> = threads
            .into_iter()
            .filter(|thread| {
                thread.visibility == Visibility::Visible && thread.archived_at.is_none()
            })
            .collect();
        threads.sort_by(newest_first);
        Self {
            projects,
            sections,
            threads,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// One plugin in an index file, as `kg plugin share` prints it. `source` is what
/// `kg plugin install` takes, and `plugin` its `--plugin`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IndexEntry {
    pub name: String,
    pub description: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
}

/// A plugin an index lists: `index` is the name the index gives itself, and `location` its
/// address without a password.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub index: String,
    pub location: String,
    pub name: String,
    pub description: String,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
}

/// `approved` holds the powers, the folder settings, and the folder chosen for each;
/// the plugins crate owns its shape. `commit` is set for git installs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plugin {
    pub id: PluginId,
    pub root: PathBuf,
    pub source: String,
    pub commit: Option<String>,
    pub enabled: bool,
    pub approved: Value,
    /// The skill folders the manifest names, relative to `root`. Stored with the record.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<PathBuf>,
    /// Why the plugin did not start. Filled when plugins are listed; never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

/// What a plugin's log file holds, as its recent lines are counted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LogCounts {
    Missing,
    Unreadable,
    Counted { warn: u32, error: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginLog {
    pub id: PluginId,
    pub counts: LogCounts,
}

/// One `kg` command a running plugin provides. `usage` is the manifest's text, when it has one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCommand {
    pub plugin: PluginId,
    pub group: String,
    pub command: String,
    pub usage: Option<String>,
}
