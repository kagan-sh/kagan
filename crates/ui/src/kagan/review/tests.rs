use kg_domain::{DiffFileView, DiffHunk, DiffLine, DiffLineKind, DiffNote, DiffScope, DiffSide};

use super::rows::{ReviewRow, SplitRow, review_rows, split_rows};
use super::split::split_row_in;

use crate::kagan::Kagan;

pub(crate) fn review_selected(kagan: &Kagan) -> bool {
    kagan
        .screen
        .review()
        .is_some_and(|review| review.selecting.is_some())
}

pub(crate) fn review_note_count(kagan: &Kagan) -> usize {
    kagan
        .screen
        .review()
        .map_or(0, |review| kagan.review_drafts.count(&review.thread))
}

pub(crate) fn review_note_sides(kagan: &Kagan) -> Vec<(DiffSide, u32)> {
    kagan
        .screen
        .review()
        .map_or_default(|review| kagan.review_drafts.sides(&review.thread))
}

pub(crate) fn review_draft_note(kagan: &Kagan) -> Option<DiffNote> {
    let review = kagan.screen.review()?;
    kagan.review_drafts.pending(&review.thread)
}

pub(crate) fn review_cursor(kagan: &Kagan) -> Option<(DiffSide, u32)> {
    kagan.screen.review()?.cursor
}

pub(crate) fn review_scope(kagan: &Kagan) -> Option<DiffScope> {
    Some(kagan.screen.review()?.scope)
}

pub(crate) fn review_path(kagan: &Kagan) -> Option<String> {
    Some(kagan.screen.review()?.path.clone())
}

pub(crate) fn review_expanded(kagan: &Kagan) -> Vec<u32> {
    kagan
        .screen
        .review()
        .map_or_default(|review| review.expanded.iter().copied().collect())
}

pub(crate) fn review_worktree(kagan: &Kagan) -> Option<std::path::PathBuf> {
    kagan.screen.review()?.worktree.clone()
}

pub(crate) fn review_split_choice(kagan: &Kagan) -> bool {
    kagan.layout.review.split
}

pub(crate) fn review_wrapped(kagan: &Kagan) -> bool {
    kagan.layout.review.wrap
}

pub(crate) fn review_matched_text(kagan: &Kagan) -> Option<String> {
    let review = kagan.screen.review()?;
    match review.rows.get(review.match_row?)? {
        ReviewRow::Line { line, .. } => Some(line.text.clone()),
        ReviewRow::Fold { lines } => Some(
            lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    }
}

pub(crate) fn review_scroll_offset(kagan: &Kagan) -> Option<f32> {
    kagan
        .screen
        .review()
        .map(|review| review.scroll.offset().y.as_f32())
}

pub(crate) fn review_horizontal_limit(kagan: &Kagan) -> Option<f32> {
    kagan
        .screen
        .review()
        .map(|review| review.scroll.max_offset().x.as_f32())
}

#[cfg(unix)]
pub(crate) fn review_horizontal_offset(kagan: &Kagan) -> Option<f32> {
    kagan
        .screen
        .review()
        .map(|review| review.scroll.offset().x.as_f32())
}

pub(crate) fn review_token(
    kagan: &Kagan,
    side: DiffSide,
    line: u32,
    byte: usize,
) -> Option<String> {
    let review = kagan.screen.review()?;
    review
        .syntax
        .spans(side, line)
        .iter()
        .find(|(range, _)| range.contains(&byte))
        .map(|(_, name)| (*name).to_owned())
}

pub(crate) fn open_diff_lines(kagan: &Kagan) -> Vec<String> {
    kagan
        .screen
        .review()
        .map_or_default(|review| review.shown.lines().map(str::to_owned).collect())
}

fn line(kind: DiffLineKind, text: &str) -> DiffLine {
    DiffLine {
        kind,
        old: None,
        new: None,
        text: text.into(),
    }
}

#[test]
fn folds_unchanged_lines_and_marks_changed_words() {
    let line = |kind, old, new, text: &str| DiffLine {
        kind,
        old,
        new,
        text: text.into(),
    };
    let view = DiffFileView {
        path: "a".into(),
        revision: String::new(),
        binary: false,
        truncated: false,
        too_large: false,
        file: Some("first\nnew word\nlast\n".into()),
        added: 1,
        removed: 1,
        hunks: vec![DiffHunk {
            old_start: 2,
            new_start: 2,
            lines: vec![
                line(DiffLineKind::Remove, Some(2), None, "old word"),
                line(DiffLineKind::Add, None, Some(2), "new word"),
            ],
        }],
    };
    let rows = review_rows(&view);
    assert!(
        matches!(&rows[0], ReviewRow::Fold { lines } if lines[0].old == Some(1) && lines[0].new == Some(1))
    );
    assert!(matches!(&rows[1], ReviewRow::Line { changed: Some(range), .. } if range == &(0..3)));
    assert!(matches!(&rows[2], ReviewRow::Line { changed: Some(range), .. } if range == &(0..3)));
    assert!(
        matches!(&rows[3], ReviewRow::Fold { lines } if lines[0].old == Some(3) && lines[0].new == Some(3))
    );
}

#[test]
fn pairs_each_replacement_and_leaves_unmatched_lines_unmarked() {
    let view = DiffFileView {
        path: "a".into(),
        revision: String::new(),
        binary: false,
        truncated: false,
        too_large: false,
        file: None,
        added: 2,
        removed: 3,
        hunks: vec![DiffHunk {
            old_start: 1,
            new_start: 1,
            lines: vec![
                line(DiffLineKind::Remove, "old one"),
                line(DiffLineKind::Remove, "old two"),
                line(DiffLineKind::Remove, "extra"),
                line(DiffLineKind::Add, "new one"),
                line(DiffLineKind::Add, "new two"),
            ],
        }],
    };
    let rows = review_rows(&view);
    assert!(matches!(&rows[0], ReviewRow::Line { changed: Some(range), .. } if range == &(0..3)));
    assert!(matches!(&rows[1], ReviewRow::Line { changed: Some(range), .. } if range == &(0..3)));
    assert!(matches!(&rows[2], ReviewRow::Line { changed: None, .. }));
    assert!(matches!(&rows[3], ReviewRow::Line { changed: Some(range), .. } if range == &(0..3)));
    assert!(matches!(&rows[4], ReviewRow::Line { changed: Some(range), .. } if range == &(0..3)));
}

#[test]
fn highlights_only_inserted_spaces_at_word_boundaries() {
    let view = DiffFileView {
        path: "a".into(),
        revision: String::new(),
        binary: false,
        truncated: false,
        too_large: false,
        file: None,
        added: 1,
        removed: 1,
        hunks: vec![DiffHunk {
            old_start: 1,
            new_start: 1,
            lines: vec![
                line(DiffLineKind::Remove, "get List"),
                line(DiffLineKind::Add, "get   List"),
            ],
        }],
    };
    let rows = review_rows(&view);
    assert!(matches!(&rows[0], ReviewRow::Line { changed: Some(range), .. } if range.is_empty()));
    assert!(matches!(&rows[1], ReviewRow::Line { changed: Some(range), .. } if range == &(4..6)));
}

#[test]
fn leaves_unrelated_replacements_unmarked() {
    let view = DiffFileView {
        path: "a".into(),
        revision: String::new(),
        binary: false,
        truncated: false,
        too_large: false,
        file: None,
        added: 1,
        removed: 1,
        hunks: vec![DiffHunk {
            old_start: 1,
            new_start: 1,
            lines: vec![
                line(
                    DiffLineKind::Remove,
                    "  help  Print this message or the help of the given subcommand(s)",
                ),
                line(
                    DiffLineKind::Add,
                    "  remove  Remove a project and its threads",
                ),
            ],
        }],
    };
    let rows = review_rows(&view);
    assert!(matches!(&rows[0], ReviewRow::Line { changed: None, .. }));
    assert!(matches!(&rows[1], ReviewRow::Line { changed: None, .. }));
}

fn row(kind: DiffLineKind) -> ReviewRow {
    ReviewRow::Line {
        line: DiffLine {
            kind,
            old: None,
            new: None,
            text: String::new(),
        },
        changed: None,
    }
}

#[test]
fn split_pairs_a_removed_block_with_its_added_block_and_fills_the_short_side() {
    let rows = [
        row(DiffLineKind::Remove),
        row(DiffLineKind::Remove),
        row(DiffLineKind::Remove),
        row(DiffLineKind::Add),
        row(DiffLineKind::Add),
    ];
    assert_eq!(
        split_rows(&rows),
        vec![
            SplitRow::Pair {
                old: Some(0),
                new: Some(3)
            },
            SplitRow::Pair {
                old: Some(1),
                new: Some(4)
            },
            SplitRow::Pair {
                old: Some(2),
                new: None
            },
        ]
    );
}

#[test]
fn split_puts_an_unchanged_line_on_both_sides_and_a_fold_on_one_row() {
    let rows = [
        row(DiffLineKind::Context),
        row(DiffLineKind::Add),
        ReviewRow::Fold { lines: Vec::new() },
    ];
    assert_eq!(
        split_rows(&rows),
        vec![
            SplitRow::Pair {
                old: Some(0),
                new: Some(0)
            },
            SplitRow::Pair {
                old: None,
                new: Some(1)
            },
            SplitRow::Fold(2),
        ]
    );
}

#[test]
fn a_drawn_split_row_answers_for_both_of_its_lines() {
    let rows = [
        row(DiffLineKind::Context),
        row(DiffLineKind::Remove),
        row(DiffLineKind::Add),
        ReviewRow::Fold { lines: Vec::new() },
    ];
    let split = split_rows(&rows);
    assert_eq!(split_row_in(&split, 0), Some(0));
    assert_eq!(split_row_in(&split, 1), Some(1));
    assert_eq!(split_row_in(&split, 2), Some(1));
    assert_eq!(split_row_in(&split, 3), Some(2));
}

fn numbered_line(kind: DiffLineKind, old: Option<u32>, new: Option<u32>, text: &str) -> DiffLine {
    DiffLine {
        kind,
        old,
        new,
        text: text.into(),
    }
}

#[test]
fn step_line_walks_line_rows_and_clamps_at_both_ends() {
    let rows = [
        ReviewRow::Fold { lines: Vec::new() },
        ReviewRow::Line {
            line: numbered_line(DiffLineKind::Context, Some(1), Some(1), "a"),
            changed: None,
        },
        ReviewRow::Fold { lines: Vec::new() },
        ReviewRow::Line {
            line: numbered_line(DiffLineKind::Add, None, Some(2), "b"),
            changed: None,
        },
    ];
    let first = (DiffSide::New, 1);
    let second = (DiffSide::New, 2);
    assert_eq!(super::lines::step_line(&rows, None, true), Some((first, 1)));
    assert_eq!(
        super::lines::step_line(&rows, None, false),
        Some((second, 3))
    );
    assert_eq!(
        super::lines::step_line(&rows, Some(first), true),
        Some((second, 3))
    );
    assert_eq!(
        super::lines::step_line(&rows, Some(second), true),
        Some((second, 3))
    );
    assert_eq!(
        super::lines::step_line(&rows, Some(first), false),
        Some((first, 1))
    );
    assert_eq!(
        super::lines::step_line(&rows, Some(second), false),
        Some((first, 1))
    );
    assert_eq!(
        super::lines::step_line(&rows, Some((DiffSide::Old, 9)), true),
        Some((first, 1))
    );
}

fn note(scope: DiffScope, path: &str, side: DiffSide, end: u32) -> DiffNote {
    DiffNote {
        scope,
        rev: None,
        path: path.to_owned(),
        side,
        start: end,
        end,
        text: format!("note {path} {end}"),
    }
}

#[test]
fn saved_notes_are_indexed_by_scope_path_side_and_line() {
    let thread = kg_domain::ThreadId("thr_index".into());
    let mut drafts = super::model::Drafts::default();
    drafts.save(
        &thread,
        note(DiffScope::Uncommitted, "a.rs", DiffSide::New, 2),
    );
    drafts.save(
        &thread,
        note(DiffScope::Uncommitted, "a.rs", DiffSide::New, 5),
    );
    drafts.save(
        &thread,
        note(DiffScope::Uncommitted, "b.rs", DiffSide::New, 2),
    );
    let notes = drafts.0.get_mut(&thread).expect("notes");
    assert_eq!(
        notes.saved_for(DiffScope::Uncommitted, "a.rs", DiffSide::New, 2),
        &[0]
    );
    assert_eq!(
        notes.saved_for(DiffScope::Uncommitted, "b.rs", DiffSide::New, 2),
        &[2]
    );
    notes.remove_saved(0);
    assert!(
        notes
            .saved_for(DiffScope::Uncommitted, "a.rs", DiffSide::New, 2)
            .is_empty()
    );
    assert_eq!(
        notes.saved_for(DiffScope::Uncommitted, "a.rs", DiffSide::New, 5),
        &[0]
    );
    assert_eq!(
        notes.saved_for(DiffScope::Uncommitted, "b.rs", DiffSide::New, 2),
        &[1]
    );
    notes.discard_saved();
    assert!(
        notes
            .saved_for(DiffScope::Uncommitted, "a.rs", DiffSide::New, 5)
            .is_empty()
    );
    notes.restore_discarded();
    assert_eq!(
        notes.saved_for(DiffScope::Uncommitted, "b.rs", DiffSide::New, 2),
        &[1]
    );
}

#[test]
fn pruning_review_state_keeps_only_live_threads() {
    let live = kg_domain::ThreadId("thr_live".into());
    let gone = kg_domain::ThreadId("thr_gone".into());
    let mut drafts = super::model::Drafts::default();
    drafts.save(
        &live,
        note(DiffScope::Uncommitted, "a.rs", DiffSide::New, 1),
    );
    drafts.save(
        &gone,
        note(DiffScope::Uncommitted, "a.rs", DiffSide::New, 2),
    );
    let mut annotations = super::model::AgentAnnotations::default();
    annotations
        .by_thread
        .insert(live.clone(), super::model::ThreadAnnotations::default());
    annotations
        .by_thread
        .insert(gone.clone(), super::model::ThreadAnnotations::default());
    drafts.prune([&live]);
    annotations.prune([&live]);
    assert!(drafts.0.contains_key(&live));
    assert!(!drafts.0.contains_key(&gone));
    assert!(annotations.by_thread.contains_key(&live));
    assert!(!annotations.by_thread.contains_key(&gone));
}

#[test]
fn hunk_rows_answers_one_row_per_hunk_in_row_order() {
    let remove = |old: u32, text: &str| numbered_line(DiffLineKind::Remove, Some(old), None, text);
    let add = |new: u32, text: &str| numbered_line(DiffLineKind::Add, None, Some(new), text);
    let view = DiffFileView {
        path: "a.rs".into(),
        revision: "r".into(),
        binary: false,
        truncated: false,
        too_large: false,
        file: Some("one\ntwo\nthree\nfour\nfive\n".into()),
        added: 2,
        removed: 2,
        hunks: vec![
            DiffHunk {
                old_start: 2,
                new_start: 2,
                lines: vec![remove(2, "two"), add(2, "TWO")],
            },
            DiffHunk {
                old_start: 4,
                new_start: 4,
                lines: vec![remove(4, "four"), add(4, "FOUR")],
            },
        ],
    };
    let rows = review_rows(&view);
    let hunks = super::rows::hunk_rows(&rows, &view.hunks);
    assert_eq!(hunks.len(), 2);
    for (index, hunk) in hunks.iter().zip(&view.hunks) {
        let ReviewRow::Line { line, .. } = &rows[*index as usize] else {
            panic!("hunk row {index} is not a line");
        };
        assert_eq!(Some(line), hunk.lines.first());
    }
}

#[test]
fn widest_row_picks_the_longest_text_or_fold_label() {
    let long = "x".repeat(40);
    let rows = [
        ReviewRow::Line {
            line: numbered_line(DiffLineKind::Add, None, Some(1), &long),
            changed: None,
        },
        ReviewRow::Line {
            line: numbered_line(DiffLineKind::Add, None, Some(2), "short"),
            changed: None,
        },
        ReviewRow::Fold {
            lines: vec![numbered_line(DiffLineKind::Context, Some(1), Some(1), "y")],
        },
    ];
    assert_eq!(super::rows::widest_row(&rows), Some(0));
}

#[test]
fn only_files_with_changed_stats_need_their_viewed_mark_checked() {
    use std::collections::BTreeMap;
    let stats = |status, added, removed| (status, added, removed);
    let previous = BTreeMap::from([
        (
            "same".to_owned(),
            stats(kg_domain::DiffStatus::Modified, 1, 1),
        ),
        (
            "edited".to_owned(),
            stats(kg_domain::DiffStatus::Modified, 1, 1),
        ),
    ]);
    let current = BTreeMap::from([
        (
            "same".to_owned(),
            stats(kg_domain::DiffStatus::Modified, 1, 1),
        ),
        (
            "edited".to_owned(),
            stats(kg_domain::DiffStatus::Modified, 2, 1),
        ),
        ("new".to_owned(), stats(kg_domain::DiffStatus::Added, 3, 0)),
    ]);
    let changed = super::page::changed_keys(&previous, &current);
    assert!(!changed.contains("same"));
    assert!(changed.contains("edited"));
    assert!(changed.contains("new"));
}

#[test]
fn validating_one_repo_leaves_other_repos_in_the_viewed_snapshot() {
    use std::collections::BTreeMap;
    let stats = |added| (kg_domain::DiffStatus::Modified, added, 0);
    let mut snapshot = BTreeMap::from([
        ("alpha/a.rs".to_owned(), stats(1)),
        ("alpha/gone.rs".to_owned(), stats(1)),
        ("beta/b.rs".to_owned(), stats(1)),
    ]);
    let current = BTreeMap::from([
        ("alpha/a.rs".to_owned(), stats(2)),
        ("alpha/new.rs".to_owned(), stats(3)),
        ("beta/b.rs".to_owned(), stats(9)),
    ]);
    super::page::record_viewed(&mut snapshot, Some("alpha"), current);
    assert_eq!(snapshot.get("alpha/a.rs"), Some(&stats(2)));
    assert_eq!(snapshot.get("alpha/new.rs"), Some(&stats(3)));
    assert!(!snapshot.contains_key("alpha/gone.rs"));
    assert_eq!(
        snapshot.get("beta/b.rs"),
        Some(&stats(1)),
        "the other repo stays unvalidated"
    );
}
