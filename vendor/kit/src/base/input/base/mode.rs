use std::ops::Range;

use ropey::Rope;

use super::DisplayMap;
use crate::base::input::{InputEdit, rope_ext::RopeExt as _};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct TabSize {
    pub tab_size: usize,
    pub hard_tabs: bool,
}

impl Default for TabSize {
    fn default() -> Self {
        Self {
            tab_size: 2,
            hard_tabs: false,
        }
    }
}

impl TabSize {
    fn to_string(&self) -> String {
        if self.hard_tabs {
            "\t".into()
        } else {
            " ".repeat(self.tab_size)
        }
    }
}

impl LayoutMode {
    #[inline]
    pub(super) fn is_indentable(&self) -> bool {
        matches!(self, LayoutMode::PlainText { .. })
    }

    #[inline]
    pub(super) fn tab_size(&self) -> TabSize {
        match self {
            LayoutMode::PlainText { tab, .. } => *tab,
            _ => TabSize::default(),
        }
    }
}

#[derive(Clone)]
pub(crate) enum LayoutMode {
    PlainText {
        tab: TabSize,
        rows: usize,
    },
    AutoGrow {
        rows: usize,
        min_rows: usize,
        max_rows: usize,
    },
}

impl Default for LayoutMode {
    fn default() -> Self {
        LayoutMode::plain_text()
    }
}

impl LayoutMode {
    pub(super) fn plain_text() -> Self {
        LayoutMode::PlainText {
            tab: TabSize::default(),
            rows: 1,
        }
    }

    pub(super) fn auto_grow(min_rows: usize, max_rows: usize) -> Self {
        LayoutMode::AutoGrow {
            rows: min_rows,
            min_rows,
            max_rows,
        }
    }

    #[inline]
    pub(super) fn is_auto_grow(&self) -> bool {
        matches!(self, LayoutMode::AutoGrow { .. })
    }

    pub(super) fn set_rows(&mut self, new_rows: usize) {
        match self {
            LayoutMode::PlainText { rows, .. } => *rows = new_rows,
            LayoutMode::AutoGrow {
                rows,
                min_rows,
                max_rows,
            } => *rows = new_rows.clamp(*min_rows, *max_rows),
        }
    }

    pub(super) fn update_auto_grow(&mut self, display_map: &DisplayMap) {
        if !self.is_auto_grow() {
            return;
        }
        self.set_rows(display_map.wrap_row_count());
    }

    pub(super) fn rows(&self) -> usize {
        match self {
            LayoutMode::PlainText { rows, .. } => *rows,
            LayoutMode::AutoGrow { rows, .. } => *rows,
        }
        .max(1)
    }

    #[allow(unused)]
    pub(super) fn max_rows(&self) -> usize {
        match self {
            LayoutMode::AutoGrow { max_rows, .. } => *max_rows,
            _ => usize::MAX,
        }
    }
}

pub(super) fn replacement_input_edit(
    old_text: &Rope,
    new_text: &Rope,
    selected_range: &Range<usize>,
    change_text: &str,
) -> InputEdit {
    let start_byte = selected_range.start.min(old_text.len());
    let old_end_byte = selected_range.end.min(old_text.len()).max(start_byte);
    let new_end_byte = (start_byte + change_text.len()).min(new_text.len());

    InputEdit {
        start_byte,
        old_end_byte,
        new_end_byte,
        start_position: old_text.offset_to_point(start_byte),
        old_end_position: old_text.offset_to_point(old_end_byte),
        new_end_position: new_text.offset_to_point(new_end_byte),
    }
}

use crate::base::input::{
    Indent, IndentInline, InputBaseState, InputModeKind, Outdent, OutdentInline,
};
use gpui::{Context, Window};

impl<M: InputModeKind> InputBaseState<M> {
    pub(super) fn indent_inline(
        &mut self,
        _: &IndentInline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_editable() {
            cx.propagate();
            return;
        }
        if !self.indent_with_tab {
            self.replace_text_in_range_silent(None, "\t", window, cx);
            return;
        }
        if !self.is_multi_line() || !self.mode.is_indentable() {
            cx.propagate();
            return;
        }
        let text = self.mode.tab_size().to_string();
        self.replace_text_in_range_silent(None, &text, window, cx);
    }

    pub(super) fn indent_block(&mut self, _: &Indent, _: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
    }

    pub(super) fn outdent_inline(
        &mut self,
        _: &OutdentInline,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.propagate();
    }

    pub(super) fn outdent_block(&mut self, _: &Outdent, _: &mut Window, cx: &mut Context<Self>) {
        cx.propagate();
    }
}
