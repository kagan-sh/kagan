//! What a tool row reads from a diff, taken when the diff arrives.

use kg_domain::ToolDiff;

// A block shows this many lines, then says the diff holds more.
const LINES: usize = 120;

#[derive(Clone, Debug)]
pub(in crate::kagan::chat) struct DiffBody {
    pub(in crate::kagan::chat) files: Vec<DiffFile>,
    pub(in crate::kagan::chat) more: bool,
}

#[derive(Clone, Debug)]
pub(in crate::kagan::chat) struct DiffFile {
    pub(in crate::kagan::chat) path: String,
    pub(in crate::kagan::chat) lines: Vec<String>,
}

pub(super) fn of(diffs: &[ToolDiff]) -> ((usize, usize), Option<DiffBody>) {
    if diffs.is_empty() {
        return ((0, 0), None);
    }
    let mut counts = (0, 0);
    let mut files: Vec<DiffFile> = Vec::new();
    let mut shown = 0;
    for diff in diffs {
        let changes =
            similar::TextDiff::from_lines(diff.old.as_deref().unwrap_or_default(), &diff.new);
        for change in changes.iter_all_changes() {
            match change.tag() {
                similar::ChangeTag::Insert => counts.0 += 1,
                similar::ChangeTag::Delete => counts.1 += 1,
                similar::ChangeTag::Equal => {}
            }
        }
        // The counts cover the whole diff, so a full body skips only the lines it cannot show. A
        // file's own header is drawn above its lines, so the patch spells none of them.
        let room = LINES.saturating_sub(shown);
        if room > 0 {
            let text = changes.unified_diff().context_radius(3).to_string();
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
