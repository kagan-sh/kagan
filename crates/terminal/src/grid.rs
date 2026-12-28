use std::ops::Range;

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::{Cell as TermCell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color as TermColor, NamedColor, Rgb};
use kg_domain::{Ansi, Cell, Grid, GridColor, GridCursor, Motion, Mouse, Weight, ZeroWidth};

pub(crate) fn grid<T: EventListener>(term: &Term<T>) -> Grid {
    let content = term.renderable_content();
    let offset = i32::try_from(content.display_offset).unwrap_or_default();
    let rows = term.screen_lines();
    let history_size = term.grid().history_size();
    let mut lines = vec![Vec::with_capacity(term.columns()); rows];
    let mut selection: Vec<(usize, Range<usize>)> = Vec::new();
    let mut wrapped = vec![false; rows];
    let mut hyperlinks: Vec<(usize, Range<usize>, String)> = Vec::new();
    for indexed in content.display_iter {
        let row = usize::try_from(indexed.point.line.0 + offset).ok();
        let Some(line) = row.and_then(|row| lines.get_mut(row).map(|line| (row, line))) else {
            continue;
        };
        if content
            .selection
            .as_ref()
            .is_some_and(|range| range.contains(indexed.point))
        {
            let column = indexed.point.column.0;
            match selection.last_mut() {
                Some((row, columns)) if *row == line.0 && columns.end == column => {
                    columns.end += 1;
                }
                _ => selection.push((line.0, column..column + 1)),
            }
        }
        let column = indexed.point.column.0;
        if indexed.cell.flags.contains(Flags::WRAPLINE) {
            wrapped[line.0] = true;
        }
        if let Some(link) = indexed.cell.hyperlink() {
            match hyperlinks.last_mut() {
                Some((row, columns, uri))
                    if *row == line.0 && columns.end == column && uri == link.uri() =>
                {
                    columns.end += 1;
                }
                _ => hyperlinks.push((line.0, column..column + 1, link.uri().to_owned())),
            }
        }
        line.1.push(cell(indexed.cell, content.colors));
    }
    let point = content.cursor.point;
    let mode = content.mode;
    let cursor_row = usize::try_from(point.line.0 + offset).ok();
    Grid {
        lines,
        cursor: mode
            .contains(TermMode::SHOW_CURSOR)
            .then_some(cursor_row)
            .flatten()
            .filter(|line| *line < rows)
            .map(|line| GridCursor {
                line,
                column: point.column.0,
            }),
        app_cursor: mode.contains(TermMode::APP_CURSOR),
        bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
        selection,
        wrapped,
        hyperlinks,
        mouse: mode.intersects(TermMode::MOUSE_MODE).then(|| Mouse {
            motion: if mode.contains(TermMode::MOUSE_MOTION) {
                Motion::All
            } else if mode.contains(TermMode::MOUSE_DRAG) {
                Motion::Drag
            } else {
                Motion::Click
            },
            sgr: mode.contains(TermMode::SGR_MOUSE),
        }),
        display_offset: content.display_offset,
        history_size,
        version: 0,
    }
}

fn visible_char(cell: &TermCell) -> char {
    if cell.flags.contains(Flags::HIDDEN) {
        ' '
    } else {
        cell.c
    }
}

fn resolved_colors(cell: &TermCell, colors: &Colors) -> (GridColor, GridColor) {
    let (fg, bg) = (color(cell.fg, colors), color(cell.bg, colors));
    if cell.flags.contains(Flags::INVERSE) {
        (bg, fg)
    } else {
        (fg, bg)
    }
}

fn weight(flags: Flags) -> Weight {
    if flags.contains(Flags::BOLD) {
        Weight::Bold
    } else if flags.contains(Flags::DIM) {
        Weight::Dim
    } else {
        Weight::Normal
    }
}

fn cell(cell: &TermCell, colors: &Colors) -> Cell {
    let flags = cell.flags;
    let (fg, bg) = resolved_colors(cell, colors);
    Cell {
        c: visible_char(cell),
        zerowidth: cell.zerowidth().map_or_default(ZeroWidth::from),
        fg,
        bg,
        weight: weight(flags),
        italic: flags.contains(Flags::ITALIC),
        underline: flags.intersects(Flags::ALL_UNDERLINES),
        strikeout: flags.contains(Flags::STRIKEOUT),
    }
}

pub(crate) fn same_cell(
    before: &TermCell,
    after: &TermCell,
    before_colors: &Colors,
    after_colors: &Colors,
) -> bool {
    visible_char(before) == visible_char(after)
        && resolved_colors(before, before_colors) == resolved_colors(after, after_colors)
        && weight(before.flags) == weight(after.flags)
        && before.flags.contains(Flags::ITALIC) == after.flags.contains(Flags::ITALIC)
        && before.flags.intersects(Flags::ALL_UNDERLINES)
            == after.flags.intersects(Flags::ALL_UNDERLINES)
        && before.flags.contains(Flags::STRIKEOUT) == after.flags.contains(Flags::STRIKEOUT)
        && before.flags.contains(Flags::WRAPLINE) == after.flags.contains(Flags::WRAPLINE)
        && before.zerowidth().unwrap_or(&[]) == after.zerowidth().unwrap_or(&[])
        && match (before.hyperlink(), after.hyperlink()) {
            (None, None) => true,
            (Some(before), Some(after)) => before.uri() == after.uri(),
            _ => false,
        }
}

fn color(color: TermColor, colors: &Colors) -> GridColor {
    let index = match color {
        TermColor::Spec(rgb) => return rgb_color(rgb),
        TermColor::Indexed(index) => usize::from(index),
        TermColor::Named(
            NamedColor::Foreground
            | NamedColor::BrightForeground
            | NamedColor::DimForeground
            | NamedColor::Cursor,
        ) => return GridColor::Foreground,
        TermColor::Named(NamedColor::Background) => return GridColor::Background,
        TermColor::Named(name) => dim_index(name).unwrap_or(name as usize),
    };
    colors[index].map_or_else(|| palette(index), rgb_color)
}

/// The standard color a dim variant stands for, `0..8`.
pub(crate) fn dim_index(name: NamedColor) -> Option<usize> {
    Some(match name {
        NamedColor::DimBlack => 0,
        NamedColor::DimRed => 1,
        NamedColor::DimGreen => 2,
        NamedColor::DimYellow => 3,
        NamedColor::DimBlue => 4,
        NamedColor::DimMagenta => 5,
        NamedColor::DimCyan => 6,
        NamedColor::DimWhite => 7,
        _ => return None,
    })
}

fn rgb_color(Rgb { r, g, b }: Rgb) -> GridColor {
    GridColor::Rgb(r, g, b)
}

const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];

fn palette(index: usize) -> GridColor {
    if let Some(name) = Ansi::ALL.get(index) {
        return GridColor::Ansi(*name);
    }
    let (r, g, b) = if index < 232 {
        let cube = index - 16;
        (CUBE[cube / 36], CUBE[cube / 6 % 6], CUBE[cube % 6])
    } else {
        let level = u8::try_from(8 + 10 * (index.min(255) - 232)).unwrap_or(u8::MAX);
        (level, level, level)
    };
    GridColor::Rgb(r, g, b)
}

#[cfg(test)]
mod tests;
