use gpui::{App, Bounds, ElementId, Hsla, Pixels, Window, fill, point, px, size};
use kg_domain::{Grid, GridColor, TERMINAL_COLS, TERMINAL_ROWS};

pub mod glyphs;
pub mod mouse;

use glyphs::background_spans;

#[must_use]
pub fn scoped_id(terminal: Option<u32>, name: &'static str) -> ElementId {
    match terminal {
        None => ElementId::Name(name.into()),
        Some(number) => ElementId::NamedInteger(name.into(), u64::from(number) + 1),
    }
}

#[must_use]
pub fn steps(count: usize) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX))
}

#[must_use]
pub fn cell_size_from(advance: Option<Pixels>, font_size: Pixels) -> gpui::Size<Pixels> {
    let width = advance
        .filter(|width| *width > px(0.))
        .unwrap_or(font_size * 0.6);
    size(
        width,
        font_size * crate::design::geometry::shell::TERMINAL_LINE_HEIGHT,
    )
}

#[must_use]
pub fn dimensions(area: gpui::Size<Pixels>, cell: gpui::Size<Pixels>) -> (u16, u16) {
    let fits = |length: Pixels, step: Pixels, max: u16| {
        (1..=max)
            .take_while(|count| step * f32::from(*count) <= length)
            .last()
            .unwrap_or(0)
    };
    (
        fits(area.width, cell.width, *TERMINAL_COLS.end()).max(*TERMINAL_COLS.start()),
        fits(area.height, cell.height, *TERMINAL_ROWS.end()).max(*TERMINAL_ROWS.start()),
    )
}

#[must_use]
pub fn draws_cursor(live: bool, has_cursor: bool) -> bool {
    live && has_cursor
}

pub fn paint_grid(
    grid: &Grid,
    bounds: Bounds<Pixels>,
    cell: gpui::Size<Pixels>,
    selection: Hsla,
    window: &mut Window,
    cx: &mut App,
) {
    let at = |line: usize, column: usize| {
        bounds.origin + point(cell.width * steps(column), cell.height * steps(line))
    };
    for (index, line) in grid.lines.iter().enumerate() {
        background_spans(line, |column, columns, color: GridColor| {
            let width = cell.width * steps(columns);
            let area = Bounds::new(at(index, column), size(width, cell.height));
            window.paint_quad(fill(area, crate::theme::terminal_color(color, cx)));
        });
    }
    for (index, columns) in &grid.selection {
        let width = cell.width * steps(columns.len());
        let area = Bounds::new(at(*index, columns.start), size(width, cell.height));
        window.paint_quad(fill(area, selection));
    }
}
