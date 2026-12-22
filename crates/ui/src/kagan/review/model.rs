use crate::kagan::review::syntax::Syntax;
use crate::kagan::{
    ThreadKey,
    review::rows::{ReviewRow, SplitRow},
};
use gpui::{AnyWindowHandle, Entity, FocusHandle, ScrollHandle, Subscription, Task};
use kg_domain::{DiffAnnotation, DiffNote, DiffScope, DiffSide, ThreadId};
use kg_kit::component::input::{InputState, TextareaState};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pane {
    File,
    Files,
}

pub(in crate::kagan) struct Review {
    pub(in crate::kagan) key: Option<ThreadKey>,
    pub(in crate::kagan) thread: ThreadId,
    pub(in crate::kagan) scope: DiffScope,
    pub(in crate::kagan) path: String,
    pub(in crate::kagan) repo: Option<String>,
    pub(in crate::kagan) worktree: Option<std::path::PathBuf>,
    pub(super) window: AnyWindowHandle,
    pub(super) search: Entity<InputState>,
    pub(super) _search_watch: Subscription,
    pub(super) match_at: Option<usize>,
    pub(super) match_row: Option<usize>,
    pub(super) searching: Option<()>,
    pub(super) selecting: Option<()>,
    pub(super) focus: FocusHandle,
    pub(in crate::kagan) renamed_from: Option<String>,
    pub(super) notice: Option<String>,
    pub(super) hunks: Vec<u32>,
    pub(super) at: Option<usize>,
    // Unchanged text must not reset the editor's cursor during a poll.
    pub(in crate::kagan) shown: String,
    pub(super) revision: String,
    pub(in crate::kagan) loading: bool,
    pub(super) load: Task<()>,
    pub(in crate::kagan) generation: u64,
    pub(in crate::kagan) rows: Vec<ReviewRow>,
    pub(super) split: Vec<SplitRow>,
    pub(super) syntax: Syntax,
    pub(super) syntax_revision: String,
    pub(super) expanded: BTreeSet<u32>,
    pub(super) filter: Entity<InputState>,
    pub(super) _filter_watch: Subscription,
    pub(super) tree: bool,
    // The file list's column: drawn until the person hides it from the review's `…`.
    pub(in crate::kagan) tree_shown: bool,
    pub(super) pane: Pane,
    pub(super) collapsed: BTreeSet<String>,
    pub(super) tree_focus: Option<String>,
    pub(in crate::kagan) draft: Option<usize>,
    pub(super) drag: Option<(kg_domain::DiffSide, u32)>,
    // The line the keyboard last moved to, and where a range started.
    pub(in crate::kagan) cursor: Option<(kg_domain::DiffSide, u32)>,
    pub(in crate::kagan) anchor: Option<(kg_domain::DiffSide, u32)>,
    pub(in crate::kagan) pending_scroll: Option<(DiffSide, u32)>,
    pub(super) scroll: ScrollHandle,
}

#[derive(Default)]
pub(in crate::kagan) struct Drafts(pub(super) BTreeMap<ThreadId, Notes>);

#[derive(Default)]
pub(super) struct Notes {
    pub(super) saved: Vec<DiffNote>,
    pub(super) discarded: Vec<DiffNote>,
    pub(super) pending: Vec<Draft>,
}

pub(super) struct Draft {
    pub(super) input: gpui::Entity<TextareaState>,
    pub(super) _watch: Subscription,
    pub(super) note: DiffNote,
}

#[derive(Default)]
pub(in crate::kagan) struct AgentAnnotations {
    pub(super) by_thread: BTreeMap<ThreadId, ThreadAnnotations>,
    pub(super) next: u64,
}

#[derive(Default)]
pub(super) struct ThreadAnnotations {
    pub(super) annotations: Vec<DiffAnnotation>,
    pub(super) by_file: HashMap<DiffScope, HashMap<String, FileAnnotations>>,
}

#[derive(Default)]
pub(super) struct FileAnnotations {
    pub(super) count: usize,
    pub(super) by_line: HashMap<(DiffSide, u32), Vec<usize>>,
}
