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

pub(super) use crate::kagan::review::model::AgentAnnotations;
pub(super) use crate::kagan::review::model::Drafts;
use crate::kagan::review::model::Review;

use text::renamed_from;

use gpui::actions;
use kg_domain::{DiffScope, ThreadId};

use super::Kagan;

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

pub(super) mod model;
mod open;
mod render;
pub(super) mod state;
fn change_position(review: &Review) -> String {
    match (review.hunks.len(), review.at) {
        (0, _) => "No line changes".to_owned(),
        (count, Some(at)) => format!("Change {} of {count}", at + 1),
        (count, None) => format!("{count} change{}", if count == 1 { "" } else { "s" }),
    }
}
