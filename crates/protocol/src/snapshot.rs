use serde::{Deserialize, Serialize};

use kg_terminal::{Ansi, Cell, Color, Cursor, Grid, Motion, Mouse, Weight, ZeroWidth};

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
#[serde(rename_all = "snake_case")]
pub enum GridColor {
    Foreground,
    Background,
    Ansi(GridAnsi),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridAnsi {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    BrightBlack,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightBlue,
    BrightMagenta,
    BrightCyan,
    BrightWhite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GridWeight {
    Normal,
    Bold,
    Dim,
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
#[serde(rename_all = "snake_case")]
pub enum GridMotion {
    Click,
    Drag,
    All,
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

macro_rules! mirror_enum {
    ($left:ident => $right:ident { $($variant:ident $(($($field:ident),+))?),+ $(,)? }) => {
        impl From<$left> for $right {
            fn from(value: $left) -> Self { match value { $($left::$variant $(($($field),+))? => $right::$variant $(($($field.into()),+))?,)+ } }
        }
        impl From<$right> for $left {
            fn from(value: $right) -> Self { match value { $($right::$variant $(($($field),+))? => $left::$variant $(($($field.into()),+))?,)+ } }
        }
    };
}

mirror_enum!(GridColor => Color {
    Foreground, Background, Ansi(ansi), Rgb(r, g, b),
});

mirror_enum!(GridAnsi => Ansi {
    Black, Red, Green, Yellow, Blue, Magenta, Cyan, White, BrightBlack, BrightRed, BrightGreen,
    BrightYellow, BrightBlue, BrightMagenta, BrightCyan, BrightWhite,
});

mirror_enum!(GridWeight => Weight { Normal, Bold, Dim });
mirror_enum!(GridMotion => Motion { Click, Drag, All });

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
