use std::borrow::Borrow;

use serde::{Deserialize, Serialize};

use kg_terminal::{Ansi, Cell, Color, Cursor, Grid, Motion, Mouse, Weight, ZeroWidth};

use crate::Flag;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridSnapshot {
    pub lines: Vec<Vec<GridCell>>,
    pub cursor: Option<GridCursor>,
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    pub mouse: Option<GridMouse>,
    pub selection: Vec<GridSelection>,
    pub wrapped: Vec<bool>,
    pub hyperlinks: Vec<GridHyperlink>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridCell {
    pub c: char,
    pub zerowidth: Vec<char>,
    pub fg: GridColor,
    pub bg: GridColor,
    pub weight: GridWeight,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridCursor {
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridMouse {
    pub motion: GridMotion,
    pub sgr: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridSelection {
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridHyperlink {
    pub line: usize,
    pub start: usize,
    pub end: usize,
    pub uri: String,
}

impl From<&Grid> for GridSnapshot {
    fn from(grid: &Grid) -> Self {
        Self {
            lines: grid
                .lines
                .iter()
                .map(|line| line.iter().map(GridCell::from).collect())
                .collect(),
            cursor: grid.cursor.map(GridCursor::from),
            app_cursor: grid.app_cursor,
            bracketed_paste: grid.bracketed_paste,
            mouse: grid.mouse.map(GridMouse::from),
            selection: grid
                .selection
                .iter()
                .map(|(line, columns)| GridSelection {
                    line: *line,
                    start: columns.start,
                    end: columns.end,
                })
                .collect(),
            wrapped: grid.wrapped.clone(),
            hyperlinks: grid
                .hyperlinks
                .iter()
                .map(|(line, columns, uri)| GridHyperlink {
                    line: *line,
                    start: columns.start,
                    end: columns.end,
                    uri: uri.clone(),
                })
                .collect(),
        }
    }
}

impl From<GridSnapshot> for Grid {
    fn from(snapshot: GridSnapshot) -> Self {
        Self {
            lines: snapshot
                .lines
                .into_iter()
                .map(|line| line.into_iter().map(Cell::from).collect())
                .collect(),
            cursor: snapshot.cursor.map(Cursor::from),
            app_cursor: snapshot.app_cursor,
            bracketed_paste: snapshot.bracketed_paste,
            mouse: snapshot.mouse.map(Mouse::from),
            selection: snapshot
                .selection
                .into_iter()
                .map(|selection| (selection.line, selection.start..selection.end))
                .collect(),
            wrapped: snapshot.wrapped,
            hyperlinks: snapshot
                .hyperlinks
                .into_iter()
                .map(|link| (link.line, link.start..link.end, link.uri))
                .collect(),
        }
    }
}

impl From<&Cell> for GridCell {
    fn from(cell: &Cell) -> Self {
        Self {
            c: cell.c,
            zerowidth: cell.zerowidth.iter().collect(),
            fg: cell.fg.into(),
            bg: cell.bg.into(),
            weight: cell.weight.into(),
            italic: cell.italic,
            underline: cell.underline,
            strikeout: cell.strikeout,
        }
    }
}

impl From<GridCell> for Cell {
    fn from(cell: GridCell) -> Self {
        let GridCell {
            c,
            zerowidth,
            fg,
            bg,
            weight,
            italic,
            underline,
            strikeout,
        } = cell;
        Self {
            c,
            zerowidth: ZeroWidth::from(zerowidth),
            fg: fg.into(),
            bg: bg.into(),
            weight: weight.into(),
            italic,
            underline,
            strikeout,
        }
    }
}

macro_rules! wire_enum {
    ($wire:ident => $own:ident { $($variant:ident $(($($field:ident: $type:ty),+))?),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $wire { $($variant $(($($type),+))?),+ }
        impl From<$wire> for $own {
            fn from(value: $wire) -> Self { match value { $($wire::$variant $(($($field),+))? => $own::$variant $(($($field.into()),+))?,)+ } }
        }
        impl From<$own> for $wire {
            fn from(value: $own) -> Self { match value { $($own::$variant $(($($field),+))? => $wire::$variant $(($($field.into()),+))?,)+ } }
        }
    };
}

wire_enum!(GridColor => Color {
    Foreground, Background, Ansi(ansi: GridAnsi), Rgb(r: u8, g: u8, b: u8),
});

wire_enum!(GridAnsi => Ansi {
    Black, Red, Green, Yellow, Blue, Magenta, Cyan, White, BrightBlack, BrightRed, BrightGreen,
    BrightYellow, BrightBlue, BrightMagenta, BrightCyan, BrightWhite,
});

wire_enum!(GridWeight => Weight { Normal, Bold, Dim });
wire_enum!(GridMotion => Motion { Click, Drag, All });

impl From<Cursor> for GridCursor {
    fn from(cursor: Cursor) -> Self {
        Self {
            line: cursor.line,
            column: cursor.column,
        }
    }
}

impl From<GridCursor> for Cursor {
    fn from(cursor: GridCursor) -> Self {
        Self {
            line: cursor.line,
            column: cursor.column,
        }
    }
}

impl From<Mouse> for GridMouse {
    fn from(mouse: Mouse) -> Self {
        Self {
            motion: mouse.motion.into(),
            sgr: mouse.sgr,
        }
    }
}

impl From<GridMouse> for Mouse {
    fn from(mouse: GridMouse) -> Self {
        Self {
            motion: mouse.motion.into(),
            sgr: mouse.sgr,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactGrid {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<u32>,
    #[serde(default)]
    pub rows: Vec<CompactRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<GridCursor>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub app_cursor: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bracketed_paste: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouse: Option<GridMouse>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selection: Vec<GridSelection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrapped: Vec<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hyperlinks: Vec<GridHyperlink>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactRow {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<StyledSpan>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StyledSpan {
    pub text: String,
    #[serde(default = "foreground", skip_serializing_if = "is_foreground")]
    pub fg: GridColor,
    #[serde(default = "background", skip_serializing_if = "is_background")]
    pub bg: GridColor,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: Flag,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: Flag,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: Flag,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dim: Flag,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inverse: Flag,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strikeout: Flag,
}

impl Default for StyledSpan {
    fn default() -> Self {
        Self {
            text: String::new(),
            fg: GridColor::Foreground,
            bg: GridColor::Background,
            bold: false,
            italic: false,
            underline: false,
            dim: false,
            inverse: false,
            strikeout: false,
        }
    }
}

fn foreground() -> GridColor {
    GridColor::Foreground
}

fn background() -> GridColor {
    GridColor::Background
}

fn is_foreground(color: &impl Borrow<GridColor>) -> bool {
    *color.borrow() == GridColor::Foreground
}

fn is_background(color: &impl Borrow<GridColor>) -> bool {
    *color.borrow() == GridColor::Background
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridRowDiff {
    pub row: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<StyledSpan>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridUpdate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<GridRowDiff>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<GridMeta>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<GridCursor>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub app_cursor: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bracketed_paste: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouse: Option<GridMouse>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selection: Vec<GridSelection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrapped: Vec<bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hyperlinks: Vec<GridHyperlink>,
}

impl StyledSpan {
    fn from_cell(cell: &GridCell) -> Self {
        let mut span = Self {
            fg: cell.fg,
            bg: cell.bg,
            bold: cell.weight == GridWeight::Bold,
            italic: cell.italic,
            underline: cell.underline,
            dim: cell.weight == GridWeight::Dim,
            strikeout: cell.strikeout,
            ..Self::default()
        };
        span.push(cell);
        span
    }

    fn same_style(&self, cell: &GridCell) -> bool {
        !self.inverse
            && self.fg == cell.fg
            && self.bg == cell.bg
            && self.bold == (cell.weight == GridWeight::Bold)
            && self.dim == (cell.weight == GridWeight::Dim)
            && self.italic == cell.italic
            && self.underline == cell.underline
            && self.strikeout == cell.strikeout
    }

    fn push(&mut self, cell: &GridCell) {
        self.text.push(cell.c);
        self.text.extend(cell.zerowidth.iter().copied());
    }
}

impl From<&[GridCell]> for CompactRow {
    fn from(cells: &[GridCell]) -> Self {
        let mut spans: Vec<StyledSpan> = Vec::new();
        for cell in cells {
            match spans.last_mut() {
                Some(span) if span.same_style(cell) => span.push(cell),
                _ => spans.push(StyledSpan::from_cell(cell)),
            }
        }
        Self { spans }
    }
}

impl CompactRow {
    #[must_use]
    pub fn to_cells(&self) -> Vec<GridCell> {
        let mut cells = Vec::new();
        for span in &self.spans {
            let weight = if span.bold {
                GridWeight::Bold
            } else if span.dim {
                GridWeight::Dim
            } else {
                GridWeight::Normal
            };
            for (c, zerowidth) in split_text(&span.text) {
                cells.push(GridCell {
                    c,
                    zerowidth,
                    fg: span.fg,
                    bg: span.bg,
                    weight,
                    italic: span.italic,
                    underline: span.underline,
                    strikeout: span.strikeout,
                });
            }
        }
        cells
    }
}

fn is_zero_width(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{036F}'
            | '\u{0483}'..='\u{0489}'
            | '\u{0591}'..='\u{05BD}'
            | '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{06D6}'..='\u{06ED}'
            | '\u{0E31}'
            | '\u{0E34}'..='\u{0E3A}'
            | '\u{0E47}'..='\u{0E4E}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE00}'..='\u{FE0F}'
            | '\u{FE20}'..='\u{FE2F}'
            | '\u{FEFF}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

fn split_text(text: &str) -> Vec<(char, Vec<char>)> {
    let mut cells: Vec<(char, Vec<char>)> = Vec::new();
    for c in text.chars() {
        match cells.last_mut() {
            Some(last) if is_zero_width(c) => last.1.push(c),
            _ => cells.push((c, Vec::new())),
        }
    }
    cells
}

impl CompactGrid {
    #[must_use]
    pub fn from_grid(grid: &Grid) -> Self {
        Self::from(&GridSnapshot::from(grid))
    }

    #[must_use]
    pub fn from_snapshot(snapshot: &GridSnapshot) -> Self {
        Self {
            terminal: None,
            rows: snapshot
                .lines
                .iter()
                .map(|line| CompactRow::from(line.as_slice()))
                .collect(),
            cursor: snapshot.cursor,
            app_cursor: snapshot.app_cursor,
            bracketed_paste: snapshot.bracketed_paste,
            mouse: snapshot.mouse,
            selection: snapshot.selection.clone(),
            wrapped: snapshot.wrapped.clone(),
            hyperlinks: snapshot.hyperlinks.clone(),
        }
    }

    #[must_use]
    pub fn to_snapshot(&self) -> GridSnapshot {
        GridSnapshot {
            lines: self.rows.iter().map(CompactRow::to_cells).collect(),
            cursor: self.cursor,
            app_cursor: self.app_cursor,
            bracketed_paste: self.bracketed_paste,
            mouse: self.mouse,
            selection: self.selection.clone(),
            wrapped: self.wrapped.clone(),
            hyperlinks: self.hyperlinks.clone(),
        }
    }

    #[must_use]
    pub fn to_grid(&self) -> Grid {
        Grid::from(self.to_snapshot())
    }

    #[must_use]
    pub fn diff(previous: &Self, current: &Self) -> GridUpdate {
        let rows = current
            .rows
            .iter()
            .enumerate()
            .filter(|(row, content)| previous.rows.get(*row) != Some(*content))
            .map(|(row, content)| GridRowDiff {
                row,
                spans: content.spans.clone(),
            })
            .collect();
        let before = previous.meta();
        let after = current.meta();
        GridUpdate {
            terminal: current.terminal,
            rows,
            row_count: (previous.rows.len() != current.rows.len()).then_some(current.rows.len()),
            meta: (before != after).then_some(after),
        }
    }

    pub fn apply(&mut self, update: impl Borrow<GridUpdate>) {
        let update = update.borrow();
        self.terminal = update.terminal;
        for diff in &update.rows {
            if diff.row >= self.rows.len() {
                self.rows
                    .resize(diff.row.saturating_add(1), CompactRow::default());
            }
            self.rows[diff.row] = CompactRow {
                spans: diff.spans.clone(),
            };
        }
        if let Some(count) = update.row_count {
            self.rows.resize(count, CompactRow::default());
        }
        if let Some(meta) = &update.meta {
            self.cursor = meta.cursor;
            self.app_cursor = meta.app_cursor;
            self.bracketed_paste = meta.bracketed_paste;
            self.mouse = meta.mouse;
            self.selection.clone_from(&meta.selection);
            self.wrapped.clone_from(&meta.wrapped);
            self.hyperlinks.clone_from(&meta.hyperlinks);
        }
    }

    fn meta(&self) -> GridMeta {
        GridMeta {
            cursor: self.cursor,
            app_cursor: self.app_cursor,
            bracketed_paste: self.bracketed_paste,
            mouse: self.mouse,
            selection: self.selection.clone(),
            wrapped: self.wrapped.clone(),
            hyperlinks: self.hyperlinks.clone(),
        }
    }
}

impl From<&GridSnapshot> for CompactGrid {
    fn from(snapshot: &GridSnapshot) -> Self {
        Self::from_snapshot(snapshot)
    }
}

impl From<&Grid> for CompactGrid {
    fn from(grid: &Grid) -> Self {
        Self::from_grid(grid)
    }
}
