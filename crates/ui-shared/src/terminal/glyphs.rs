use std::sync::Arc;

use gpui::{
    App, Bounds, Font, FontStyle, FontWeight, Pixels, ShapedLine, SharedString, StrikethroughStyle,
    TextAlign, TextRun, UnderlineStyle, Window, point, px,
};
use kg_domain::TerminalColors;
use kg_domain::{Cell, Grid, GridColor, Weight};

use crate::theme::terminal_color;

#[must_use]
pub fn steps(count: usize) -> f32 {
    f32::from(u16::try_from(count).unwrap_or(u16::MAX))
}

pub struct Glyphs {
    grid: Arc<Grid>,
    font: Font,
    font_size: Pixels,
    terminal: TerminalColors,
    cell_width: Pixels,
    pub lines: Vec<Option<ShapedLine>>,
    text: String,
    styles: Vec<(usize, Style)>,
    text_runs: Vec<TextRun>,
}

impl Glyphs {
    #[must_use]
    pub fn new(
        grid: &Arc<Grid>,
        font: &Font,
        font_size: Pixels,
        terminal: TerminalColors,
        cell_width: Pixels,
    ) -> Self {
        Self {
            grid: Arc::clone(grid),
            font: font.clone(),
            font_size,
            terminal,
            cell_width,
            lines: vec![None; grid.lines.len()],
            text: String::new(),
            styles: Vec::new(),
            text_runs: Vec::new(),
        }
    }

    pub fn reuse(
        &mut self,
        grid: &Arc<Grid>,
        font: &Font,
        font_size: Pixels,
        terminal: &TerminalColors,
        cell_width: Pixels,
    ) {
        let same_key = self.font_size == font_size
            && self.font == *font
            && self.terminal == *terminal
            && self.cell_width == cell_width;
        if same_key {
            if Arc::ptr_eq(&self.grid, grid) {
                return;
            }
            self.lines.resize(grid.lines.len(), None);
            for (index, line) in grid.lines.iter().enumerate() {
                if self.grid.lines.get(index) != Some(line) {
                    self.lines[index] = None;
                }
            }
            self.grid = Arc::clone(grid);
            return;
        }
        self.grid = Arc::clone(grid);
        self.font = font.clone();
        self.font_size = font_size;
        self.terminal = *terminal;
        self.cell_width = cell_width;
        self.lines.clear();
        self.lines.resize(grid.lines.len(), None);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub fg: GridColor,
    pub weight: Weight,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
}

impl Style {
    #[must_use]
    pub fn of(cell: &Cell) -> Self {
        Self {
            fg: cell.fg,
            weight: cell.weight,
            italic: cell.italic,
            underline: cell.underline,
            strikeout: cell.strikeout,
        }
    }
}

#[must_use]
pub fn runs(line: &[Cell]) -> (String, Vec<(usize, Style)>) {
    let mut text = String::new();
    let mut styles = Vec::new();
    runs_into(line, &mut text, &mut styles);
    (text, styles)
}

pub fn runs_into(line: &[Cell], text: &mut String, styles: &mut Vec<(usize, Style)>) {
    text.clear();
    text.reserve(
        line.iter()
            .map(|cell| 1 + cell.zerowidth.len())
            .sum::<usize>(),
    );
    styles.clear();
    styles.reserve(line.len());
    for cell in line {
        let start = text.len();
        text.push(cell.c);
        for extra in cell.zerowidth.iter() {
            text.push(extra);
        }
        let len = text.len() - start;
        let style = Style::of(cell);
        match styles.last_mut() {
            Some((run, last)) if *last == style => *run += len,
            _ => styles.push((len, style)),
        }
    }
}

pub fn background_spans(line: &[Cell], mut span: impl FnMut(usize, usize, GridColor)) {
    let mut current: Option<(usize, usize, GridColor)> = None;
    for (column, cell) in line.iter().enumerate() {
        if cell.bg == GridColor::Background {
            if let Some((start, len, color)) = current.take() {
                span(start, len, color);
            }
            continue;
        }
        match current {
            Some((start, len, color)) if color == cell.bg && start + len == column => {
                current = Some((start, len + 1, color));
            }
            Some((start, len, color)) => {
                span(start, len, color);
                current = Some((column, 1, cell.bg));
            }
            None => current = Some((column, 1, cell.bg)),
        }
    }
    if let Some((start, len, color)) = current {
        span(start, len, color);
    }
}

pub fn text_run(len: usize, style: Style, font: &Font, cx: &App) -> TextRun {
    let color = terminal_color(style.fg, cx);
    TextRun {
        len,
        font: Font {
            weight: if style.weight == Weight::Bold {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            style: if style.italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            ..font.clone()
        },
        color: if style.weight == Weight::Dim {
            color.opacity(crate::design::alpha::DIM_TEXT)
        } else {
            color
        },
        background_color: None,
        underline: style.underline.then_some(UnderlineStyle {
            thickness: px(crate::design::fixed::HAIRLINE),
            color: None,
            wavy: false,
        }),
        strikethrough: style.strikeout.then_some(StrikethroughStyle {
            thickness: px(crate::design::fixed::HAIRLINE),
            color: None,
        }),
    }
}

impl Glyphs {
    pub fn paint(
        &mut self,
        grid: &Arc<Grid>,
        bounds: Bounds<Pixels>,
        font: &Font,
        cell: gpui::Size<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let font_size = self.font_size;
        self.reuse(
            grid,
            font,
            font_size,
            &crate::theme::palette(cx).terminal(),
            cell.width,
        );
        let Glyphs {
            lines,
            text,
            styles,
            text_runs,
            ..
        } = self;
        for (index, line) in grid.lines.iter().enumerate() {
            if lines[index].is_none() {
                runs_into(line, text, styles);
                text_runs.clear();
                text_runs.reserve(styles.len());
                text_runs.extend(
                    styles
                        .iter()
                        .map(|(len, style)| text_run(*len, *style, font, cx)),
                );
                let shaped = window.text_system().shape_line(
                    SharedString::from(text.as_str()),
                    font_size,
                    text_runs,
                    Some(cell.width),
                );
                lines[index] = Some(shaped);
            }
            let origin = bounds.origin + point(px(0.), cell.height * steps(index));
            let failed = lines[index].as_ref().is_some_and(|shaped| {
                shaped
                    .paint(origin, cell.height, TextAlign::Left, None, window, cx)
                    .is_err()
            });
            if failed {
                lines[index] = None;
            }
        }
    }
}
