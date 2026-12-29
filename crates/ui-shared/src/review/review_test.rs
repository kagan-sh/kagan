use kg_domain::{DiffFile, DiffFileView, DiffHunk, DiffLine, DiffLineKind, DiffSide};

use super::rows::{
    ReviewRow, SplitRow, hunk_rows, review_rows, split_row_in, split_rows, widest_row,
};
use super::text::{layout, notice};
use super::tree::{compact_folder, folder_tree, ordered_files};

fn line(kind: DiffLineKind, old: Option<u32>, new: Option<u32>, text: &str) -> DiffLine {
    DiffLine {
        kind,
        old,
        new,
        text: text.into(),
    }
}

fn view(file: Option<&str>, hunks: Vec<DiffHunk>) -> DiffFileView {
    DiffFileView {
        path: "a.rs".into(),
        revision: String::new(),
        binary: false,
        truncated: false,
        too_large: false,
        file: file.map(str::to_owned),
        added: 0,
        removed: 0,
        hunks,
    }
}

#[test]
fn review_rows_marks_changed_words_and_folds_context() {
    let view = view(
        Some("first\nnew word\nlast\n"),
        vec![DiffHunk {
            old_start: 2,
            new_start: 2,
            lines: vec![
                line(DiffLineKind::Remove, Some(2), None, "old word"),
                line(DiffLineKind::Add, None, Some(2), "new word"),
            ],
        }],
    );
    let rows = review_rows(&view);
    assert!(matches!(&rows[0], ReviewRow::Fold { lines } if lines[0].old == Some(1)));
    assert!(matches!(&rows[1], ReviewRow::Line { changed: Some(range), .. } if range == &(0..3)));
    assert!(matches!(&rows[2], ReviewRow::Line { changed: Some(range), .. } if range == &(0..3)));
    assert!(matches!(&rows[3], ReviewRow::Fold { lines } if lines[0].new == Some(3)));
}

#[test]
fn split_rows_pairs_removed_and_added_blocks() {
    let rows = [
        ReviewRow::Line {
            line: line(DiffLineKind::Remove, None, None, "a"),
            changed: None,
        },
        ReviewRow::Line {
            line: line(DiffLineKind::Remove, None, None, "b"),
            changed: None,
        },
        ReviewRow::Line {
            line: line(DiffLineKind::Add, None, None, "c"),
            changed: None,
        },
        ReviewRow::Fold { lines: Vec::new() },
    ];
    assert_eq!(
        split_rows(&rows),
        vec![
            SplitRow::Pair {
                old: Some(0),
                new: Some(2)
            },
            SplitRow::Pair {
                old: Some(1),
                new: None
            },
            SplitRow::Fold(3),
        ]
    );
    let split = split_rows(&rows);
    assert_eq!(split_row_in(&split, 0), Some(0));
    assert_eq!(split_row_in(&split, 2), Some(0));
    assert_eq!(split_row_in(&split, 3), Some(2));
}

#[test]
fn layout_renders_hunk_headers_and_rows() {
    let view = view(
        None,
        vec![DiffHunk {
            old_start: 1,
            new_start: 1,
            lines: vec![
                line(DiffLineKind::Context, Some(1), Some(1), "same"),
                line(DiffLineKind::Add, None, Some(2), "new"),
            ],
        }],
    );
    let (text, starts) = layout(&view);
    assert_eq!(starts, vec![0]);
    assert_eq!(text.lines().next(), Some("@@ -1,1 +1,2 @@"));
    assert_eq!(text.lines().nth(2), Some("+           2 new"));
    assert_eq!(notice(&view), None);
}

#[test]
fn notice_names_binary_and_empty_files() {
    let mut view = view(None, Vec::new());
    assert_eq!(notice(&view).as_deref(), Some("No line changes."));
    view.binary = true;
    assert_eq!(
        notice(&view).as_deref(),
        Some("This file is binary. Its text is not shown.")
    );
}

#[test]
fn hunk_rows_and_widest_row_follow_rows() {
    let view = view(
        Some("one\ntwo\nthree\nfour\nfive\n"),
        vec![
            DiffHunk {
                old_start: 2,
                new_start: 2,
                lines: vec![
                    line(DiffLineKind::Remove, Some(2), None, "two"),
                    line(DiffLineKind::Add, None, Some(2), "TWO"),
                ],
            },
            DiffHunk {
                old_start: 4,
                new_start: 4,
                lines: vec![
                    line(DiffLineKind::Remove, Some(4), None, "four"),
                    line(DiffLineKind::Add, None, Some(4), "FOUR"),
                ],
            },
        ],
    );
    let rows = review_rows(&view);
    assert_eq!(hunk_rows(&rows, &view.hunks).len(), 2);
    let long = "x".repeat(60);
    let rows = vec![
        ReviewRow::Line {
            line: line(DiffLineKind::Add, None, Some(1), "short"),
            changed: None,
        },
        ReviewRow::Line {
            line: line(DiffLineKind::Add, None, Some(2), &long),
            changed: None,
        },
    ];
    assert_eq!(widest_row(&rows), Some(1));
}

#[test]
fn folder_tree_compacts_single_child_folders_and_orders_files() {
    let file = |path: &str| DiffFile {
        path: path.into(),
        old_path: None,
        added: 1,
        removed: 0,
        binary: false,
        status: kg_domain::DiffStatus::Modified,
    };
    let files = [
        file("src/chat/a.rs"),
        file("src/chat/b.rs"),
        file("README.md"),
    ];
    let refs: Vec<&DiffFile> = files.iter().collect();
    let root = folder_tree(&refs);
    let (name, path, _) = compact_folder("src", &root.folders["src"], "");
    assert_eq!(name, "src/chat");
    assert_eq!(path, "src/chat");
    let mut ordered = Vec::new();
    ordered_files(&root, "", &std::collections::BTreeSet::new(), &mut ordered);
    assert_eq!(
        ordered,
        vec![
            ("src/chat".to_owned(), true),
            ("src/chat/a.rs".to_owned(), false),
            ("src/chat/b.rs".to_owned(), false),
            ("README.md".to_owned(), false),
        ]
    );
}

#[test]
fn line_keys_walk_rows() {
    let rows = vec![
        ReviewRow::Line {
            line: line(DiffLineKind::Context, Some(1), Some(1), "a"),
            changed: None,
        },
        ReviewRow::Line {
            line: line(DiffLineKind::Add, None, Some(2), "b"),
            changed: None,
        },
    ];
    assert_eq!(
        super::lines::step_line(&rows, None, true),
        Some(((DiffSide::New, 1), 0))
    );
    assert_eq!(
        super::lines::step_line(&rows, Some((DiffSide::New, 1)), true),
        Some(((DiffSide::New, 2), 1))
    );
    assert_eq!(
        super::lines::step_line(&rows, Some((DiffSide::New, 2)), false),
        Some(((DiffSide::New, 1), 0))
    );
}
