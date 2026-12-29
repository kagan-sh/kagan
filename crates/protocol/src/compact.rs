use std::borrow::Borrow;

use serde::{Deserialize, Serialize};

use kg_domain::{Grid, ThreadId};

use crate::snapshot::{
    GridCell, GridColor, GridCursor, GridHyperlink, GridMouse, GridSelection, GridSnapshot,
    GridWeight,
};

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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<GridRowDiff>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<GridMeta>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub display_offset: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub history_size: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub version: u64,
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
            full: false,
            terminal: current.terminal,
            thread_id: None,
            rows,
            row_count: (previous.rows.len() != current.rows.len()).then_some(current.rows.len()),
            meta: (previous.meta != current.meta).then(|| current.meta.clone()),
            display_offset: current.meta.display_offset,
            history_size: current.meta.history_size,
            version: current.meta.version,
        }
    }

    #[must_use]
    pub fn diff_for(thread_id: ThreadId, previous: &Self, current: &Self) -> GridUpdate {
        let mut update = Self::diff(previous, current);
        update.thread_id = Some(thread_id);
        update
    }

    #[must_use]
    pub fn full_update(thread_id: ThreadId, current: &Self) -> GridUpdate {
        GridUpdate {
            full: true,
            terminal: current.terminal,
            thread_id: Some(thread_id),
            rows: current
                .rows
                .iter()
                .enumerate()
                .map(|(row, content)| GridRowDiff {
                    row,
                    spans: content.spans.clone(),
                })
                .collect(),
            row_count: Some(current.rows.len()),
            meta: Some(current.meta.clone()),
            display_offset: current.meta.display_offset,
            history_size: current.meta.history_size,
            version: current.meta.version,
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
