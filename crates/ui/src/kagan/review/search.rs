use super::Kagan;
use gpui::{Context, Focusable as _, Window};
use kg_ui_shared::review::rows::{ReviewRow, split_row_in};
pub(super) fn find_in_review(kagan: &mut Kagan, window: &mut Window, cx: &mut Context<Kagan>) {
    if let Some(review) = kagan.screen.review_mut() {
        review.searching = Some(());
        window.focus(&review.search.focus_handle(cx), cx);
        cx.notify();
    }
}
pub(super) fn search_match(kagan: &mut Kagan, next: bool, cx: &mut Context<Kagan>) {
    let side_by_side = kagan.review_side_by_side(cx);
    let virtual_rows = kagan.review_virtual_rows(cx);
    let Some(review) = kagan.screen.review_mut() else {
        return;
    };
    let query = review.search.read(cx).value().to_lowercase();
    if query.is_empty() {
        return;
    }
    let matches: Vec<_> = review
        .rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let found = match row {
                ReviewRow::Line { line, .. } => line.text.to_lowercase().contains(&query),
                ReviewRow::Fold { lines } => lines
                    .iter()
                    .any(|line| line.text.to_lowercase().contains(&query)),
            };
            found.then_some(index)
        })
        .collect();
    if matches.is_empty() {
        review.match_at = None;
        cx.notify();
        return;
    }
    let at = review.match_at.map_or(0, |at| {
        if next {
            (at + 1) % matches.len()
        } else {
            (at + matches.len() - 1) % matches.len()
        }
    });
    let row = matches[at];
    review.match_at = Some(at);
    review.match_row = Some(row);
    let mut expands = false;
    if let Some(ReviewRow::Fold { lines }) = review.rows.get(row)
        && let Some(line) = lines.first().and_then(|line| line.new.or(line.old))
    {
        review.expanded.insert(line);
        expands = true;
    }
    let row = if side_by_side {
        split_row_in(&review.split, row).unwrap_or(row)
    } else {
        row
    };
    review.scroll_to(row, virtual_rows && !expands, true);
    cx.notify();
}
