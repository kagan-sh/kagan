use crate::kagan::Kagan;
use gpui::{Context, Window};
use kg_ui_shared::review::rows::split_row_in;
use kg_ui_shared::review::text::renamed_from;
pub(in crate::kagan) fn close_review(
    kagan: &mut Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    if let Some(review) = kagan.screen.review_mut()
        && review.selecting.take().is_some()
    {
        window.focus(&review.focus, cx);
        cx.notify();
        return;
    }
    if let Some(review) = kagan.screen.review_mut()
        && review.searching.take().is_some()
    {
        window.focus(&review.focus, cx);
        cx.notify();
        return;
    }
    leave_review(kagan, window, cx);
}
pub(in crate::kagan) fn leave_review(
    kagan: &mut Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    if kagan.screen.review().is_none() {
        return;
    }
    kagan.close_center(cx);
    kagan.read_shown(cx);
    kagan.sync_panels_keeping_widths(window, cx);
    kagan.announce_questions(window, cx);
    kagan.return_focus(crate::kagan::screen::FocusReturn::Center, window, cx);
    cx.notify();
}
pub(in crate::kagan) fn sync_review_after_changes(kagan: &mut Kagan, cx: &mut Context<Kagan>) {
    let Some(review) = kagan.screen.review() else {
        return;
    };
    let path = review.path.clone();
    let repo = review.repo.clone();
    let worktree = kagan.changes.worktree_for(repo.as_deref());
    let moved = review.worktree != worktree;
    let files = kagan.changes.files(repo.as_deref()).to_vec();
    let next = files
        .iter()
        .find(|file| file.path == path)
        .or_else(|| files.first())
        .cloned();
    if let Some(file) = next {
        if let Some(review) = kagan.screen.review_mut() {
            if review.path != file.path || review.scope != kagan.changes.scope || moved {
                let draft =
                    kagan
                        .review_drafts
                        .active(&review.thread, kagan.changes.scope, &file.path);
                review.retarget(
                    kagan.changes.scope,
                    file.path.clone(),
                    renamed_from(&file),
                    draft,
                );
            }
            review.worktree = worktree;
            review.renamed_from = renamed_from(&file);
            kagan.changes.selected =
                Some(crate::kagan::changes::file_key(repo.as_deref(), &file.path));
        }
    } else {
        kagan.close_center(cx);
        kagan.read_shown(cx);
        kagan.changes.selected = None;
    }
    cx.notify();
}
pub(in crate::kagan) fn next_change(kagan: &mut Kagan, cx: &mut Context<Kagan>) {
    let Some(review) = kagan.screen.review_mut() else {
        return;
    };
    let Some(last) = review.hunks.len().checked_sub(1) else {
        return;
    };
    let at = review.at.map_or(0, |at| (at + 1).min(last));
    go_to_change(kagan, at, cx);
}
pub(in crate::kagan) fn prev_change(kagan: &mut Kagan, cx: &mut Context<Kagan>) {
    let Some(review) = kagan.screen.review_mut() else {
        return;
    };
    if review.hunks.is_empty() {
        return;
    }
    let at = review.at.map_or(0, |at| at.saturating_sub(1));
    go_to_change(kagan, at, cx);
}
pub(in crate::kagan) fn move_comment_cursor(
    kagan: &mut Kagan,
    forward: bool,
    extend: bool,
    cx: &mut Context<Kagan>,
) {
    let side_by_side = kagan.review_side_by_side(cx);
    let virtual_rows = kagan.review_virtual_rows(cx);
    let Some(review) = kagan.screen.review_mut() else {
        return;
    };
    let Some((next, row)) =
        kg_ui_shared::review::lines::step_line(&review.rows, review.cursor, forward)
    else {
        return;
    };
    if !extend || review.anchor.is_none() {
        review.anchor = Some(next);
    }
    review.cursor = Some(next);
    scroll_to_review_row(review, side_by_side, row, virtual_rows, cx);
}
pub(super) fn scroll_to_review_row(
    review: &mut super::model::Review,
    side_by_side: bool,
    row: usize,
    virtual_rows: bool,
    cx: &mut Context<Kagan>,
) {
    let row = if side_by_side {
        split_row_in(&review.split, row).unwrap_or(row)
    } else {
        row
    };
    review.scroll_to(row, virtual_rows, false);
    cx.notify();
}
pub(in crate::kagan) fn comment_on_cursor(
    kagan: &mut Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    let Some(review) = kagan.screen.review() else {
        return;
    };
    let Some(cursor) = review.cursor else {
        return;
    };
    let anchor = review.anchor.unwrap_or(cursor);
    let lines = kg_ui_shared::review::lines::line_keys(&review.rows);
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
    kagan.begin_comment(start.0, start.1.min(end.1), start.1.max(end.1), window, cx);
}
fn go_to_change(kagan: &mut Kagan, at: usize, cx: &mut Context<Kagan>) {
    let side_by_side = kagan.review_side_by_side(cx);
    let virtual_rows = kagan.review_virtual_rows(cx);
    let Some(review) = kagan.screen.review_mut() else {
        return;
    };
    review.at = Some(at);
    let row = review.hunks[at] as usize;
    let row = if side_by_side {
        split_row_in(&review.split, row).unwrap_or(row)
    } else {
        row
    };
    review.scroll_to(row, virtual_rows, true);
    cx.notify();
}
