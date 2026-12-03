//! The lines a diff's body shows, taken when the diff arrives.

use kg_domain::ToolDiff;

// A block shows this many lines, then says the diff holds more.
const LINES: usize = 120;

#[derive(Clone, Debug)]
pub(in crate::kagan::chat) struct DiffBody {
    pub(in crate::kagan::chat) lines: Vec<String>,
    pub(in crate::kagan::chat) more: bool,
}

pub(super) fn of(diffs: &[ToolDiff]) -> Option<DiffBody> {
    if diffs.is_empty() {
        return None;
    }
    let mut lines: Vec<String> = Vec::new();
    let mut more = false;
    for diff in diffs {
        let text =
            similar::TextDiff::from_lines(diff.old.as_deref().unwrap_or_default(), &diff.new)
                .unified_diff()
                .context_radius(3)
                .header(&diff.path, &diff.path)
                .to_string();
        for line in text.lines().take(LINES.saturating_sub(lines.len())) {
            lines.push(line.to_owned());
        }
        if lines.len() >= LINES {
            more = true;
            break;
        }
    }
    Some(DiffBody { lines, more })
}
