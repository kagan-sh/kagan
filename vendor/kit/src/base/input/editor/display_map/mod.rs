/// Display mapping for plain text inputs: buffer lines mapped through soft wrapping.
mod cell_index;
mod display_map;
mod inline_line;
pub(crate) use cell_index::{CellIndex, CellWidths, WINDOWED_LINE_MIN_BYTES, glyphs_on_grid};
pub(crate) use inline_line::{InlineFragment, InputLine};
mod text_wrapper;
mod wrap_map;

pub use self::display_map::{DisplayMap, WrappingIndent};
pub(crate) use self::text_wrapper::{FontSpan, LineLayout};

/// Position in the buffer (logical text).
///
/// - `line`: 0-based logical line number (split by `\n`)
/// - `col`: 0-based column offset (byte offset)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BufferPoint {
    pub line: usize,
    pub col: usize,
}

impl BufferPoint {
    pub fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

/// Position after soft-wrapping (internal).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct WrapPoint {
    pub row: usize,
    pub col: usize,
}

impl WrapPoint {
    pub(super) fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}

/// Position in the wrapped display.
///
/// - `row`: 0-based wrapped row
/// - `col`: 0-based display column
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DisplayPoint {
    pub row: usize,
    pub col: usize,
}

impl DisplayPoint {
    pub fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}
