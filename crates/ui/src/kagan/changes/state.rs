use crate::kagan::{ThreadKey, throttle::Throttle};
use gpui::{App, Hsla, actions};
use gpui::{Entity, FocusHandle, Subscription, Task};
use kg_domain::{DiffFile, DiffScope, DiffStatus, RepoNote, RepoWorktree, ThreadId};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::menu::PopupMenu;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

pub(super) const SCOPES: [(DiffScope, &str, &str); 3] = [
    (
        DiffScope::Uncommitted,
        "Uncommitted",
        "changes-scope-uncommitted",
    ),
    (DiffScope::Branch, "Branch", "changes-scope-branch"),
    (DiffScope::Commit, "Last commit", "changes-scope-commit"),
];

#[derive(Clone, PartialEq, Eq)]
pub(in crate::kagan) struct Section {
    pub(in crate::kagan) name: String,
    pub(in crate::kagan) worktree: Option<PathBuf>,
    pub(in crate::kagan) worktrees: Vec<RepoWorktree>,
    pub(in crate::kagan) files: Vec<DiffFile>,
    pub(in crate::kagan) added: u32,
    pub(in crate::kagan) removed: u32,
    pub(in crate::kagan) note: Option<RepoNote>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadState {
    Idle,
    Reading,
    Reload,
}

pub(in crate::kagan) struct Changes {
    pub(in crate::kagan) key: Option<ThreadKey>,
    pub(in crate::kagan) scope: DiffScope,
    pub(in crate::kagan) base: Option<String>,
    pub(in crate::kagan) rev: Option<String>,
    pub(in crate::kagan) worktree: Option<PathBuf>,
    pub(in crate::kagan) sections: Vec<Section>,
    pub(in crate::kagan) single: bool,
    pub(in crate::kagan) repository: bool,
    pub(in crate::kagan) error: Option<String>,
    pub(in crate::kagan) selected: Option<String>,
    pub(in crate::kagan) viewed: BTreeMap<String, String>,
    pub(in crate::kagan) viewed_snapshot: BTreeMap<String, (DiffStatus, u32, u32)>,
    pub(in crate::kagan) viewed_checking: Option<bool>,
    pub(in crate::kagan) viewed_check: Task<()>,
    // Reusing handles across list reloads preserves keyboard focus.
    pub(super) focus: BTreeMap<String, FocusHandle>,
    pub(super) folded: BTreeSet<String>,
    pub(in crate::kagan) menu: Option<(String, Entity<PopupMenu>, Subscription)>,
    pub(super) loading: LoadState,
    pub(super) load: Task<()>,
    pub(super) badge_thread: Option<ThreadId>,
    pub(super) badge: Throttle,
    pub(super) views: Throttle,
}

actions!(changes, [ActivateChange]);

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FileRef {
    pub(in crate::kagan) repo: Option<String>,
    pub(in crate::kagan) worktree: Option<PathBuf>,
    pub(in crate::kagan) path: String,
}

pub(crate) fn note_color(note: &RepoNote, cx: &App) -> Hsla {
    match note {
        RepoNote::NoBase => cx.theme().muted_foreground,
        RepoNote::Failed(_) => cx.theme().danger,
    }
}
