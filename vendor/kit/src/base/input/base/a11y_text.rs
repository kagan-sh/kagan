//! An input's or a text view's text as AccessKit text runs.
//!
//! AccessKit gives an assistive client a field's text, caret and selection only when the
//! field's node has `Role::TextRun` children (`accesskit_consumer` `supports_text_ranges`):
//! the macOS adapter then answers `AXNumberOfCharacters`, `AXSelectedTextRange` and the text
//! range calls, the AT-SPI adapter offers the Text interface, and the UIA adapter offers the
//! Text pattern. Without runs a screen reader cannot read what was typed.
//!
//! The runs are captured at render time from the editor's text and active selection and
//! pushed as synthetic children with `a11y_synthetic_children`. A character is a grapheme
//! cluster, as the editor moves its caret. Character positions come from the previous frame's
//! layout and are given only while that layout holds exactly the current text, so a run is
//! never described with another text's geometry; the next frame brings them. A multi-line
//! editor gets one run per line (a line keeps its line break), without character positions:
//! its layout covers only the visible, possibly wrapped, lines.
use super::{InputBaseState, kind::InputModeKind};
use crate::base::input::{Rope, RopeExt as _};
use gpui::{Bounds, Pixels, Window, accesskit};
use sum_tree::Bias;
use unicode_segmentation::UnicodeSegmentation as _;

/// Multi-line editors above this many UTF-8 bytes expose only an excerpt around
/// the caret, without the full value or whole-document SetValue, so assistive
/// technology does not copy multi-megabyte documents every frame (#4086).
pub(super) const FULL_ACCESSIBILITY_TEXT_LIMIT: usize = 1024 * 1024;

// Keep the number of possible text nodes bounded even for mostly empty lines.
const MAX_ACCESSIBILITY_EXCERPT_BYTES: usize = 4 * 1024;

impl<M: InputModeKind> InputBaseState<M> {
    fn accessibility_text_limit(&self) -> Option<usize> {
        self.is_multi_line()
            .then_some(FULL_ACCESSIBILITY_TEXT_LIMIT)
    }

    pub(super) fn exposes_full_accessibility_text(&self) -> bool {
        self.accessibility_text_limit()
            .is_none_or(|limit| self.text.len() <= limit)
    }

    /// The runs for this frame, or None where the field gives no text: no accessibility
    /// client, or a masked or unexposed value.
    /// `full_text` shares the copy made for the accessible value. Large bounded
    /// fields copy only their excerpt and leave the full value absent.
    pub(super) fn accessibility_text_runs(
        &self,
        full_text: Option<&str>,
        window: &Window,
    ) -> Option<A11yTextRuns> {
        let accessibility = self.accessibility.as_ref()?;
        if !window.is_a11y_active() || !accessibility.value_exposed() || self.masked {
            return None;
        }
        let range = self.selected_range();
        let selection = if self.is_selection_reversed() {
            (range.end, range.start)
        } else {
            (range.start, range.end)
        };
        let scale = window.scale_factor();
        let Some(text) = full_text else {
            let limit = self.accessibility_text_limit()?;
            return capture_excerpt(&self.text, selection, limit, scale);
        };
        // The previous frame's layout describes this text only while its one line has
        // exactly this text's length.
        let has_layout = !self.is_multi_line()
            && self.last_layout.as_ref().is_some_and(|layout| {
                layout.lines.len() == 1
                    && layout.visible_line_byte_offsets.first() == Some(&0)
                    && layout.lines[0].len() == text.len()
            });
        A11yTextRuns::capture(text, Some(selection), scale, |bytes| {
            has_layout.then(|| self.range_to_bounds(&bytes)).flatten()
        })
    }
}

fn capture_excerpt(
    text: &Rope,
    (anchor, focus): (usize, usize),
    limit: usize,
    scale: f32,
) -> Option<A11yTextRuns> {
    let budget = limit.min(MAX_ACCESSIBILITY_EXCERPT_BYTES);
    let before = budget / 2;
    let focus = text.clip_offset(focus, Bias::Left);
    let start = text.clip_offset(focus.saturating_sub(before), Bias::Right);
    let end = text.clip_offset(focus.saturating_add(budget - before), Bias::Left);
    let selection = (anchor.clamp(start, end) - start, focus - start);
    let excerpt = text.slice(start..end).to_string();
    A11yTextRuns::capture(&excerpt, Some(selection), scale, |_| None)
}

/// AccessKit's per-run lists hold `u8`s, so a run holds at most this many characters.
const RUN_CHARACTERS: usize = u8::MAX as usize;

/// One run's share of the field's text.
struct Run {
    text: String,
    character_lengths: Vec<u8>,
    word_starts: Vec<u8>,
    /// Each character's left edge and advance, in physical pixels, relative to `bounds.x0`.
    geometry: Option<(Vec<f32>, Vec<f32>)>,
    bounds: Option<accesskit::Rect>,
    /// The index of this run's first character in the whole text.
    start: usize,
    /// Whether the next run continues this run's line (a line longer than one run).
    continues: bool,
}

/// The field's text runs and its selection, as character positions in those runs.
pub(crate) struct A11yTextRuns {
    runs: Vec<Run>,
    /// The (anchor, focus) character indices, or None where nothing is selected and there
    /// is no caret, as in read-only text.
    selection: Option<(usize, usize)>,
}

/// One grapheme of the field: its bytes in the text and, when known, its laid-out bounds.
pub(crate) struct Grapheme<'a> {
    pub(crate) text: &'a str,
    pub(crate) is_word_start: bool,
    pub(crate) bounds: Option<Bounds<Pixels>>,
}

impl A11yTextRuns {
    /// `selection` is the active selection as byte offsets (anchor, focus), or None; `bounds_of`
    /// gives a byte range's laid-out bounds in window coordinates, or None.
    pub(crate) fn capture(
        text: &str,
        selection: Option<(usize, usize)>,
        scale: f32,
        bounds_of: impl Fn(std::ops::Range<usize>) -> Option<Bounds<Pixels>>,
    ) -> Option<Self> {
        // Stream the text one line at a time: only the current line's graphemes are held, so
        // a large document costs its runs, not a record per grapheme of the whole text.
        let mut runs: Vec<Run> = Vec::new();
        let mut start = 0;
        let mut line: Vec<Grapheme<'_>> = Vec::new();
        let mut was_space = true;
        let flush = |line: &mut Vec<Grapheme<'_>>, runs: &mut Vec<Run>, start: &mut usize| {
            if line.is_empty() {
                return;
            }
            let has_geometry = line.iter().all(|g| g.bounds.is_some());
            let count = line.len().div_ceil(RUN_CHARACTERS);
            for (index, chunk) in line.chunks(RUN_CHARACTERS).enumerate() {
                let mut run = Run::new(chunk, has_geometry, scale);
                run.start = *start;
                run.continues = index + 1 < count;
                *start += chunk.len();
                runs.push(run);
            }
            line.clear();
        };
        for (offset, grapheme) in text.grapheme_indices(true) {
            // A grapheme longer than a u8 of bytes cannot be described; expose nothing rather
            // than a run whose lengths do not add up to its text.
            if grapheme.len() > usize::from(u8::MAX) {
                return None;
            }
            // A word starts at the first character after whitespace, so trailing whitespace
            // stays with the word before it (AccessKit's `word_starts` convention).
            let is_space = grapheme.chars().all(char::is_whitespace);
            let is_word_start = was_space && !is_space && offset != 0;
            was_space = is_space;
            line.push(Grapheme {
                text: grapheme,
                is_word_start,
                bounds: bounds_of(offset..offset + grapheme.len()),
            });
            if is_line_break(grapheme) {
                flush(&mut line, &mut runs, &mut start);
            }
        }
        flush(&mut line, &mut runs, &mut start);
        if runs.last().is_none_or(Run::ends_line) {
            // An empty field, or a text ending in a line break, still has a caret after its
            // last character, and a caret needs a run to sit in.
            let mut run = Run::new(&[], false, scale);
            run.start = start;
            runs.push(run);
        }
        Some(Self {
            runs,
            selection: selection.map(|(anchor, focus)| {
                (character_index(text, anchor), character_index(text, focus))
            }),
        })
    }

    pub(crate) fn push(&self, builder: &mut gpui::A11ySubtreeBuilder) {
        let ids: Vec<_> = (0..self.runs.len())
            .map(|index| builder.synthetic_node_id(("text-run", index)))
            .collect();
        let selection = self
            .selection
            .map(|(anchor, focus)| accesskit::TextSelection {
                anchor: position(&self.runs, &ids, anchor),
                focus: position(&self.runs, &ids, focus),
            });
        let mut previous_continues = false;
        for (index, run) in self.runs.iter().enumerate() {
            let id = ids[index];
            let mut node = accesskit::Node::new(accesskit::Role::TextRun);
            node.set_text_direction(accesskit::TextDirection::LeftToRight);
            if run.continues {
                node.set_next_on_line(ids[index + 1]);
            }
            if previous_continues {
                node.set_previous_on_line(ids[index - 1]);
            }
            previous_continues = run.continues;
            node.set_value(run.text.as_str());
            node.set_character_lengths(run.character_lengths.as_slice());
            node.set_word_starts(run.word_starts.as_slice());
            if let Some((positions, widths)) = &run.geometry {
                node.set_character_positions(positions.as_slice());
                node.set_character_widths(widths.as_slice());
            }
            if let Some(bounds) = run.bounds {
                node.set_bounds(bounds);
            }
            builder.push_child(id, node);
        }
        if let Some(selection) = selection {
            builder.parent_node().set_text_selection(selection);
        }
    }
}

impl Run {
    fn new(chunk: &[Grapheme<'_>], has_geometry: bool, scale: f32) -> Self {
        let text: String = chunk.iter().map(|g| g.text).collect();
        let character_lengths = chunk
            .iter()
            .map(|g| u8::try_from(g.text.len()).unwrap_or(u8::MAX))
            .collect();
        let word_starts = chunk
            .iter()
            .enumerate()
            .filter(|(_, g)| g.is_word_start)
            .map(|(index, _)| u8::try_from(index).unwrap_or(u8::MAX))
            .collect();
        let bounds: Option<Vec<Bounds<Pixels>>> =
            has_geometry.then(|| chunk.iter().filter_map(|g| g.bounds).collect());
        let run_bounds = bounds.as_ref().and_then(|all| union(all, scale));
        let geometry = bounds.zip(run_bounds).map(|(all, run)| {
            let positions = all
                .iter()
                .map(|b| f32::from(b.origin.x) * scale - run.x0 as f32)
                .collect();
            let widths = all
                .iter()
                .map(|b| f32::from(b.size.width) * scale)
                .collect();
            (positions, widths)
        });
        Self {
            text,
            character_lengths,
            word_starts,
            geometry,
            bounds: run_bounds,
            start: 0,
            continues: false,
        }
    }

    fn len(&self) -> usize {
        self.character_lengths.len()
    }

    /// Whether this run ends its line with a line break.
    fn ends_line(&self) -> bool {
        self.text.ends_with(['\n', '\r'])
    }
}

fn is_line_break(grapheme: &str) -> bool {
    matches!(grapheme, "\n" | "\r\n" | "\r")
}

/// The grapheme index at byte `offset`, counting a grapheme the offset falls inside as before it.
fn character_index(text: &str, offset: usize) -> usize {
    text.grapheme_indices(true)
        .take_while(|(start, _)| *start < offset)
        .count()
}

/// The position of the `index`-th character of the whole text, in its run. An index at the
/// end of a run that does not end in a line break sits at that run's end, never at the start
/// of the next run; after a line break it sits at the start of the next line.
fn position(runs: &[Run], ids: &[accesskit::NodeId], index: usize) -> accesskit::TextPosition {
    let last = runs.len() - 1;
    let run = runs
        .iter()
        .position(|run| {
            let end = run.start + run.len();
            index < end || (index == end && !run.ends_line())
        })
        .unwrap_or(last);
    accesskit::TextPosition {
        node: ids[run],
        character_index: index.saturating_sub(runs[run].start).min(runs[run].len()),
    }
}

/// The physical-pixel rectangle around every bounds in `all`.
fn union(all: &[Bounds<Pixels>], scale: f32) -> Option<accesskit::Rect> {
    let first = all.first()?;
    let mut rect = *first;
    for bounds in &all[1..] {
        rect = rect.union(bounds);
    }
    Some(accesskit::Rect {
        x0: f64::from(f32::from(rect.origin.x) * scale),
        y0: f64::from(f32::from(rect.origin.y) * scale),
        x1: f64::from(f32::from(rect.origin.x + rect.size.width) * scale),
        y1: f64::from(f32::from(rect.origin.y + rect.size.height) * scale),
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_refuses_oversized_grapheme() {
        let mut text = String::from("a");
        for _ in 0..128 {
            text.push('\u{0301}');
        }
        assert!(text.len() > usize::from(u8::MAX));
        assert_eq!(text.graphemes(true).count(), 1);
        assert!(A11yTextRuns::capture(&text, None, 1.0, |_| None).is_none());
    }

    #[test]
    fn capture_chunks_long_lines_at_u8_max() {
        let text = "a ".repeat(130);
        let runs = A11yTextRuns::capture(&text, None, 1.0, |_| None).expect("captured");
        assert_eq!(runs.runs.len(), 2);
        let [first, second] = runs.runs.as_slice() else {
            unreachable!();
        };
        assert_eq!(first.start, 0);
        assert_eq!(first.len(), RUN_CHARACTERS);
        assert_eq!(first.character_lengths, vec![1; RUN_CHARACTERS]);
        assert_eq!(first.word_starts, (2..=254).step_by(2).collect::<Vec<u8>>());
        assert!(first.continues);
        assert_eq!(second.start, RUN_CHARACTERS);
        assert_eq!(second.len(), 5);
        assert_eq!(second.character_lengths, vec![1; 5]);
        assert_eq!(second.word_starts, vec![1, 3]);
        assert!(!second.continues);
        assert_eq!(first.text, "a ".repeat(127) + "a");
        assert_eq!(second.text, " a a ");
    }
}
