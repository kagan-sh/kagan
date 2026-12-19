use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::cell::Cell as TermCell;
use alacritty_terminal::term::color::{COUNT, Colors};
use alacritty_terminal::term::{LineDamageBounds, Term, TermDamage, TermMode};

use super::{Events, Screen};

const SMALL_INPUT: usize = 64;

fn colors_match(before: &Colors, after: &Colors) -> bool {
    (0..COUNT).all(|index| before[index] == after[index])
}

#[derive(PartialEq, Eq)]
struct Fields {
    title_rev: u64,
    cursor: Point,
    shown_cursor: Point,
    modes: TermMode,
    offset: usize,
    selection: Option<SelectionRange>,
}

impl Fields {
    fn now(screen: &Screen) -> Self {
        let content = screen.term.renderable_content();
        Self {
            title_rev: screen.change.title_rev,
            cursor: screen.term.grid().cursor.point,
            shown_cursor: content.cursor.point,
            modes: content.mode,
            offset: content.display_offset,
            selection: content.selection,
        }
    }
}

pub(super) struct Change {
    pub(super) title_rev: u64,
    shadow: Shadow,
    valid: bool,
    damage: Vec<LineDamageBounds>,
}

impl Change {
    pub(super) fn new(term: &Term<Events>) -> Self {
        Self {
            title_rev: 0,
            shadow: Shadow::capture(term),
            valid: true,
            damage: Vec::new(),
        }
    }

    pub(super) fn set_title(&mut self, title: &mut Option<String>, value: Option<String>) {
        if title.as_deref() == value.as_deref() {
            return;
        }
        *title = value;
        self.title_rev = self.title_rev.wrapping_add(1);
    }

    pub(super) fn scroll(&mut self, term: &mut Term<Events>, scroll: Scroll) {
        term.scroll_display(scroll);
        self.valid = false;
    }

    pub(super) fn invalidate(&mut self) {
        self.valid = false;
    }
}

pub(super) struct Shadow {
    cols: usize,
    rows: usize,
    offset: usize,
    cells: Vec<TermCell>,
    colors: Colors,
}

fn viewport_line(row: usize, offset: usize) -> Line {
    let row = i32::try_from(row).unwrap_or_default();
    let offset = i32::try_from(offset).unwrap_or_default();
    Line(row - offset)
}

impl Shadow {
    pub(super) fn capture<T: EventListener>(term: &Term<T>) -> Self {
        let cols = term.columns();
        let rows = term.screen_lines();
        let grid = term.grid();
        let offset = grid.display_offset();
        let mut cells = Vec::with_capacity(cols.saturating_mul(rows));
        for row in 0..rows {
            cells.extend(grid[viewport_line(row, offset)][..].iter().cloned());
        }
        Self {
            cols,
            rows,
            offset,
            cells,
            colors: *term.colors(),
        }
    }

    fn capture_into<T: EventListener>(&mut self, term: &Term<T>) {
        self.cols = term.columns();
        self.rows = term.screen_lines();
        let grid = term.grid();
        self.offset = grid.display_offset();
        self.cells.clear();
        self.cells.reserve(self.cols.saturating_mul(self.rows));
        for row in 0..self.rows {
            self.cells
                .extend(grid[viewport_line(row, self.offset)][..].iter().cloned());
        }
        self.colors = *term.colors();
    }

    fn same_colors<T: EventListener>(&self, term: &Term<T>) -> bool {
        colors_match(&self.colors, term.colors())
    }

    fn same_at<T: EventListener>(
        &self,
        term: &Term<T>,
        row: usize,
        column: usize,
        colors: bool,
    ) -> bool {
        let grid = term.grid();
        let before = &self.cells[row * self.cols + column];
        let after = &grid[viewport_line(row, self.offset)][Column(column)];
        (colors && before == after)
            || crate::grid::same_cell(before, after, &self.colors, term.colors())
    }

    fn changed_all<T: EventListener>(&self, term: &Term<T>, colors: bool) -> bool {
        (0..self.rows)
            .any(|row| (0..self.cols).any(|column| !self.same_at(term, row, column, colors)))
    }

    fn changed_bounds<T: EventListener>(
        &self,
        term: &Term<T>,
        bounds: &[LineDamageBounds],
        colors: bool,
    ) -> bool {
        bounds.iter().any(|bound| {
            let right = bound.right.min(self.cols.saturating_sub(1));
            bound.line < self.rows
                && bound.left <= right
                && (bound.left..=right)
                    .any(|column| !self.same_at(term, bound.line, column, colors))
        })
    }

    fn refresh<T: EventListener>(
        &mut self,
        term: &Term<T>,
        full: bool,
        bounds: &[LineDamageBounds],
    ) {
        let colors = *term.colors();
        let grid = term.grid();
        if full {
            for row in 0..self.rows {
                let source = &grid[viewport_line(row, self.offset)][..];
                let start = row * self.cols;
                for (slot, cell) in self.cells[start..start + self.cols].iter_mut().zip(source) {
                    *slot = cell.clone();
                }
            }
        } else {
            for bound in bounds {
                if bound.line >= self.rows || bound.left > bound.right {
                    continue;
                }
                let right = bound.right.min(self.cols.saturating_sub(1));
                let source = &grid[viewport_line(bound.line, self.offset)][..];
                let start = bound.line * self.cols;
                self.cells[start + bound.left..=start + right]
                    .clone_from_slice(&source[bound.left..=right]);
            }
        }
        self.colors = colors;
    }

    fn reconcile<T: EventListener>(&mut self, term: &Term<T>) -> bool {
        let before_colors = self.colors;
        let after_colors = *term.colors();
        let same_colors = colors_match(&before_colors, &after_colors);
        let grid = term.grid();
        let mut changed = false;
        for row in 0..self.rows {
            let source = &grid[viewport_line(row, self.offset)][..];
            let start = row * self.cols;
            for column in 0..self.cols {
                let before = &mut self.cells[start + column];
                let after = &source[column];
                let same = (same_colors && *before == *after)
                    || crate::grid::same_cell(before, after, &before_colors, &after_colors);
                if !same {
                    changed = true;
                }
                if *before != *after {
                    *before = after.clone();
                }
            }
        }
        self.colors = after_colors;
        changed
    }
}

impl Screen {
    pub(crate) fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.feed_changed(bytes).0
    }

    pub(crate) fn feed_changed(&mut self, bytes: &[u8]) -> (Vec<u8>, bool) {
        if !self.change.valid && bytes.len() <= SMALL_INPUT {
            self.sync_shadow();
        }
        let before = Fields::now(self);
        self.term.reset_damage();
        self.processor.advance(&mut self.term, bytes);
        let reply = self.replies();
        let after = Fields::now(self);
        if before != after {
            self.refresh_cheap(before.offset, &after);
            return (reply, true);
        }
        if !self.change.valid || self.change.shadow.offset != after.offset {
            self.sync_shadow();
            return (reply, true);
        }
        let full = self.take_damage();
        let change = &mut self.change;
        let shadow = &mut change.shadow;
        let colors = shadow.same_colors(&self.term);
        let changed = if full || after.offset != 0 {
            shadow.changed_all(&self.term, colors)
        } else {
            shadow.changed_bounds(&self.term, &change.damage, colors)
        };
        if changed {
            shadow.refresh(&self.term, full || after.offset != 0, &change.damage);
            return (reply, true);
        }
        let changed = shadow.reconcile(&self.term);
        (reply, changed)
    }

    fn refresh_cheap(&mut self, offset: usize, after: &Fields) {
        if !self.change.valid || offset != after.offset || after.offset != 0 {
            self.change.valid = false;
            return;
        }
        if self.change.shadow.offset != after.offset {
            self.change.valid = false;
            return;
        }
        if self.take_damage() {
            self.change.valid = false;
            return;
        }
        let change = &mut self.change;
        change.shadow.refresh(&self.term, false, &change.damage);
    }

    fn sync_shadow(&mut self) {
        self.change.shadow.capture_into(&self.term);
        self.change.valid = true;
    }

    fn take_damage(&mut self) -> bool {
        match self.term.damage() {
            TermDamage::Full => true,
            TermDamage::Partial(lines) => {
                self.change.damage.clear();
                self.change.damage.extend(lines);
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syncing_reuses_the_shadow_buffer() {
        let mut screen = Screen::new(80, 24);
        assert!(screen.feed_changed(b"hello").1);
        let pointer = screen.change.shadow.cells.as_ptr();
        screen.change.invalidate();
        assert!(screen.feed_changed(b"!").1);
        assert_eq!(screen.change.shadow.cells.as_ptr(), pointer);

        let mut shadow = Shadow::capture(&screen.term);
        let pointer = shadow.cells.as_ptr();
        shadow.capture_into(&screen.term);
        assert_eq!(shadow.cells.as_ptr(), pointer);
    }
}
