use std::borrow::Borrow;

use serde::{Deserialize, Serialize};

use kg_domain::{
    Ansi, Cell, Grid, GridColor as Color, GridCursor as Cursor, Motion, Mouse, Weight, ZeroWidth,
};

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
    #[serde(default, skip_serializing_if = "is_zero")]
    pub display_offset: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub history_size: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub version: u64,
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
            display_offset: grid.display_offset,
            history_size: grid.history_size,
            version: grid.version,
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
            display_offset: snapshot.display_offset,
            history_size: snapshot.history_size,
            version: snapshot.version,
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
    #[serde(flatten)]
    pub meta: GridMeta,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactRow {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<StyledSpan>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent wire style attribute"
)]
pub struct StyledSpan {
    pub text: String,
    #[serde(default = "foreground", skip_serializing_if = "is_foreground")]
    pub fg: GridColor,
    #[serde(default = "background", skip_serializing_if = "is_background")]
    pub bg: GridColor,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dim: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub inverse: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strikeout: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub zerowidth: Vec<(usize, Vec<char>)>,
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
            zerowidth: Vec::new(),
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "is_zero")]
    pub display_offset: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub history_size: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub version: u64,
}

fn is_zero<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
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
        let index = self.text.chars().count();
        self.text.push(cell.c);
        if !cell.zerowidth.is_empty() {
            self.zerowidth.push((index, cell.zerowidth.clone()));
        }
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
    #[cfg(test)]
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
            let (fg, bg) = if span.inverse {
                (span.bg, span.fg)
            } else {
                (span.fg, span.bg)
            };
            for (index, c) in span.text.chars().enumerate() {
                let zerowidth = span
                    .zerowidth
                    .iter()
                    .find(|(offset, _)| *offset == index)
                    .map_or_else(Vec::new, |(_, chars)| chars.clone());
                cells.push(GridCell {
                    c,
                    zerowidth,
                    fg,
                    bg,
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
            meta: GridMeta {
                cursor: snapshot.cursor,
                app_cursor: snapshot.app_cursor,
                bracketed_paste: snapshot.bracketed_paste,
                mouse: snapshot.mouse,
                selection: snapshot.selection.clone(),
                wrapped: snapshot.wrapped.clone(),
                hyperlinks: snapshot.hyperlinks.clone(),
                display_offset: snapshot.display_offset,
                history_size: snapshot.history_size,
                version: snapshot.version,
            },
        }
    }

    #[cfg(test)]
    #[must_use]
    pub fn to_snapshot(&self) -> GridSnapshot {
        GridSnapshot {
            lines: self.rows.iter().map(CompactRow::to_cells).collect(),
            cursor: self.meta.cursor,
            app_cursor: self.meta.app_cursor,
            bracketed_paste: self.meta.bracketed_paste,
            mouse: self.meta.mouse,
            selection: self.meta.selection.clone(),
            wrapped: self.meta.wrapped.clone(),
            hyperlinks: self.meta.hyperlinks.clone(),
            display_offset: self.meta.display_offset,
            history_size: self.meta.history_size,
            version: self.meta.version,
        }
    }

    #[cfg(test)]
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
        GridUpdate {
            terminal: current.terminal,
            rows,
            row_count: (previous.rows.len() != current.rows.len()).then_some(current.rows.len()),
            meta: (previous.meta != current.meta).then(|| current.meta.clone()),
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
            self.meta = meta.clone();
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
