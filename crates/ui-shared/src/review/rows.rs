use kg_domain::{DiffFileView, DiffHunk, DiffLine, DiffLineKind};
use std::ops::Range;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewRow {
    Line {
        line: DiffLine,
        changed: Option<Range<usize>>,
    },
    Fold {
        lines: Vec<DiffLine>,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitRow {
    Fold(usize),
    Pair {
        old: Option<usize>,
        new: Option<usize>,
    },
}
#[must_use]
pub fn split_rows(rows: &[ReviewRow]) -> Vec<SplitRow> {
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
pub fn split_row_in(split: &[SplitRow], canonical: usize) -> Option<usize> {
    split.iter().position(|row| match row {
        SplitRow::Fold(at) => *at == canonical,
        SplitRow::Pair { old, new } => *old == Some(canonical) || *new == Some(canonical),
    })
}
#[must_use]
pub fn review_rows(view: &DiffFileView) -> Vec<ReviewRow> {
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
                let (removed, added) = (&hunk.lines[start..middle], &hunk.lines[middle..index]);
                rows.extend(replaced_rows(removed, added));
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
fn replaced_rows<'a>(
    removed: &'a [DiffLine],
    added: &'a [DiffLine],
) -> impl Iterator<Item = ReviewRow> + 'a {
    let changes: Vec<_> = removed
        .iter()
        .zip(added)
        .map(|(old, new)| similar_change(&old.text, &new.text).unzip())
        .collect();
    let (old, new): (Vec<_>, Vec<_>) = changes.into_iter().unzip();
    let side = |lines: &'a [DiffLine], changes: Vec<Option<Range<usize>>>| {
        lines
            .iter()
            .zip(changes.into_iter().chain(std::iter::repeat(None)))
            .map(|(line, changed)| ReviewRow::Line {
                line: line.clone(),
                changed,
            })
    };
    side(removed, old).chain(side(added, new))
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
#[must_use]
pub fn widest_row(rows: &[ReviewRow]) -> Option<usize> {
    rows.iter()
        .enumerate()
        .max_by_key(|(_, row)| match row {
            ReviewRow::Line { line, .. } => crate::theme::mono_columns(&line.text),
            ReviewRow::Fold { lines } => format!("{} unmodified lines", lines.len()).len(),
        })
        .map(|(index, _)| index)
}
#[must_use]
pub fn hunk_rows(rows: &[ReviewRow], hunks: &[DiffHunk]) -> Vec<u32> {
    let firsts: Vec<&DiffLine> = hunks.iter().filter_map(|hunk| hunk.lines.first()).collect();
    let mut at = 0;
    let mut out = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let ReviewRow::Line { line, .. } = row else {
            continue;
        };
        if at < firsts.len() && line == firsts[at] {
            if let Ok(index) = u32::try_from(index) {
                out.push(index);
            }
            at += 1;
            if at == firsts.len() {
                break;
            }
        }
    }
    out
}
