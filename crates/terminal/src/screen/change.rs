use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell as TermCell, Flags};
use alacritty_terminal::term::color::{COUNT, Colors};
use alacritty_terminal::term::{LineDamageBounds, Term};

fn colors_match(before: &Colors, after: &Colors) -> bool {
    (0..COUNT).all(|index| before[index] == after[index])
}

pub(super) struct Change {
    pub(super) title_rev: u64,
    pub(super) shadow: Shadow,
    pub(super) valid: bool,
    pub(super) damage: Vec<LineDamageBounds>,
}

impl Change {
    pub(super) fn new(term: &Term<impl EventListener>) -> Self {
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

    pub(super) fn scroll(&mut self, term: &mut Term<impl EventListener>, scroll: Scroll) {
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
    pub(super) offset: usize,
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

    pub(super) fn capture_into<T: EventListener>(&mut self, term: &Term<T>) {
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

    pub(super) fn same_colors<T: EventListener>(&self, term: &Term<T>) -> bool {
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

    pub(super) fn changed_all<T: EventListener>(&self, term: &Term<T>, colors: bool) -> bool {
        (0..self.rows)
            .any(|row| (0..self.cols).any(|column| !self.same_at(term, row, column, colors)))
    }

    pub(super) fn changed_bounds<T: EventListener>(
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

    pub(super) fn refresh<T: EventListener>(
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

    pub(super) fn adopt_colors<T: EventListener>(&mut self, term: &Term<T>) {
        self.colors = *term.colors();
    }

    pub(super) fn reconcile_cursor<T: EventListener>(&mut self, term: &Term<T>) -> bool {
        let grid = term.grid();
        let cursor = &grid.cursor;
        let Ok(row) = usize::try_from(cursor.point.line.0) else {
            return false;
        };
        if row >= self.rows || self.cols == 0 {
            return false;
        }
        let mut column = cursor.point.column.0;
        if !cursor.input_needs_wrap {
            column = column.saturating_sub(1);
        }
        let line = viewport_line(row, self.offset);
        if column >= self.cols {
            return false;
        }
        if grid[line][Column(column)]
            .flags
            .contains(Flags::WIDE_CHAR_SPACER)
        {
            column = column.saturating_sub(1);
        }
        let before = &self.cells[row * self.cols + column];
        let after = &grid[line][Column(column)];
        if before == after || crate::grid::same_cell(before, after, &self.colors, term.colors()) {
            return false;
        }
        self.cells[row * self.cols + column] = after.clone();
        true
    }

    pub(super) fn reconcile<T: EventListener>(&mut self, term: &Term<T>) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::Screen;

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
