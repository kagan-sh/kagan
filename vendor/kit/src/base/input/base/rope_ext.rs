use std::ops::Range;

use ropey::{LineType, Rope, RopeSlice};
use sum_tree::Bias;
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete, UnicodeSegmentation};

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

#[derive(Debug, Clone, Copy)]
pub struct InputEdit {
    pub start_byte: usize,
    pub old_end_byte: usize,
    pub new_end_byte: usize,
    pub start_position: Point,
    pub old_end_position: Point,
    pub new_end_position: Point,
}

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

pub struct RopeLines<'a> {
    rope: &'a Rope,
    row: usize,
    end_row: usize,
}

impl<'a> RopeLines<'a> {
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

pub trait RopeExt {
    fn line_start_offset(&self, row: usize) -> usize;

    fn line_end_offset(&self, row: usize) -> usize;

    fn slice_line(&self, row: usize) -> RopeSlice<'_>;

    fn slice_lines(&self, rows_range: Range<usize>) -> RopeSlice<'_>;

    fn iter_lines(&self) -> RopeLines<'_>;

    fn lines_len(&self) -> usize;

    fn line_len(&self, row: usize) -> usize;

    fn replace(&mut self, range: Range<usize>, new_text: &str);

    fn char_at(&self, offset: usize) -> Option<char>;

    fn position_to_offset(&self, line_col: &Position) -> usize;

    fn offset_to_position(&self, offset: usize) -> Position;

    fn offset_to_point(&self, offset: usize) -> Point;

    fn point_to_offset(&self, point: Point) -> usize;

    fn word_range(&self, offset: usize) -> Option<Range<usize>>;

    fn word_at(&self, offset: usize) -> String;

    fn offset_utf16_to_offset(&self, offset_utf16: usize) -> usize;

    fn offset_to_offset_utf16(&self, offset: usize) -> usize;

    fn clip_offset(&self, offset: usize, bias: Bias) -> usize;

    fn char_index_to_offset(&self, char_index: usize) -> usize;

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

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || unicode_bidi::bidi_class(c) == unicode_bidi::BidiClass::NSM
}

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

pub(crate) fn previous_word_start(rope: &Rope, offset: usize) -> usize {
    let mut end = rope.clip_offset(offset, Bias::Left);
    if end == 0 {
        return 0;
    }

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

    let local_end = end - chunk_start;
    if let Some(local_start) = find_previous_word_start_in_slice(&chunk[..local_end], || {
        is_after_newline(rope, chunk_start)
    }) {
        return chunk_start + local_start;
    }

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

pub(crate) fn next_word_end(rope: &Rope, offset: usize) -> usize {
    let len = rope.len();
    let mut cursor = rope.clip_offset(offset, Bias::Left);
    if cursor >= len {
        return len;
    }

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

    let scan_start = match last_ws {
        Some(ws_pos) if !chunk.as_bytes()[cursor - chunk_start].is_ascii() => ws_pos,
        _ => cursor,
    };

    if scan_start >= chunk_start {
        let local = &chunk[scan_start - chunk_start..];
        let at_eof = chunk_start + chunk.len() == len;
        if let Some(local_end) = find_next_word_end_in_slice(local, at_eof) {
            return scan_start + local_end;
        }
    }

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

    if target_start > 0 && slice.as_bytes()[target_start - 1].is_ascii_whitespace() {
        return Some(target_start);
    }

    if at_boundary() {
        return Some(target_start);
    }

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
