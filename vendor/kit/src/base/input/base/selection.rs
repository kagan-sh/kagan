use crate::base::input::InputModeKind;
use std::ops::Range;

use gpui::{Context, Window};
use ropey::Rope;
use sum_tree::Bias;

use super::{InputBaseState, RopeExt as _, cursor::CursorSelection};
use crate::base::text_boundary::word_range_from_chars;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub(super) struct CursorId(usize);

impl CursorId {
    pub(super) fn new(id: usize) -> Self {
        Self(id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SelectionUnitKind {
    Word,
    Line,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SelectionUnit {
    pub(super) range: CursorSelection,
    pub(super) kind: SelectionUnitKind,
}

impl<M: InputModeKind> InputBaseState<M> {
    pub(super) fn select_word(&mut self, offset: usize, _: &mut Window, cx: &mut Context<Self>) {
        let range = if self.masked {
            0..self.text.len()
        } else {
            let Some(range) = TextSelector::word_range(&self.text, offset) else {
                return;
            };
            range
        };

        self.undo_manager.break_transaction_coalescing();
        self.selections.remove_all_but_active();
        self.set_selection(range.start, range.end);
        self.selected_unit = Some(SelectionUnit {
            range: *self.active_selection(),
            kind: SelectionUnitKind::Word,
        });
        cx.notify()
    }

    pub(super) fn select_line(&mut self, offset: usize, _: &mut Window, cx: &mut Context<Self>) {
        let range = TextSelector::line_range(&self.text, offset);
        self.undo_manager.break_transaction_coalescing();
        self.selections.remove_all_but_active();
        self.set_selection(range.start, range.end);
        self.selected_unit = Some(SelectionUnit {
            range: *self.active_selection(),
            kind: SelectionUnitKind::Line,
        });
        cx.notify()
    }

    pub(super) fn snap_to_selected_unit(&self, offset: usize) -> usize {
        let Some(selected) = self.selected_unit else {
            return offset;
        };
        let forward = offset > selected.range.end;
        if !forward && offset >= selected.range.start {
            return offset;
        }
        match selected.kind {
            SelectionUnitKind::Word => {
                let at = if forward {
                    self.text.clip_offset(offset - 1, Bias::Left)
                } else {
                    offset
                };
                TextSelector::word_range(&self.text, at)
                    .map_or(offset, |word| if forward { word.end } else { word.start })
            }
            SelectionUnitKind::Line => {
                let line = TextSelector::line_range(&self.text, offset);
                if forward { line.end } else { line.start }
            }
        }
    }
}

struct TextSelector;
impl TextSelector {
    pub(crate) fn line_range(text: &Rope, offset: usize) -> Range<usize> {
        let offset = text.clip_offset(offset, Bias::Left);
        let row = text.offset_to_point(offset).row;
        let start = text.line_start_offset(row);
        let end = text.line_end_offset(row);

        start..end
    }

    pub(crate) fn word_range(text: &Rope, offset: usize) -> Option<Range<usize>> {
        let mut offset = text.clip_offset(offset, Bias::Left);
        if offset == text.len() {
            let last = text
                .chars_at(offset)
                .reversed()
                .next()
                .filter(|c| !matches!(c, '\n' | '\r'))?;
            offset -= last.len_utf8();
        }
        let char = text.char_at(offset)?;

        let end = offset + char.len_utf8();
        let prev_chars = text.chars_at(offset).reversed().take(128);
        let next_chars = text.chars_at(end).take(128);
        Some(word_range_from_chars(offset, char, prev_chars, next_chars))
    }
}
