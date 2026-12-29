use std::sync::Arc;

use gpui::{App, BorderStyle, Bounds, Font, Pixels, Window, fill, outline, point};

use kg_domain::Grid;
use kg_kit::component::ActiveTheme as _;

use super::glyphs::Glyphs;
use super::{draws_cursor, paint_grid, steps};

#[derive(Default)]
pub struct GridRenderer {
    glyphs: Option<Glyphs>,
}

pub struct TerminalPaint<'a> {
    pub grid: &'a Arc<Grid>,
    pub bounds: Bounds<Pixels>,
    pub cell: gpui::Size<Pixels>,
    pub font: &'a Font,
    pub font_size: Pixels,
    pub live: bool,
    pub focused: bool,
    pub window_active: bool,
}

impl GridRenderer {
    pub fn paint(&mut self, paint: &TerminalPaint<'_>, window: &mut Window, cx: &mut App) {
        let selection = cx.theme().selection;
        paint_grid(paint.grid, paint.bounds, paint.cell, selection, window, cx);
        if draws_cursor(paint.live, paint.grid.cursor.is_some())
            && let Some(cursor) = paint.grid.cursor
        {
            let origin = paint.bounds.origin
                + point(
                    paint.cell.width * steps(cursor.column),
                    paint.cell.height * steps(cursor.line),
                );
            let bounds = Bounds::new(origin, paint.cell);
            let color = crate::theme::cursor_color(cx).opacity(crate::design::alpha::CURSOR_REST);
            window.paint_quad(if paint.focused && paint.window_active {
                fill(bounds, color)
            } else {
                outline(bounds, color, BorderStyle::Solid)
            });
        }
        let terminal = crate::theme::palette(cx).terminal();
        let glyphs = self.glyphs.get_or_insert_with(|| {
            Glyphs::new(
                paint.grid,
                paint.font,
                paint.font_size,
                terminal,
                paint.cell.width,
            )
        });
        glyphs.paint(paint.grid, paint.bounds, paint.font, paint.cell, window, cx);
    }
}
