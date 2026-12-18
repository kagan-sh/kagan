use std::ops::Range;

use gpui::{Context, HighlightStyle};

use super::{InputBaseState, InputModeKind, RopeExt as _, TextareaExtras};

/// A presentation style applied to a UTF-8 byte range in an input.
#[derive(Clone, Debug, PartialEq)]
pub struct TextDecoration {
    pub range: Range<usize>,
    pub style: HighlightStyle,
}

impl TextDecoration {
    /// Create a text decoration from a UTF-8 byte range and a GPUI style.
    pub fn new(range: Range<usize>, style: HighlightStyle) -> Self {
        Self { range, style }
    }
}

pub(super) fn adjust_range_for_edit(
    range: &Range<usize>,
    edited_range: &Range<usize>,
    inserted_len: usize,
) -> Range<usize> {
    let removed_len = edited_range.end.saturating_sub(edited_range.start);
    let shift = |offset: usize| {
        if inserted_len >= removed_len {
            offset.saturating_add(inserted_len - removed_len)
        } else {
            offset.saturating_sub(removed_len - inserted_len)
        }
    };

    if edited_range.is_empty() {
        let start = if range.start < edited_range.start {
            range.start
        } else {
            shift(range.start)
        };
        let end = if range.end <= edited_range.start {
            range.end
        } else {
            shift(range.end)
        };
        return start..end;
    }

    let inserted_end = edited_range.start + inserted_len;
    let start = if range.start <= edited_range.start {
        range.start
    } else if range.start >= edited_range.end {
        shift(range.start)
    } else {
        edited_range.start
    };
    let end = if range.end <= edited_range.start {
        range.end
    } else if range.end >= edited_range.end {
        shift(range.end)
    } else {
        inserted_end
    };
    start..end
}

/// Prefix byte deltas for a sorted, disjoint sequence of `(pre_edit_range, inserted_len)` edits.
/// `deltas[i]` is the cumulative byte shift of all edits `0..i`.
pub(crate) fn prefix_deltas(edits: &[(Range<usize>, usize)]) -> Vec<isize> {
    let mut deltas = Vec::with_capacity(edits.len() + 1);
    let mut acc: isize = 0;
    deltas.push(0);
    for (range, inserted_len) in edits {
        acc += *inserted_len as isize - range.len() as isize;
        deltas.push(acc);
    }
    deltas
}

/// Adjust `range` across a sorted, disjoint batch of `(pre_edit_range, inserted_len)` edits
/// in `O(log K)` time, matching sequential application of [`adjust_range_for_edit`].
pub(crate) fn adjust_range_for_edits(
    range: &Range<usize>,
    edits: &[(Range<usize>, usize)],
    prefix_deltas: &[isize],
) -> Range<usize> {
    let mut start_ix = edits
        .partition_point(|(r, _)| r.end < range.start || (!r.is_empty() && r.end == range.start));
    while start_ix < edits.len()
        && edits[start_ix].0.is_empty()
        && edits[start_ix].0.start == range.start
    {
        start_ix += 1;
    }
    let start = if let Some((r, _)) = edits.get(start_ix)
        && r.start < range.start
    {
        r.start.saturating_add_signed(prefix_deltas[start_ix])
    } else {
        range.start.saturating_add_signed(prefix_deltas[start_ix])
    };

    let end_ix =
        edits.partition_point(|(r, _)| r.end < range.end || (!r.is_empty() && r.end == range.end));
    let end = if let Some((r, inserted_len)) = edits.get(end_ix)
        && r.start < range.end
    {
        (r.start + *inserted_len).saturating_add_signed(prefix_deltas[end_ix])
    } else {
        range.end.saturating_add_signed(prefix_deltas[end_ix])
    };

    start..end
}

fn normalize_text(text: &ropey::Rope, mut decorations: Vec<TextDecoration>) -> Vec<TextDecoration> {
    decorations.retain_mut(|decoration| {
        let range = &decoration.range;
        if range.start > range.end || range.start > text.len() || range.is_empty() {
            return false;
        }
        let start = text.clip_offset(range.start, sum_tree::Bias::Left);
        let end = text.clip_offset(range.end, sum_tree::Bias::Right);
        decoration.range = start..end;
        !decoration.range.is_empty()
    });
    decorations
}

impl TextareaExtras {
    pub(crate) fn adjust_for_edit(&mut self, edited_range: &Range<usize>, inserted_len: usize) {
        self.decorations.retain_mut(|decoration| {
            decoration.range = adjust_range_for_edit(&decoration.range, edited_range, inserted_len);
            !decoration.range.is_empty()
        });
    }

    pub(crate) fn adjust_for_edits(&mut self, edits: &[(Range<usize>, usize)]) {
        if edits.is_empty() || self.decorations.is_empty() {
            return;
        }
        if edits.len() == 1 {
            self.adjust_for_edit(&edits[0].0, edits[0].1);
            return;
        }
        let prefix = prefix_deltas(edits);
        self.decorations.retain_mut(|decoration| {
            decoration.range = adjust_range_for_edits(&decoration.range, edits, &prefix);
            !decoration.range.is_empty()
        });
    }
}

/// The one layer of decorations a textarea and a single-line input share.
impl<M: InputModeKind> InputBaseState<M> {
    /// Replace the input's text decorations, as UTF-8 byte ranges into
    /// [`Self::value`]. Ranges follow later edits and one whose text is
    /// deleted is dropped. A masked input draws none.
    pub fn set_decorations(&mut self, decorations: Vec<TextDecoration>, cx: &mut Context<Self>) {
        let decorations = normalize_text(&self.text, decorations);
        if self.extras.decorations != decorations {
            self.extras.decorations = decorations;
            self.extras.revision = self.extras.revision.wrapping_add(1);
            cx.notify();
        }
    }

    /// The input's text decorations, as last set and moved by edits since.
    pub fn decorations(&self) -> &[TextDecoration] {
        &self.extras.decorations
    }
}
