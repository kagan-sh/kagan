mod actions;
mod annotations;
mod comment;
mod lines;
mod page;
mod rows;
mod search;
mod split;
mod syntax;
#[cfg(test)]
pub(crate) mod tests;
mod text;
pub(super) mod tree;

pub(super) use annotations::AgentAnnotations;
pub(super) use comment::Drafts;

use rows::{ReviewRow, SplitRow};
use text::renamed_from;

use std::collections::BTreeSet;

use gpui::{AnyWindowHandle, Entity, FocusHandle, ScrollHandle, Subscription, Task, actions};
use kg_domain::{DiffScope, DiffSide, ThreadId};
use kg_kit::component::input::InputState;

use super::{Kagan, ThreadKey};

pub(crate) const CONTEXT: &str = "Review";
// A comment's box: deeper than the patch, so its own typing and arrows keep their keys.
pub(crate) const DRAFT: &str = "CommentDraft";

actions!(
    review,
    [
        CloseReview,
        NextChange,
        PrevChange,
        FindInDiff,
        NextMatch,
        PrevMatch,
        NextFile,
        PrevFile,
        ToggleViewed,
        ToggleWrap,
        ToggleSplit,
        SendReview,
        NextLine,
        PrevLine,
        ExtendNextLine,
        ExtendPrevLine,
        AddComment
    ]
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    File,
    Files,
}

pub(super) struct Review {
    pub(super) key: Option<ThreadKey>,
    pub(super) thread: ThreadId,
    pub(super) scope: DiffScope,
    pub(super) path: String,
    pub(super) repo: Option<String>,
    pub(super) worktree: Option<std::path::PathBuf>,
    window: AnyWindowHandle,
    search: Entity<InputState>,
    _search_watch: Subscription,
    match_at: Option<usize>,
    match_row: Option<usize>,
    searching: Option<()>,
    selecting: Option<()>,
    focus: FocusHandle,
    pub(super) renamed_from: Option<String>,
    notice: Option<String>,
    hunks: Vec<u32>,
    at: Option<usize>,
    // Unchanged text must not reset the editor's cursor during a poll.
    pub(super) shown: String,
    revision: String,
    pub(super) loading: bool,
    load: Task<()>,
    pub(super) generation: u64,
    pub(super) rows: Vec<ReviewRow>,
    split: Vec<SplitRow>,
    syntax: syntax::Syntax,
    syntax_revision: String,
    expanded: BTreeSet<u32>,
    filter: Entity<InputState>,
    _filter_watch: Subscription,
    tree: bool,
    // The file list's column: drawn until the person hides it from the review's `…`.
    pub(super) tree_shown: bool,
    pane: Pane,
    collapsed: BTreeSet<String>,
    tree_focus: Option<String>,
    pub(super) draft: Option<usize>,
    drag: Option<(kg_domain::DiffSide, u32)>,
    // The line the keyboard last moved to, and where a range started.
    pub(super) cursor: Option<(kg_domain::DiffSide, u32)>,
    pub(super) anchor: Option<(kg_domain::DiffSide, u32)>,
    pub(super) pending_scroll: Option<(DiffSide, u32)>,
    scroll: ScrollHandle,
}

struct ReadExpect {
    generation: u64,
    thread: ThreadId,
    scope: DiffScope,
    path: String,
    worktree: Option<std::path::PathBuf>,
}

impl Review {
    pub(super) fn clear_syntax(&mut self) {
        self.syntax.clear();
        self.syntax_revision.clear();
    }

    pub(super) fn retarget(
        &mut self,
        scope: DiffScope,
        path: String,
        renamed_from: Option<String>,
        draft: Option<usize>,
    ) {
        self.scope = scope;
        self.path = path;
        self.renamed_from = renamed_from;
        self.draft = draft;
        self.shown.clear();
        self.rows.clear();
        self.split.clear();
        self.cursor = None;
        self.anchor = None;
        self.pending_scroll = None;
        self.clear_syntax();
        self.expanded.clear();
        self.loading = false;
        self.generation = self.generation.wrapping_add(1);
    }
}

mod open;
mod render;
mod state;
fn change_position(review: &Review) -> String {
    match (review.hunks.len(), review.at) {
        (0, _) => "No line changes".to_owned(),
        (count, Some(at)) => format!("Change {} of {count}", at + 1),
        (count, None) => format!("{count} change{}", if count == 1 { "" } else { "s" }),
    }
}
