use super::text::renamed_from;

use gpui::{Context, Window};

use crate::kagan::Kagan;

impl Kagan {
    pub(in crate::kagan) fn close_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(review) = self.screen.review_mut()
            && review.selecting.take().is_some()
        {
            window.focus(&review.focus, cx);
            cx.notify();
            return;
        }
        if let Some(review) = self.screen.review_mut()
            && review.searching.take().is_some()
        {
            window.focus(&review.focus, cx);
            cx.notify();
            return;
        }
        self.leave_review(window, cx);
    }

    pub(in crate::kagan) fn leave_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.screen.review().is_none() {
            return;
        }
        self.close_center(cx);
        self.read_shown(cx);
        self.sync_panels_keeping_widths(window, cx);
        self.announce_questions(window, cx);
        self.return_focus(crate::kagan::screen::FocusReturn::Center, window, cx);
        cx.notify();
    }

    pub(in crate::kagan) fn sync_review_after_changes(&mut self, cx: &mut Context<Self>) {
        let Some(review) = self.screen.review() else {
            return;
        };
        let path = review.path.clone();
        let repo = review.repo.clone();
        let worktree = match repo {
            Some(_) => self.changes.worktree_for(repo.as_deref()),
            None => self.changes.worktree.clone(),
        };
        let moved = review.worktree != worktree;
        let files = self.changes.files(repo.as_deref()).to_vec();
        let next = files
            .iter()
            .find(|file| file.path == path)
            .or_else(|| files.first())
            .cloned();
        if let Some(file) = next {
            if let Some(review) = self.screen.review_mut() {
                if review.path != file.path || review.scope != self.changes.scope || moved {
                    let draft =
                        self.review_drafts
                            .active(&review.thread, self.changes.scope, &file.path);
                    review.retarget(
                        self.changes.scope,
                        file.path.clone(),
                        renamed_from(&file),
                        draft,
                    );
                }
                review.worktree = worktree;
                review.renamed_from = renamed_from(&file);
                self.changes.selected =
                    Some(crate::kagan::changes::file_key(repo.as_deref(), &file.path));
            }
        } else {
            self.close_center(cx);
            self.read_shown(cx);
            self.changes.selected = None;
        }
        cx.notify();
    }

    pub(in crate::kagan) fn next_change(&mut self, cx: &mut Context<Self>) {
        let Some(review) = self.screen.review_mut() else {
            return;
        };
        let Some(last) = review.hunks.len().checked_sub(1) else {
            return;
        };
        let at = review.at.map_or(0, |at| (at + 1).min(last));
        self.go_to_change(at, cx);
    }

    pub(in crate::kagan) fn prev_change(&mut self, cx: &mut Context<Self>) {
        let Some(review) = self.screen.review_mut() else {
            return;
        };
        if review.hunks.is_empty() {
            return;
        }
        let at = review.at.map_or(0, |at| at.saturating_sub(1));
        self.go_to_change(at, cx);
    }

    pub(in crate::kagan) fn move_comment_cursor(
        &mut self,
        forward: bool,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        let side_by_side = self.review_side_by_side(cx);
        let Some(review) = self.screen.review_mut() else {
            return;
        };
        let lines = super::lines::line_keys(&review.rows);
        if lines.is_empty() {
            return;
        }
        let at = review
            .cursor
            .and_then(|cursor| lines.iter().position(|line| *line == cursor));
        let next = match (at, forward) {
            (Some(at), true) => (at + 1).min(lines.len() - 1),
            (Some(at), false) => at.saturating_sub(1),
            (None, true) => 0,
            (None, false) => lines.len() - 1,
        };
        if !extend || review.anchor.is_none() {
            review.anchor = Some(lines[next]);
        }
        review.cursor = Some(lines[next]);
        // A cursor the person cannot see is no cursor: the row it stands on comes into view.
        if let Some(row) = super::lines::line_row(&review.rows, lines[next]) {
            let row = if side_by_side {
                super::split::split_row_of(&review.rows, row).unwrap_or(row)
            } else {
                row
            };
            review.scroll.scroll_to_item(row);
        }
        cx.notify();
    }

    pub(in crate::kagan) fn comment_on_cursor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.screen.review() else {
            return;
        };
        let Some(cursor) = review.cursor else {
            return;
        };
        let anchor = review.anchor.unwrap_or(cursor);
        let lines = super::lines::line_keys(&review.rows);
        let at = |key: (kg_domain::DiffSide, u32)| lines.iter().position(|line| *line == key);
        let (start, end) = match (at(anchor), at(cursor)) {
            // A range has one side: stepping onto a line of the other column, a removal under an
            // addition say, comments on the line the person stepped to, never across both schemes.
            (Some(_), Some(_)) if anchor.0 != cursor.0 => (cursor, cursor),
            (Some(from), Some(to)) if from > to => (cursor, anchor),
            (Some(_), Some(_)) => (anchor, cursor),
            // A patch that reloaded under the cursor: the standing line is the whole selection.
            _ => (cursor, cursor),
        };
        self.begin_comment(start.0, start.1.min(end.1), start.1.max(end.1), window, cx);
    }

    fn go_to_change(&mut self, at: usize, cx: &mut Context<Self>) {
        let side_by_side = self.review_side_by_side(cx);
        let Some(review) = self.screen.review_mut() else {
            return;
        };
        review.at = Some(at);
        let row = review.hunks[at];
        let row = if side_by_side {
            super::split::split_row_of(&review.rows, row as usize).unwrap_or(row as usize)
        } else {
            row as usize
        };
        review.scroll.scroll_to_top_of_item(row);
        cx.notify();
    }
}
