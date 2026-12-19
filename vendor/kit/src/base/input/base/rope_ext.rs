use std::ops::Range;

use ropey::{LineType, Rope, RopeSlice};
use sum_tree::Bias;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete, UnicodeSegmentation};

/// Parser-independent byte/row/column position used for incremental edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Point {
    pub row: usize,
    pub column: usize,
}

impl Point {
    pub fn new(row: usize, column: usize) -> Self {
        Self { row, column }
    }
}

/// Parser-independent description of an incremental text replacement.
#[derive(Debug, Clone, Copy)]
pub struct InputEdit {
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start_position: Point,
    pub old_end_position: Point,
    pub new_end_position: Point,
}

/// A zero-based line and character position.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

impl Position {
    pub fn new(line: u32, character: u32) -> Self {
        Self { line, character }
    }
}

impl From<(u32, u32)> for Position {
    fn from((line, character): (u32, u32)) -> Self {
        Self { line, character }
    }
}

/// An iterator over the lines of a `Rope`.
pub struct RopeLines<'a> {
    rope: &'a Rope,
    row: usize,
    end_row: usize,
}

impl<'a> RopeLines<'a> {
    /// Create a new `RopeLines` iterator.
    pub fn new(rope: &'a Rope) -> Self {
        let end_row = rope.lines_len();
        Self {
            row: 0,
            end_row,
            rope,
        }
    }
}
impl<'a> Iterator for RopeLines<'a> {
    type Item = RopeSlice<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.row >= self.end_row {
            return None;
        }

        let line = self.rope.slice_line(self.row);
        self.row += 1;
        Some(line)
    }

    #[inline]
    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        self.row = self.row.saturating_add(n);
        self.next()
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let len = self.end_row - self.row;
        (len, Some(len))
    }
}

impl std::iter::ExactSizeIterator for RopeLines<'_> {}
impl std::iter::FusedIterator for RopeLines<'_> {}

/// An extension trait for [`Rope`] to provide additional utility methods.
pub trait RopeExt {
    /// Start offset of the line at the given row (0-based) index.
    ///
    /// # Example
    ///
    /// ```
    /// use crate::base::input::{Rope, RopeExt};
    ///
    /// let rope = Rope::from("Hello\nWorld\r\nThis is a test 中文\nRope");
    /// assert_eq!(rope.line_start_offset(0), 0);
    /// assert_eq!(rope.line_start_offset(1), 6);
    /// ```
    fn line_start_offset(&self, row: usize) -> usize;

    /// Line the end offset (including `\n`) of the line at the given row (0-based) index.
    ///
    /// Return the end of the rope if the row is out of bounds.
    ///
    /// ```
    /// use crate::base::input::{Rope, RopeExt};
    /// let rope = Rope::from("Hello\nWorld\r\nThis is a test 中文\nRope");
    /// assert_eq!(rope.line_end_offset(0), 5); // "Hello\n"
    /// assert_eq!(rope.line_end_offset(1), 12); // "World\r\n"
    /// ```
    fn line_end_offset(&self, row: usize) -> usize;

    /// Return a line slice at the given row (0-based) index. including `\r` if present, but not `\n`.
    ///
    /// ```
    /// use crate::base::input::{Rope, RopeExt};
    /// let rope = Rope::from("Hello\nWorld\r\nThis is a test 中文\nRope");
    /// assert_eq!(rope.slice_line(0).to_string(), "Hello");
    /// assert_eq!(rope.slice_line(1).to_string(), "World\r");
    /// assert_eq!(rope.slice_line(2).to_string(), "This is a test 中文");
    /// assert_eq!(rope.slice_line(6).to_string(), ""); // out of bounds
    /// ```
    fn slice_line(&self, row: usize) -> RopeSlice<'_>;

    /// Return a slice of rows in the given range (0-based, end exclusive).
    ///
    /// If the range is out of bounds, it will be clamped to the valid range.
    ///
    /// ```
    /// use crate::base::input::{Rope, RopeExt};
    /// let rope = Rope::from("Hello\nWorld\r\nThis is a test 中文\nRope");
    /// assert_eq!(rope.slice_lines(0..2).to_string(), "Hello\nWorld\r");
    /// assert_eq!(rope.slice_lines(1..3).to_string(), "World\r\nThis is a test 中文");
    /// assert_eq!(rope.slice_lines(2..5).to_string(), "This is a test 中文\nRope");
    /// assert_eq!(rope.slice_lines(3..10).to_string(), "Rope");
    /// assert_eq!(rope.slice_lines(5..10).to_string(), ""); // out of bounds
    /// ```
    fn slice_lines(&self, rows_range: Range<usize>) -> RopeSlice<'_>;

    /// Return an iterator over all lines in the rope.
    ///
    /// Each line slice includes `\r` if present, but not `\n`.
    ///
    /// ```
    /// use crate::base::input::{Rope, RopeExt};
    /// let rope = Rope::from("Hello\nWorld\r\nThis is a test 中文\nRope");
    /// let lines: Vec<_> = rope.iter_lines().map(|r| r.to_string()).collect();
    /// assert_eq!(lines, vec!["Hello", "World\r", "This is a test 中文", "Rope"]);
    /// ```
    fn iter_lines(&self) -> RopeLines<'_>;

    /// Return the number of lines in the rope.
    ///
    /// ```
    /// use crate::base::input::{Rope, RopeExt};
    /// let rope = Rope::from("Hello\nWorld\r\nThis is a test 中文\nRope");
    /// assert_eq!(rope.lines_len(), 4);
    /// ```
    fn lines_len(&self) -> usize;

    /// Return the length of the row (0-based) in characters, including `\r` if present, but not `\n`.
    ///
    /// If the row is out of bounds, return 0.
    ///
    /// ```
    /// use crate::base::input::{Rope, RopeExt};
    /// let rope = Rope::from("Hello\nWorld\r\nThis is a test 中文\nRope");
    /// assert_eq!(rope.line_len(0), 5); // "Hello"
    /// assert_eq!(rope.line_len(1), 6); // "World\r"
    /// assert_eq!(rope.line_len(2), 21); // "This is a test 中文"
    /// assert_eq!(rope.line_len(4), 0); // out of bounds
    /// ```
    fn line_len(&self, row: usize) -> usize;

    /// Replace the text in the given byte range with new text.
    ///
    /// # Panics
    ///
    /// - If the range is not on char boundary.
    /// - If the range is out of bounds.
    ///
    /// ```
    /// use crate::base::input::{Rope, RopeExt};
    /// let mut rope = Rope::from("Hello\nWorld\r\nThis is a test 中文\nRope");
    /// rope.replace(6..11, "Universe");
    /// assert_eq!(rope.to_string(), "Hello\nUniverse\r\nThis is a test 中文\nRope");
    /// ```
    fn replace(&mut self, range: Range<usize>, new_text: &str);

    /// Get char at the given offset (byte).
    ///
    /// - If the offset is in the middle of a multi-byte character will panic.
    /// - If the offset is out of bounds, return None.
    fn char_at(&self, offset: usize) -> Option<char>;

    /// Get the byte offset from the given line, column [`Position`] (0-based).
    ///
    /// The column is in characters.
    fn position_to_offset(&self, line_col: &Position) -> usize;

    /// Get the line, column [`Position`] (0-based) from the given byte offset.
    ///
    /// The column is in characters.
    fn offset_to_position(&self, offset: usize) -> Position;

    /// Get point (row, column) from the given byte offset.
    ///
    /// The column is in bytes.
    fn offset_to_point(&self, offset: usize) -> Point;

    /// Get byte offset from the given point (row, column).
    ///
    /// The column is 0-based in bytes.
    fn point_to_offset(&self, point: Point) -> usize;

    /// Get the word byte range at the given byte offset (0-based).
    fn word_range(&self, offset: usize) -> Option<Range<usize>>;

    /// Get word at the given byte offset (0-based).
    fn word_at(&self, offset: usize) -> String;

    /// Convert offset in UTF-16 to byte offset (0-based).
    ///
    /// Runs in O(log N) time.
    fn offset_utf16_to_offset(&self, offset_utf16: usize) -> usize;

    /// Convert byte offset (0-based) to offset in UTF-16.
    ///
    /// Runs in O(log N) time.
    fn offset_to_offset_utf16(&self, offset: usize) -> usize;

    /// Get a clipped offset (avoid in a char boundary).
    ///
    /// - If Bias::Left and inside the char boundary, return the ix - 1;
    /// - If Bias::Right and in inside char boundary, return the ix + 1;
    /// - Otherwise return the ix.
    ///
    /// ```
    /// use crate::base::input::{Rope, RopeExt};
    /// use sum_tree::Bias;
    ///
    /// let rope = Rope::from("Hello 中文🎉 test\nRope");
    /// assert_eq!(rope.clip_offset(5, Bias::Left), 5);
    /// // Inside multi-byte character '中' (3 bytes)
    /// assert_eq!(rope.clip_offset(7, Bias::Left), 6);
    /// assert_eq!(rope.clip_offset(7, Bias::Right), 9);
    /// ```
    fn clip_offset(&self, offset: usize, bias: Bias) -> usize;

    /// Convert offset in characters to byte offset (0-based).
    ///
    /// Run in O(n) time.
    ///
    /// # Example
    ///
    /// ```
    /// use crate::base::input::{Rope, RopeExt};
    /// let rope = Rope::from("a 中文🎉 test\nRope");
    /// assert_eq!(rope.char_index_to_offset(0), 0);
    /// assert_eq!(rope.char_index_to_offset(1), 1);
    /// assert_eq!(rope.char_index_to_offset(3), "a 中".len());
    /// assert_eq!(rope.char_index_to_offset(5), "a 中文🎉".len());
    /// ```
    fn char_index_to_offset(&self, char_index: usize) -> usize;

    /// Convert byte offset (0-based) to offset in characters.
    ///
    /// Run in O(n) time.
    ///
    /// # Example
    ///
    /// ```
    /// use crate::base::input::{Rope, RopeExt};
    /// let rope = Rope::from("a 中文🎉 test\nRope");
    /// assert_eq!(rope.offset_to_char_index(0), 0);
    /// assert_eq!(rope.offset_to_char_index(1), 1);
    /// assert_eq!(rope.offset_to_char_index(3), 3);
    /// assert_eq!(rope.offset_to_char_index(4), 3);
    /// ```
    fn offset_to_char_index(&self, offset: usize) -> usize;
}

impl RopeExt for Rope {
    fn slice_line(&self, row: usize) -> RopeSlice<'_> {
        let total_lines = self.lines_len();
        if row >= total_lines {
            return self.slice(0..0);
        }

        let line = self.line(row, LineType::LF);
        if line.len() > 0 {
            let line_end = line.len() - 1;
            if line.is_char_boundary(line_end) && line.char(line_end) == '\n' {
                return line.slice(..line_end);
            }
        }

        line
    }

    fn slice_lines(&self, rows_range: Range<usize>) -> RopeSlice<'_> {
        let start = self.line_start_offset(rows_range.start);
        let end = self.line_end_offset(rows_range.end.saturating_sub(1));
        self.slice(start..end)
    }

    fn iter_lines(&self) -> RopeLines<'_> {
        RopeLines::new(&self)
    }

    fn line_len(&self, row: usize) -> usize {
        self.slice_line(row).len()
    }

    fn line_start_offset(&self, row: usize) -> usize {
        self.point_to_offset(Point::new(row, 0))
    }

    fn offset_to_point(&self, offset: usize) -> Point {
        let offset = self.clip_offset(offset, Bias::Left);
        let row = self.byte_to_line_idx(offset, LineType::LF);
        let line_start = self.line_to_byte_idx(row, LineType::LF);
        let column = offset.saturating_sub(line_start);
        Point::new(row, column)
    }

    fn point_to_offset(&self, point: Point) -> usize {
        if point.row >= self.lines_len() {
            return self.len();
        }

        let line_start = self.line_to_byte_idx(point.row, LineType::LF);
        line_start + point.column
    }

    fn position_to_offset(&self, pos: &Position) -> usize {
        let line = self.slice_line(pos.line as usize);
        let character = pos.character as usize;
        let byte = line
            .chars()
            .take(character)
            .map(char::len_utf8)
            .sum::<usize>();
        self.line_start_offset(pos.line as usize) + byte
    }

    fn offset_to_position(&self, offset: usize) -> Position {
        let point = self.offset_to_point(offset);
        let line = self.slice_line(point.row);
        let offset = line.utf16_to_byte_idx(line.byte_to_utf16_idx(point.column));
        let character = line.slice(..offset).chars().count();
        Position::new(point.row as u32, character as u32)
    }

    fn line_end_offset(&self, row: usize) -> usize {
        if row > self.lines_len() {
            return self.len();
        }

        self.line_start_offset(row) + self.line_len(row)
    }

    fn lines_len(&self) -> usize {
        self.len_lines(LineType::LF)
    }

    fn char_at(&self, offset: usize) -> Option<char> {
        if offset > self.len() {
            return None;
        }

        self.get_char(offset).ok()
    }

    fn word_range(&self, offset: usize) -> Option<Range<usize>> {
        if offset >= self.len() {
            return None;
        }

        let mut left = String::new();
        let offset = self.clip_offset(offset, Bias::Left);
        for c in self.chars_at(offset).reversed() {
            if is_word_char(c) {
                left.insert(0, c);
            } else {
                break;
            }
        }
        let start = offset.saturating_sub(left.len());

        let right = self
            .chars_at(offset)
            .take_while(|c| is_word_char(*c))
            .collect::<String>();

        let end = offset + right.len();

        if start == end { None } else { Some(start..end) }
    }

    fn word_at(&self, offset: usize) -> String {
        if let Some(range) = self.word_range(offset) {
            self.slice(range).to_string()
        } else {
            String::new()
        }
    }

    #[inline]
    fn offset_utf16_to_offset(&self, offset_utf16: usize) -> usize {
        if offset_utf16 > self.len_utf16() {
            return self.len();
        }

        self.utf16_to_byte_idx(offset_utf16)
    }

    #[inline]
    fn offset_to_offset_utf16(&self, offset: usize) -> usize {
        if offset > self.len() {
            return self.len_utf16();
        }

        self.byte_to_utf16_idx(offset)
    }

    fn replace(&mut self, range: Range<usize>, new_text: &str) {
        let range =
            self.clip_offset(range.start, Bias::Left)..self.clip_offset(range.end, Bias::Right);
        self.remove(range.clone());
        self.insert(range.start, new_text);
    }

    fn clip_offset(&self, offset: usize, bias: Bias) -> usize {
        if offset > self.len() {
            return self.len();
        }

        if self.is_char_boundary(offset) {
            return offset;
        }

        if bias == Bias::Left {
            self.floor_char_boundary(offset)
        } else {
            self.ceil_char_boundary(offset)
        }
    }

    fn char_index_to_offset(&self, char_offset: usize) -> usize {
        self.chars().take(char_offset).map(|c| c.len_utf8()).sum()
    }

    fn offset_to_char_index(&self, offset: usize) -> usize {
        let offset = self.clip_offset(offset, Bias::Right);
        self.slice(..offset).chars().count()
    }
}

/// Whether `c` continues a word: a letter, digit, `_`, or a combining mark.
///
/// A combining mark belongs to the character it modifies, so a word read for
/// hover or go-to-definition keeps it instead of stopping at the base letter.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || unicode_bidi::bidi_class(c) == unicode_bidi::BidiClass::NSM
}

/// The start of the grapheme cluster before `offset`, or of the cluster `offset` is inside.
pub(crate) fn previous_grapheme_boundary(rope: &Rope, offset: usize) -> usize {
    let offset = rope.clip_offset(offset, Bias::Right);
    if offset == 0 {
        return 0;
    }
    let mut cursor = GraphemeCursor::new(offset, rope.len(), true);
    let (mut chunk, mut chunk_start) = rope.chunk(offset - 1);
    loop {
        match cursor.prev_boundary(chunk, chunk_start) {
            Ok(boundary) => return boundary.unwrap_or(0),
            Err(GraphemeIncomplete::PrevChunk) => {
                (chunk, chunk_start) = rope.chunk(chunk_start - 1);
            }
            Err(GraphemeIncomplete::PreContext(end)) => {
                let (context, context_start) = rope.chunk(end - 1);
                cursor.provide_context(context, context_start);
            }
            Err(_) => return rope.clip_offset(offset - 1, Bias::Left),
        }
    }
}

/// The end of the grapheme cluster at `offset`, or of the cluster `offset` is inside.
pub(crate) fn next_grapheme_boundary(rope: &Rope, offset: usize) -> usize {
    let offset = rope.clip_offset(offset, Bias::Left);
    if offset >= rope.len() {
        return rope.len();
    }
    let mut cursor = GraphemeCursor::new(offset, rope.len(), true);
    let (mut chunk, mut chunk_start) = rope.chunk(offset);
    loop {
        match cursor.next_boundary(chunk, chunk_start) {
            Ok(boundary) => return boundary.unwrap_or(rope.len()),
            Err(GraphemeIncomplete::NextChunk) => {
                (chunk, chunk_start) = rope.chunk(chunk_start + chunk.len());
            }
            Err(GraphemeIncomplete::PreContext(end)) => {
                let (context, context_start) = rope.chunk(end - 1);
                cursor.provide_context(context, context_start);
            }
            Err(_) => return rope.clip_offset(offset + 1, Bias::Right),
        }
    }
}

/// The start byte offset of the previous word before `offset`.
///
/// Matches `UnicodeSegmentation::split_word_bound_indices` over `rope[..offset]`,
/// scanning only the local chunks around `offset` instead of materializing the
/// full prefix into a `String`.
pub(crate) fn previous_word_start(rope: &Rope, offset: usize) -> usize {
    let mut end = rope.clip_offset(offset, Bias::Left);
    if end == 0 {
        return 0;
    }

    // Skip trailing ASCII whitespace without allocating. Keeping the chunk lets
    // the common single-chunk path avoid a second rope lookup.
    let (chunk, chunk_start) = loop {
        let (chunk, chunk_start) = rope.chunk(end - 1);
        let bytes = &chunk.as_bytes()[..end - chunk_start];
        if let Some(last_non_ws) = bytes.iter().rposition(|b| !b.is_ascii_whitespace()) {
            end = chunk_start + last_non_ws + 1;
            break (chunk, chunk_start);
        }
        end = chunk_start;
        if end == 0 {
            return 0;
        }
    };

    // Fast path: segment inside the current chunk without allocating.
    let local_end = end - chunk_start;
    if let Some(local_start) = find_previous_word_start_in_slice(&chunk[..local_end], || {
        is_after_newline(rope, chunk_start)
    }) {
        return chunk_start + local_start;
    }

    // Slow path: the word or its UAX #29 lookbehind context crosses the chunk
    // boundary. Grow a local window backwards exponentially until a proven
    // UAX #29 barrier or document start is reached.
    const INITIAL_WINDOW: usize = 256;
    let mut window_len = (end - chunk_start).saturating_add(INITIAL_WINDOW);
    let mut buf = String::new();
    loop {
        let raw_start = end.saturating_sub(window_len);
        let window_start = rope.clip_offset(raw_start, Bias::Left);
        copy_slice_into(rope, window_start..end, &mut buf);

        if let Some(local_start) =
            find_previous_word_start_in_slice(&buf, || is_after_newline(rope, window_start))
        {
            return window_start + local_start;
        }

        if window_start == 0 {
            return 0;
        }
        window_len = window_len.saturating_mul(2);
    }
}

/// The end byte offset of the next word after `offset`.
///
/// Matches `UnicodeSegmentation::split_word_bound_indices` over `rope[offset..]`,
/// scanning only the local chunks around `offset` instead of materializing the
/// full suffix into a `String`.
pub(crate) fn next_word_end(rope: &Rope, offset: usize) -> usize {
    let len = rope.len();
    let mut cursor = rope.clip_offset(offset, Bias::Left);
    if cursor >= len {
        return len;
    }

    // Skip leading ASCII whitespace without allocating. Keep the byte offset of
    // the last skipped whitespace character so a following non-ASCII Extend /
    // Format / ZWJ (e.g. `" \u{0301}"`) still merges under UAX #29 WB4.
    let mut last_ws: Option<usize> = None;
    let (chunk, chunk_start) = loop {
        let (chunk, chunk_start) = rope.chunk(cursor);
        let rel = cursor - chunk_start;
        let bytes = &chunk.as_bytes()[rel..];
        if let Some(first_non_ws) = bytes.iter().position(|b| !b.is_ascii_whitespace()) {
            if first_non_ws > 0 {
                last_ws = Some(cursor + first_non_ws - 1);
            }
            cursor += first_non_ws;
            break (chunk, chunk_start);
        }
        if !bytes.is_empty() {
            last_ws = Some(chunk_start + chunk.len() - 1);
        }
        cursor = chunk_start + chunk.len();
        if cursor >= len {
            return len;
        }
    };

    // Non-whitespace ASCII bytes never attach to a preceding ASCII whitespace
    // character under UAX #29, so they can start directly at `cursor`.
    let scan_start = match last_ws {
        Some(ws_pos) if !chunk.as_bytes()[cursor - chunk_start].is_ascii() => ws_pos,
        _ => cursor,
    };

    // Fast path: segment inside the current chunk without allocating.
    if scan_start >= chunk_start {
        let local = &chunk[scan_start - chunk_start..];
        let at_eof = chunk_start + chunk.len() == len;
        if let Some(local_end) = find_next_word_end_in_slice(local, at_eof) {
            return scan_start + local_end;
        }
    }

    // Slow path: the word or its UAX #29 lookahead crosses the chunk boundary.
    const INITIAL_WINDOW: usize = 256;
    let mut window_len = (chunk_start + chunk.len())
        .saturating_sub(scan_start)
        .saturating_add(INITIAL_WINDOW);
    let mut buf = String::new();
    loop {
        let raw_end = scan_start.saturating_add(window_len).min(len);
        let window_end = rope.clip_offset(raw_end, Bias::Right);
        let at_eof = window_end == len;
        copy_slice_into(rope, scan_start..window_end, &mut buf);

        if let Some(local_end) = find_next_word_end_in_slice(&buf, at_eof) {
            return scan_start + local_end;
        }

        if at_eof {
            return len;
        }
        window_len = window_len.saturating_mul(2);
    }
}

fn is_regional_indicator(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

fn is_after_newline(rope: &Rope, pos: usize) -> bool {
    if pos == 0 {
        return true;
    }
    let (chunk, chunk_start) = rope.chunk(pos - 1);
    chunk.as_bytes()[pos - 1 - chunk_start] == b'\n'
}

fn copy_slice_into(rope: &Rope, range: Range<usize>, buf: &mut String) {
    buf.clear();
    buf.reserve(range.len());
    for chunk in rope.slice(range).chunks() {
        buf.push_str(chunk);
    }
}

fn find_previous_word_start_in_slice(
    slice: &str,
    at_boundary: impl FnOnce() -> bool,
) -> Option<usize> {
    let mut bounds = UnicodeSegmentation::split_word_bound_indices(slice);
    let (target_start, target_word) = bounds.rfind(|(_, s)| !s.trim_start().is_empty())?;

    // ASCII whitespace immediately before `target_start` unconditionally resets
    // UAX #29 word context (including lookbehind-2 and Regional Indicator parity).
    if target_start > 0 && slice.as_bytes()[target_start - 1].is_ascii_whitespace() {
        return Some(target_start);
    }

    if at_boundary() {
        return Some(target_start);
    }

    // Three preceding segments ensure both lookbehind-2 base characters lie
    // inside `slice` even if segment 0 started mid-Extend. Regional Indicator
    // runs also require a non-RI segment strictly after segment 0 to anchor
    // their pairing parity.
    let target_is_ri = target_word
        .chars()
        .next()
        .is_some_and(is_regional_indicator);
    let mut preceding = 0usize;
    let mut saw_non_ri_anchor = !target_is_ri;
    let mut prev_seg_was_non_ri = false;

    while let Some((_, seg)) = bounds.next_back() {
        preceding += 1;
        if prev_seg_was_non_ri {
            saw_non_ri_anchor = true;
        }
        prev_seg_was_non_ri = seg
            .chars()
            .next()
            .is_some_and(|c| !is_regional_indicator(c));

        if preceding >= 3 && saw_non_ri_anchor {
            return Some(target_start);
        }
    }

    None
}

fn find_next_word_end_in_slice(slice: &str, at_eof: bool) -> Option<usize> {
    let mut bounds = UnicodeSegmentation::split_word_bound_indices(slice);
    let (start, word) = bounds.find(|(_, s)| !s.trim_start().is_empty())?;
    let end = start + word.len();
    if at_eof {
        return Some(end);
    }

    // Confirm trailing text past `slice` cannot extend `word` (e.g. WB6/WB7b/WB12
    // lookahead of two base characters, or `word` continuing across the cut).
    let Some((_, next1)) = bounds.next() else {
        return None;
    };
    if next1
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_whitespace)
        || bounds.next().is_some()
    {
        Some(end)
    } else {
        None
    }
}
