use alacritty_terminal::grid::{Dimensions, GridCell};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

use super::{MAX_COLS, MAX_ROWS, Screen, Snapshot};

pub(super) const ATTRIBUTES: [(Flags, u8); 7] = [
    (Flags::BOLD, 1),
    (Flags::DIM, 2),
    (Flags::ITALIC, 3),
    (Flags::ALL_UNDERLINES, 4),
    (Flags::INVERSE, 7),
    (Flags::HIDDEN, 8),
    (Flags::STRIKEOUT, 9),
];

impl Screen {
    pub(crate) fn transcript(&self) -> String {
        let history = i32::try_from(self.term.grid().history_size()).unwrap_or(i32::MAX);
        let last_row = i32::try_from(self.term.screen_lines()).unwrap_or(i32::MAX) - 1;
        let last_column = self.term.columns().saturating_sub(1);
        self.term.bounds_to_string(
            Point::new(Line(-history), Column(0)),
            Point::new(Line(last_row), Column(last_column)),
        )
    }

    pub(crate) fn transcript_lines(&self, count: usize) -> String {
        if count == 0 {
            return String::new();
        }
        let grid = self.term.grid();
        let cols = grid.columns();
        let history = i32::try_from(grid.history_size()).unwrap_or(i32::MAX);
        let last_row = i32::try_from(self.term.screen_lines()).unwrap_or(i32::MAX) - 1;
        let last_column = self.term.columns().saturating_sub(1);
        let first = -history;
        let mut chunks: Vec<(String, bool)> = Vec::new();
        let mut separators = 0usize;
        for row in (first..=last_row).rev() {
            let wrapped = cols > 0
                && grid[Line(row)][Column(cols - 1)]
                    .flags
                    .contains(Flags::WRAPLINE);
            let separator = row < last_row && !wrapped;
            if separator {
                separators += 1;
                if separators > count {
                    break;
                }
            }
            let text = self.term.bounds_to_string(
                Point::new(Line(row), Column(0)),
                Point::new(Line(row), Column(last_column)),
            );
            chunks.push((text, separator));
        }
        let total_rows = usize::try_from(last_row - first + 1).unwrap_or(0);
        let complete = chunks.len() == total_rows;
        let mut suffix = String::new();
        for (chunk, separator) in chunks.into_iter().rev() {
            suffix.push_str(&chunk);
            if separator {
                suffix.push('\n');
            }
        }
        last_lines(&suffix, count, complete)
    }

    pub(crate) fn tail(&self, cap: usize) -> String {
        if cap == 0 {
            return String::new();
        }
        let grid = self.term.grid();
        let cols = grid.columns();
        let history = i32::try_from(grid.history_size()).unwrap_or(i32::MAX);
        let last_row = i32::try_from(self.term.screen_lines()).unwrap_or(i32::MAX) - 1;
        let last_column = self.term.columns().saturating_sub(1);
        let mut chunks: Vec<(String, bool)> = Vec::new();
        let mut total = 0usize;
        for row in (-history..=last_row).rev() {
            let text = self.term.bounds_to_string(
                Point::new(Line(row), Column(0)),
                Point::new(Line(row), Column(last_column)),
            );
            let wrapped = cols > 0
                && grid[Line(row)][Column(cols - 1)]
                    .flags
                    .contains(Flags::WRAPLINE);
            let separator = row < last_row && !wrapped;
            total += text.len() + usize::from(separator);
            chunks.push((text, separator));
            if total >= cap {
                break;
            }
        }
        let mut text = String::with_capacity(total);
        for (chunk, separator) in chunks.into_iter().rev() {
            text.push_str(&chunk);
            if separator {
                text.push('\n');
            }
        }
        newest(text, cap)
    }

    #[cfg(test)]
    pub(crate) fn snapshot(&self) -> Snapshot {
        self.snapshot_within(super::SNAPSHOT_MAX)
    }

    pub(crate) fn snapshot_within(&self, limit: usize) -> Snapshot {
        let cols = u16::try_from(self.term.columns()).unwrap_or(MAX_COLS);
        let rows = u16::try_from(self.term.screen_lines()).unwrap_or(MAX_ROWS);
        let visible = self.visible_replay();
        let padding = usize::from(rows.saturating_sub(1)).saturating_mul(2);
        if visible.len().saturating_add(padding) > limit {
            return Snapshot {
                cols,
                rows,
                replay: Vec::new(),
                history_dropped: 0,
                screen_kept: false,
            };
        }
        let budget = limit.saturating_sub(visible.len());
        let grid = self.term.grid();
        let columns = grid.columns();
        let history = grid.history_size();
        let mut kept: Vec<String> = Vec::new();
        let mut size = 0usize;
        for age in 1..=history {
            let Ok(age) = i32::try_from(age) else {
                break;
            };
            let mut line = String::from("\x1b[0m");
            let mut style = (
                Color::Named(NamedColor::Foreground),
                Color::Named(NamedColor::Background),
                Flags::empty(),
            );
            push_row(&mut line, grid, Line(-age), columns, &mut style);
            if size + line.len() + padding > budget {
                break;
            }
            size += line.len();
            kept.push(line);
        }
        let dropped = history - kept.len();
        let mut replay =
            Vec::with_capacity(size + if kept.is_empty() { 0 } else { padding } + visible.len());
        for line in kept.iter().rev() {
            replay.extend_from_slice(line.as_bytes());
        }
        if !kept.is_empty() {
            for _ in 1..rows {
                replay.extend_from_slice(b"\r\n");
            }
        }
        replay.extend_from_slice(visible.as_bytes());
        Snapshot {
            cols,
            rows,
            replay,
            history_dropped: u32::try_from(dropped).unwrap_or(u32::MAX),
            screen_kept: true,
        }
    }

    pub(super) fn visible_replay(&self) -> String {
        let grid = self.term.grid();
        let cols = grid.columns();
        let rows = grid.screen_lines();
        let mut out = String::from("\x1b[H\x1b[2J\x1b[0m");
        let mut style = (
            Color::Named(NamedColor::Foreground),
            Color::Named(NamedColor::Background),
            Flags::empty(),
        );
        for row in 0..rows {
            let Ok(index) = i32::try_from(row) else {
                break;
            };
            push_row(&mut out, grid, Line(index), cols, &mut style);
            if row + 1 == rows && out.ends_with("\r\n") {
                out.truncate(out.len() - 2);
            }
        }
        out
    }
}

pub(super) fn last_lines(text: &str, count: usize, complete: bool) -> String {
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= count {
        return if complete {
            text.to_owned()
        } else {
            lines.join("\n")
        };
    }
    lines[lines.len() - count..].join("\n")
}

pub(super) fn newest(text: String, cap: usize) -> String {
    if text.len() <= cap {
        return text;
    }
    let mut start = text.len() - cap;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_owned()
}

fn push_row(
    out: &mut String,
    grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>,
    line: Line,
    cols: usize,
    style: &mut (Color, Color, Flags),
) {
    let wrapped = cols > 0 && grid[line][Column(cols - 1)].flags.contains(Flags::WRAPLINE);
    let end = if wrapped {
        cols
    } else {
        used_end(grid, line, cols)
    };
    for column in 0..end {
        let cell = &grid[line][Column(column)];
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let wanted = (cell.fg, cell.bg, painted(cell.flags));
        if wanted != *style {
            *style = wanted;
            write_sgr(out, *style);
        }
        out.push(cell.c);
        if let Some(extra) = cell.zerowidth() {
            for c in extra {
                out.push(*c);
            }
        }
    }
    if !wrapped {
        out.push_str("\r\n");
    }
}

fn used_end(
    grid: &alacritty_terminal::grid::Grid<alacritty_terminal::term::cell::Cell>,
    line: Line,
    cols: usize,
) -> usize {
    let mut end = 0;
    for column in 0..cols {
        let cell = &grid[line][Column(column)];
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        if !cell.is_empty() {
            let width = if cell.flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            end = column + width;
        }
    }
    end.min(cols)
}

pub(super) fn painted(flags: Flags) -> Flags {
    flags.intersection(
        Flags::BOLD
            | Flags::DIM
            | Flags::ITALIC
            | Flags::ALL_UNDERLINES
            | Flags::INVERSE
            | Flags::HIDDEN
            | Flags::STRIKEOUT,
    )
}

pub(super) fn write_sgr(out: &mut impl std::fmt::Write, (fg, bg, flags): (Color, Color, Flags)) {
    let _ = out.write_str("\x1b[0");
    for (flag, code) in ATTRIBUTES {
        if flags.intersects(flag) {
            let _ = write!(out, ";{code}");
        }
    }
    let _ = out.write_char(';');
    write_color(out, fg, false);
    let _ = out.write_char(';');
    write_color(out, bg, true);
    let _ = out.write_char('m');
}

pub(super) fn write_color(out: &mut impl std::fmt::Write, color: Color, background: bool) {
    let base = if background { 40 } else { 30 };
    match color {
        Color::Named(name) => match crate::grid::dim_index(name) {
            Some(index) => {
                let _ = write!(out, "{}", base + index);
            }
            None => match name as usize {
                index @ 0..8 => {
                    let _ = write!(out, "{}", base + index);
                }
                index @ 8..16 => {
                    let _ = write!(out, "{}", base + 60 + index - 8);
                }
                _ => {
                    let _ = write!(out, "{}", base + 9);
                }
            },
        },
        Color::Indexed(index) => {
            let _ = write!(out, "{};5;{index}", base + 8);
        }
        Color::Spec(Rgb { r, g, b }) => {
            let _ = write!(out, "{};2;{r};{g};{b}", base + 8);
        }
    }
}
