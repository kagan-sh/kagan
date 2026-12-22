use alacritty_terminal::grid::Dimensions as _;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;

use super::Screen;

/// The kept text as lines, oldest first, with the grid's row count and how many of the last rows are on screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub lines: Vec<KeptLine>,
    pub rows: usize,
    pub on_screen: usize,
}

/// One line as the program printed it: rows the terminal wrapped are joined, and `row` is the
/// first of them, counted from the oldest kept row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptLine {
    pub text: String,
    pub row: usize,
}

impl Screen {
    // A row whose last cell wraps continues on the next row, so the two are one line.
    pub(crate) fn kept(&self) -> Kept {
        let grid = self.term.grid();
        let history = grid.history_size();
        let screen = self.term.screen_lines();
        let first = -i32::try_from(history).unwrap_or(i32::MAX);
        let last_row = i32::try_from(screen).unwrap_or(i32::MAX) - 1;
        let last_column = Column(self.term.columns().saturating_sub(1));
        let mut lines: Vec<KeptLine> = Vec::new();
        let mut wrapped = false;
        for (row, line) in (first..=last_row).enumerate() {
            let text = self.term.bounds_to_string(
                Point::new(Line(line), Column(0)),
                Point::new(Line(line), last_column),
            );
            match lines.last_mut() {
                Some(open) if wrapped => open.text.push_str(&text),
                _ => lines.push(KeptLine { text, row }),
            }
            wrapped = grid[Line(line)][last_column]
                .flags
                .contains(Flags::WRAPLINE);
        }
        Kept {
            lines,
            rows: history + screen,
            on_screen: screen,
        }
    }
}
