use std::collections::HashMap;

use kg_domain::ToolDiff;

// A block shows this many lines, then says the diff holds more.
const LINES: usize = 120;

pub(super) fn cap_output(output: Option<String>) -> Option<String> {
    let output = output?;
    let lines: Vec<&str> = output.lines().collect();
    let keep = crate::kagan::chat::body::OUTPUT_LINES;
    if lines.len() <= 2 * keep {
        return Some(output);
    }
    let mut capped = lines[..keep].join("\n");
    capped.push('\n');
    capped.push_str(&lines[lines.len() - keep..].join("\n"));
    Some(capped)
}

const CONTEXT: usize = 3;
const LINE_CAP: usize = 100_000;
const EDIT_CAP: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan::chat) struct DiffBody {
    pub(in crate::kagan::chat) files: Vec<DiffFile>,
    pub(in crate::kagan::chat) more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::kagan::chat) struct DiffFile {
    pub(in crate::kagan::chat) path: String,
    pub(in crate::kagan::chat) lines: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tag {
    Equal,
    Delete,
    Insert,
}

pub(super) fn of(diffs: &[ToolDiff]) -> ((usize, usize), Option<DiffBody>) {
    if diffs.is_empty() {
        return ((0, 0), None);
    }
    let mut counts = (0, 0);
    let mut files: Vec<DiffFile> = Vec::new();
    let mut shown = 0;
    for diff in diffs {
        let old = diff.old.as_deref().unwrap_or_default();
        let changes = line_changes(old, &diff.new);
        for (tag, _) in &changes {
            match tag {
                Tag::Insert => counts.0 += 1,
                Tag::Delete => counts.1 += 1,
                Tag::Equal => {}
            }
        }
        // The counts cover the whole diff, so a full body skips only the lines it cannot show. A
        // file's own header is drawn above its lines, so the patch spells none of them.
        let room = LINES.saturating_sub(shown);
        if room > 0 {
            let text = unified(&changes);
            let lines: Vec<String> = text.lines().take(room).map(str::to_owned).collect();
            shown += lines.len();
            files.push(DiffFile {
                path: diff.path.clone(),
                lines,
            });
        }
    }
    let more = shown >= LINES;
    (counts, Some(DiffBody { files, more }))
}

fn tokenize_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut lines = Vec::new();
    let mut start = 0;
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\r' => {
                at += if bytes.get(at + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                lines.push(&text[start..at]);
                start = at;
            }
            b'\n' => {
                at += 1;
                lines.push(&text[start..at]);
                start = at;
            }
            _ => at += 1,
        }
    }
    if start < bytes.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn line_changes<'a>(old: &'a str, new: &'a str) -> Vec<(Tag, &'a str)> {
    let old_lines = tokenize_lines(old);
    let new_lines = tokenize_lines(new);
    let mut prefix = 0;
    while prefix < old_lines.len()
        && prefix < new_lines.len()
        && old_lines[prefix] == new_lines[prefix]
    {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old_lines.len() - prefix
        && suffix < new_lines.len() - prefix
        && old_lines[old_lines.len() - 1 - suffix] == new_lines[new_lines.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let old_mid = &old_lines[prefix..old_lines.len() - suffix];
    let new_mid = &new_lines[prefix..new_lines.len() - suffix];
    let mut changes = Vec::with_capacity(old_lines.len().max(new_lines.len()));
    for line in &old_lines[..prefix] {
        changes.push((Tag::Equal, *line));
    }
    changes.extend(middle(old_mid, new_mid));
    for line in &old_lines[old_lines.len() - suffix..] {
        changes.push((Tag::Equal, *line));
    }
    changes
}

fn middle<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(Tag, &'a str)> {
    enum Task<'a> {
        Diff(usize, usize, usize, usize),
        Equal(&'a str),
    }
    let mut changes = Vec::with_capacity(old.len().max(new.len()));
    let mut tasks = vec![Task::Diff(0, old.len(), 0, new.len())];
    while let Some(task) = tasks.pop() {
        match task {
            Task::Equal(line) => changes.push((Tag::Equal, line)),
            Task::Diff(old_start, old_end, new_start, new_end) => {
                let old_part = &old[old_start..old_end];
                let new_part = &new[new_start..new_end];
                if let Some(found) = myers(old_part, new_part) {
                    changes.extend(found);
                    continue;
                }
                let anchors = anchors(old_part, new_part);
                if anchors.is_empty() {
                    changes.extend(old_part.iter().map(|line| (Tag::Delete, *line)));
                    changes.extend(new_part.iter().map(|line| (Tag::Insert, *line)));
                    continue;
                }
                let mut next_old = old_start;
                let mut next_new = new_start;
                let mut forward = Vec::with_capacity(anchors.len() * 2 + 1);
                for (at_old, at_new) in anchors {
                    forward.push(Task::Diff(
                        next_old,
                        old_start + at_old,
                        next_new,
                        new_start + at_new,
                    ));
                    forward.push(Task::Equal(old_part[at_old]));
                    next_old = old_start + at_old + 1;
                    next_new = new_start + at_new + 1;
                }
                forward.push(Task::Diff(next_old, old_end, next_new, new_end));
                tasks.extend(forward.into_iter().rev());
            }
        }
    }
    changes
}

fn anchors<'a>(old: &[&'a str], new: &[&'a str]) -> Vec<(usize, usize)> {
    #[derive(Default)]
    struct Seen {
        old: usize,
        new: usize,
        old_at: usize,
        new_at: usize,
    }
    let mut seen: HashMap<&'a str, Seen> = HashMap::new();
    for (at, line) in old.iter().enumerate() {
        let entry = seen.entry(*line).or_default();
        entry.old += 1;
        entry.old_at = at;
    }
    for (at, line) in new.iter().enumerate() {
        let entry = seen.entry(*line).or_default();
        entry.new += 1;
        entry.new_at = at;
    }
    let mut common: Vec<(usize, usize)> = seen
        .values()
        .filter(|seen| seen.old == 1 && seen.new == 1)
        .map(|seen| (seen.old_at, seen.new_at))
        .collect();
    common.sort_unstable_by_key(|&(old_at, _)| old_at);
    let mut tails: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; common.len()];
    for (at, &(_, new_at)) in common.iter().enumerate() {
        let slot = tails.partition_point(|&tail| common[tail].1 < new_at);
        if slot > 0 {
            before[at] = Some(tails[slot - 1]);
        }
        if slot == tails.len() {
            tails.push(at);
        } else {
            tails[slot] = at;
        }
    }
    let mut ordered = Vec::new();
    let mut at = tails.last().copied();
    while let Some(index) = at {
        ordered.push(common[index]);
        at = before[index];
    }
    ordered.reverse();
    ordered
}

fn myers<'a>(old: &[&'a str], new: &[&'a str]) -> Option<Vec<(Tag, &'a str)>> {
    let old_len = i32::try_from(old.len()).ok()?;
    let new_len = i32::try_from(new.len()).ok()?;
    if old.len() + new.len() > LINE_CAP {
        return None;
    }
    if old.is_empty() && new.is_empty() {
        return Some(Vec::new());
    }
    let limit = old_len + new_len;
    let offset = limit;
    let width = usize::try_from(2 * limit + 1).ok()?;
    let mut furthest = vec![0i32; width];
    let mut trace: Vec<Vec<i32>> = Vec::new();
    let mut found = None;
    'search: for distance in 0..=limit {
        if usize::try_from(distance).ok()? > EDIT_CAP {
            return None;
        }
        let snapshot_len = usize::try_from(2 * distance + 1).ok()?;
        let start = usize::try_from(offset - distance).ok()?;
        let mut snapshot = vec![0i32; snapshot_len];
        snapshot.copy_from_slice(&furthest[start..start + snapshot_len]);
        trace.push(snapshot);
        for diagonal in (-distance..=distance).step_by(2) {
            let at = usize::try_from(offset + diagonal).ok()?;
            let mut head = if diagonal == -distance {
                let right = usize::try_from(offset + diagonal + 1).ok()?;
                furthest[right]
            } else {
                let left = usize::try_from(offset + diagonal - 1).ok()?;
                let right = usize::try_from(offset + diagonal + 1).ok()?;
                if diagonal != distance && furthest[left] < furthest[right] {
                    furthest[right]
                } else {
                    furthest[left] + 1
                }
            };
            let mut tail = head - diagonal;
            while head < old_len
                && tail >= 0
                && tail < new_len
                && old[usize::try_from(head).ok()?] == new[usize::try_from(tail).ok()?]
            {
                head += 1;
                tail += 1;
            }
            furthest[at] = head;
            if head >= old_len && tail >= new_len {
                found = Some(distance);
                break 'search;
            }
        }
    }
    let last = found?;
    backtrack(old, new, &trace, last)
}

fn backtrack<'a>(
    old: &[&'a str],
    new: &[&'a str],
    trace: &[Vec<i32>],
    last: i32,
) -> Option<Vec<(Tag, &'a str)>> {
    let mut head = i32::try_from(old.len()).ok()?;
    let mut tail = i32::try_from(new.len()).ok()?;
    let mut changes = Vec::new();
    for distance in (0..=last).rev() {
        if distance == 0 {
            while head > 0 && tail > 0 {
                changes.push((Tag::Equal, old[usize::try_from(head - 1).ok()?]));
                head -= 1;
                tail -= 1;
            }
            break;
        }
        let snapshot = &trace[usize::try_from(distance).ok()?];
        let sample = |diagonal: i32| -> i32 {
            let Some(index) = diagonal
                .checked_add(distance)
                .and_then(|value| usize::try_from(value).ok())
            else {
                return 0;
            };
            snapshot.get(index).copied().unwrap_or(0)
        };
        let diagonal = head - tail;
        let previous_diagonal = if diagonal == -distance
            || (diagonal != distance && sample(diagonal - 1) < sample(diagonal + 1))
        {
            diagonal + 1
        } else {
            diagonal - 1
        };
        let previous_head = sample(previous_diagonal);
        let previous_tail = previous_head - previous_diagonal;
        while head > previous_head && tail > previous_tail {
            changes.push((Tag::Equal, old[usize::try_from(head - 1).ok()?]));
            head -= 1;
            tail -= 1;
        }
        if head == previous_head {
            changes.push((Tag::Insert, new[usize::try_from(tail - 1).ok()?]));
            tail -= 1;
        } else {
            changes.push((Tag::Delete, old[usize::try_from(head - 1).ok()?]));
            head -= 1;
        }
    }
    changes.reverse();
    Some(changes)
}

fn unified(changes: &[(Tag, &str)]) -> String {
    let mut intervals: Vec<(usize, usize)> = Vec::new();
    for (at, (tag, _)) in changes.iter().enumerate() {
        if *tag == Tag::Equal {
            continue;
        }
        let start = at.saturating_sub(CONTEXT);
        let end = (at + 1 + CONTEXT).min(changes.len());
        match intervals.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => intervals.push((start, end)),
        }
    }
    if intervals.is_empty() {
        return String::new();
    }
    let mut old_before = Vec::with_capacity(changes.len() + 1);
    let mut new_before = Vec::with_capacity(changes.len() + 1);
    let (mut old_at, mut new_at) = (0, 0);
    for (tag, _) in changes {
        old_before.push(old_at);
        new_before.push(new_at);
        match tag {
            Tag::Equal => {
                old_at += 1;
                new_at += 1;
            }
            Tag::Delete => old_at += 1,
            Tag::Insert => new_at += 1,
        }
    }
    old_before.push(old_at);
    new_before.push(new_at);
    let mut out = String::new();
    for (start, end) in intervals {
        out.push_str("@@ -");
        out.push_str(&range(old_before[start], old_before[end]));
        out.push_str(" +");
        out.push_str(&range(new_before[start], new_before[end]));
        out.push_str(" @@\n");
        for (tag, line) in &changes[start..end] {
            out.push(match tag {
                Tag::Equal => ' ',
                Tag::Delete => '-',
                Tag::Insert => '+',
            });
            out.push_str(line);
            if !line.ends_with(['\n', '\r']) {
                out.push_str("\n\\ No newline at end of file\n");
            }
        }
    }
    out
}

fn range(start: usize, end: usize) -> String {
    let len = end - start;
    let beginning = if len == 1 {
        start + 1
    } else {
        start + 1 - usize::from(len == 0)
    };
    if len == 1 {
        beginning.to_string()
    } else {
        format!("{beginning},{len}")
    }
}
