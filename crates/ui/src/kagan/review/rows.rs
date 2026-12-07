use std::ops::Range;

use kg_domain::{DiffFileView, DiffLine, DiffLineKind};

/// A patch row or a run of unchanged lines between hunks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan) enum ReviewRow {
    Line {
        line: DiffLine,
        changed: Option<Range<usize>>,
    },
    Fold {
        lines: Vec<DiffLine>,
    },
}

/// One drawn row of the side-by-side view: a pair of canonical rows, by index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SplitRow {
    Fold(usize),
    Pair {
        old: Option<usize>,
        new: Option<usize>,
    },
}

/// Pairs each run of removed rows with the added run that follows it, row by row, and puts
/// unchanged rows on both sides. A shorter block keeps empty filler rows opposite its lines.
#[must_use]
pub(super) fn split_rows(rows: &[ReviewRow]) -> Vec<SplitRow> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < rows.len() {
        match &rows[at] {
            ReviewRow::Fold { .. } => {
                out.push(SplitRow::Fold(at));
                at += 1;
            }
            ReviewRow::Line { line, .. } if line.kind == DiffLineKind::Remove => {
                let removed = at;
                while at < rows.len() && kind_is(rows, at, DiffLineKind::Remove) {
                    at += 1;
                }
                let added = at;
                while at < rows.len() && kind_is(rows, at, DiffLineKind::Add) {
                    at += 1;
                }
                let count = (removed..added).count().max((added..at).count());
                for offset in 0..count {
                    out.push(SplitRow::Pair {
                        old: (removed + offset < added).then_some(removed + offset),
                        new: (added + offset < at).then_some(added + offset),
                    });
                }
            }
            ReviewRow::Line { line, .. } if line.kind == DiffLineKind::Add => {
                out.push(SplitRow::Pair {
                    old: None,
                    new: Some(at),
                });
                at += 1;
            }
            ReviewRow::Line { .. } => {
                out.push(SplitRow::Pair {
                    old: Some(at),
                    new: Some(at),
                });
                at += 1;
            }
        }
    }
    out
}

fn kind_is(rows: &[ReviewRow], at: usize, kind: DiffLineKind) -> bool {
    matches!(rows.get(at), Some(ReviewRow::Line { line, .. }) if line.kind == kind)
}

#[must_use]
pub(super) fn review_rows(view: &DiffFileView) -> Vec<ReviewRow> {
    let file: Vec<&str> = view.file.as_deref().unwrap_or("").lines().collect();
    let mut rows = Vec::new();
    let mut next_new = 1u32;
    let mut next_old = 1u32;
    for hunk in &view.hunks {
        let count = hunk.new_start.saturating_sub(next_new) as usize;
        let start = next_new.saturating_sub(1) as usize;
        let end = start.saturating_add(count).min(file.len());
        if start < end {
            rows.push(fold(&file, start, end, next_old, next_new));
        }
        next_old = hunk.old_start.max(1);
        next_new = hunk.new_start.max(1);
        let mut index = 0;
        while index < hunk.lines.len() {
            let start = index;
            while index < hunk.lines.len() && hunk.lines[index].kind == DiffLineKind::Remove {
                index += 1;
            }
            let middle = index;
            while index < hunk.lines.len() && hunk.lines[index].kind == DiffLineKind::Add {
                index += 1;
            }
            if start == index {
                rows.push(ReviewRow::Line {
                    line: hunk.lines[index].clone(),
                    changed: None,
                });
                index += 1;
            } else {
                let removed = &hunk.lines[start..middle];
                let added = &hunk.lines[middle..index];
                for (offset, line) in removed.iter().enumerate() {
                    let changed = added
                        .get(offset)
                        .and_then(|other| similar_change(&line.text, &other.text))
                        .map(|(old, _)| old);
                    rows.push(ReviewRow::Line {
                        line: line.clone(),
                        changed,
                    });
                }
                for (offset, line) in added.iter().enumerate() {
                    let changed = removed
                        .get(offset)
                        .and_then(|other| similar_change(&other.text, &line.text))
                        .map(|(_, new)| new);
                    rows.push(ReviewRow::Line {
                        line: line.clone(),
                        changed,
                    });
                }
            }
        }
        for line in &hunk.lines {
            if let Some(old) = line.old {
                next_old = old.saturating_add(1);
            }
            if let Some(new) = line.new {
                next_new = new.saturating_add(1);
            }
        }
    }
    let start = next_new.saturating_sub(1) as usize;
    if start < file.len() {
        rows.push(fold(&file, start, file.len(), next_old, next_new));
    }
    rows
}

fn fold(file: &[&str], start: usize, end: usize, next_old: u32, next_new: u32) -> ReviewRow {
    let lines = file[start..end]
        .iter()
        .enumerate()
        .map(|(offset, text)| {
            let offset = u32::try_from(offset).unwrap_or(u32::MAX);
            DiffLine {
                kind: DiffLineKind::Context,
                old: Some(next_old.saturating_add(offset)),
                new: Some(next_new.saturating_add(offset)),
                text: (*text).to_owned(),
            }
        })
        .collect();
    ReviewRow::Fold { lines }
}

fn similar_change(old: &str, new: &str) -> Option<(Range<usize>, Range<usize>)> {
    let (old_range, new_range) = word_change(old, new);
    let kept = old[..old_range.start].chars().count() + old[old_range.end..].chars().count();
    (kept * 2 >= old.chars().count().max(new.chars().count())).then_some((old_range, new_range))
}

fn word_change(old: &str, new: &str) -> (Range<usize>, Range<usize>) {
    let mut prefix = 0;
    for (a, b) in old.chars().zip(new.chars()) {
        if a != b {
            break;
        }
        prefix += a.len_utf8();
    }
    while prefix > 0
        && old[prefix..].chars().next().is_some_and(is_word)
        && new[prefix..].chars().next().is_some_and(is_word)
        && old[..prefix].chars().next_back().is_some_and(is_word)
    {
        prefix -= old[..prefix].chars().next_back().map_or(0, char::len_utf8);
    }
    let mut suffix = 0;
    for (a, b) in old[prefix..].chars().rev().zip(new[prefix..].chars().rev()) {
        if a != b {
            break;
        }
        suffix += a.len_utf8();
    }
    while suffix > 0
        && old[..old.len() - suffix]
            .chars()
            .next_back()
            .is_some_and(is_word)
        && new[..new.len() - suffix]
            .chars()
            .next_back()
            .is_some_and(is_word)
        && old[old.len() - suffix..]
            .chars()
            .next()
            .is_some_and(is_word)
    {
        suffix -= old[old.len() - suffix..]
            .chars()
            .next()
            .map_or(0, char::len_utf8);
    }
    (prefix..old.len() - suffix, prefix..new.len() - suffix)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
