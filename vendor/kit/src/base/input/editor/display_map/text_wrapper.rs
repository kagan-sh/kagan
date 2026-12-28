use super::inline_line::InputLine;
mod char_widths;
mod measurements;
mod monospace;
mod wrap_width;
use char_widths::{CharWidths, LineWidths};
use gpui::Half;
use measurements::WidthMeasurements;
use monospace::{MonospaceWidths, is_printable_ascii};
use std::borrow::Cow;
use std::ops::Range;
use std::rc::Rc;
use wrap_width::{MeasuredWrap, WidthRange};

use gpui::{
    App, Bounds, ContentMask, Font, LineFragment, Pixels, Point, ShapedLine, Size, TextAlign,
    Window, point, px, size,
};
use ropey::Rope;
use smallvec::SmallVec;
use sum_tree::{Bias, Dimensions, SumTree};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::base::input::{
    Point as TreeSitterPoint, RopeExt,
    layout::{LastLayout, WhitespaceIndicators},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WrappingIndent {
    None,
    #[default]
    Same,
}

fn monospace_wrap(
    text: &str,
    width: Pixels,
    wrapping_indent: WrappingIndent,
    scratch: &mut WrapScratch,
    widths: &MonospaceWidths,
    mut shaped: impl FnMut(&str) -> Pixels,
) -> MeasuredWrap {
    if text.is_empty() {
        return MeasuredWrap::unbroken(WidthRange::all());
    }
    if let Some(line_width) = widths.width(text.len())
        && line_width <= width
    {
        let mut valid_widths = WidthRange::all();
        valid_widths.fits(line_width, width, px(0.));
        return MeasuredWrap::unbroken(valid_widths);
    }
    measured_wrap(text, width, wrapping_indent, scratch, |text| {
        widths.width(text.len()).unwrap_or_else(|| shaped(text))
    })
}

fn fast_wrap(
    text: &str,
    width: Pixels,
    wrapping_indent: WrappingIndent,
    scratch: &mut WrapScratch,
    widths: &LineWidths<'_>,
) -> MeasuredWrap {
    let line_width = widths.width(0..text.len());
    if line_width <= width {
        let mut valid_widths = WidthRange::all();
        valid_widths.fits(line_width, width, px(0.));
        return MeasuredWrap::unbroken(valid_widths);
    }
    measured_wrap_ranges(text, width, wrapping_indent, scratch, |range| {
        widths.width(range)
    })
}

fn measured_wrap(
    text: &str,
    width: Pixels,
    wrapping_indent: WrappingIndent,
    scratch: &mut WrapScratch,
    mut measure: impl FnMut(&str) -> Pixels,
) -> MeasuredWrap {
    measured_wrap_ranges(text, width, wrapping_indent, scratch, |range| {
        measure(&text[range])
    })
}

fn measured_wrap_ranges(
    text: &str,
    width: Pixels,
    wrapping_indent: WrappingIndent,
    scratch: &mut WrapScratch,
    mut measure: impl FnMut(Range<usize>) -> Pixels,
) -> MeasuredWrap {
    let mut valid_widths = WidthRange::all();
    let indent = if wrapping_indent == WrappingIndent::Same {
        text.chars()
            .take_while(|&c| c == ' ')
            .count()
            .min(gpui::LineWrapper::MAX_INDENT as usize)
    } else {
        0
    };
    let indent_width = measure(0..indent);
    let WrapScratch {
        ends,
        opportunities,
    } = scratch;
    let ends = GraphemeEnds::new(text, ends);
    opportunities.clear();
    opportunities.extend(
        unicode_linebreak::linebreaks(text)
            .map(|(ix, _)| ix)
            .filter(|&ix| ends.contains(ix)),
    );
    let opportunities = opportunities.as_slice();
    let mut result = Vec::new();
    let mut first = 0;
    let mut start = 0;
    while first < ends.len() {
        let available = if start == 0 {
            width
        } else {
            width - indent_width
        };
        const MAX_WORD_PROBE_GRAPHEMES: usize = 256;
        let word_probe_end = if first + MAX_WORD_PROBE_GRAPHEMES <= ends.len() {
            ends.get(first + MAX_WORD_PROBE_GRAPHEMES - 1)
        } else {
            text.len()
        };
        let mut fits = |end: usize, limit: Option<usize>| {
            if limit.is_some_and(|limit| end > limit) {
                return None;
            }
            Some(valid_widths.fits(
                measure(start..end),
                available,
                if start == 0 { px(0.) } else { indent_width },
            ))
        };
        let first_word =
            opportunities.partition_point(|&ix| ix <= start || (start == 0 && ix <= indent));
        let words = &opportunities[first_word..];
        let end = if let Some(word_count) =
            fitting_count(words.len(), |ix| fits(words[ix], Some(word_probe_end)))
            && word_count > 0
        {
            words[word_count - 1]
        } else {
            let count =
                fitting_count(ends.len() - first, |ix| fits(ends.get(first + ix), None)).unwrap();
            let fitting_end = ends.get(first + count.max(1) - 1);
            if fitting_end == text.len() {
                break;
            }
            let word_count = words.partition_point(|&ix| ix <= fitting_end);
            word_count
                .checked_sub(1)
                .map(|ix| words[ix])
                .unwrap_or(fitting_end)
        };
        if end == text.len() {
            break;
        }
        result.push(gpui::Boundary {
            ix: end,
            next_indent: indent as u32,
        });
        first = ends.count_through(end);
        start = end;
    }
    MeasuredWrap {
        boundaries: result,
        valid_widths,
    }
}

fn fitting_count(count: usize, mut fits: impl FnMut(usize) -> Option<bool>) -> Option<usize> {
    let mut low = 0;
    let mut high = 1;
    while high <= count && fits(high - 1)? {
        low = high;
        if high == count {
            break;
        }
        high = (high * 2).min(count);
    }
    while low + 1 < high {
        let mid = (low + high) / 2;
        if fits(mid - 1)? {
            low = mid;
        } else {
            high = mid;
        }
    }
    Some(low)
}

#[derive(Default)]
struct WrapScratch {
    ends: Vec<usize>,
    opportunities: Vec<usize>,
}

impl WrapScratch {
    fn release_excess(&mut self) {
        const MAX_RETAINED: usize = 64 * 1024;
        if self.ends.capacity() > MAX_RETAINED || self.opportunities.capacity() > MAX_RETAINED {
            *self = Self::default();
        }
    }
}

#[derive(Clone, Copy)]
enum GraphemeEnds<'a> {
    Bytes(usize),
    Segmented(&'a [usize]),
}

impl<'a> GraphemeEnds<'a> {
    fn new(text: &str, buffer: &'a mut Vec<usize>) -> Self {
        if is_printable_ascii(text) {
            return Self::Bytes(text.len());
        }
        buffer.clear();
        buffer.extend(
            text.grapheme_indices(true)
                .map(|(ix, grapheme)| ix + grapheme.len()),
        );
        Self::Segmented(buffer.as_slice())
    }

    fn len(self) -> usize {
        match self {
            Self::Bytes(len) => len,
            Self::Segmented(ends) => ends.len(),
        }
    }

    fn get(self, index: usize) -> usize {
        match self {
            Self::Bytes(_) => index + 1,
            Self::Segmented(ends) => ends[index],
        }
    }

    fn count_through(self, offset: usize) -> usize {
        match self {
            Self::Bytes(len) => offset.min(len),
            Self::Segmented(ends) => ends.partition_point(|&ix| ix <= offset),
        }
    }

    fn contains(self, offset: usize) -> bool {
        match self {
            Self::Bytes(len) => (1..=len).contains(&offset),
            Self::Segmented(ends) => ends.binary_search(&offset).is_ok(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reuse {
    Nothing,
    Widths,
    Measurements,
}

const ROWS_PER_STALE_ROW: usize = 64;

#[derive(Debug, Clone)]
pub(crate) struct LineItem {
    len: usize,
    pub(crate) indent: u32,
    pub(crate) wrapped_lines: SmallVec<[Range<usize>; 1]>,
    valid_widths: WidthRange,
}

impl LineItem {
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn lines_len(&self) -> usize {
        self.wrapped_lines.len()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LineSummary {
    buffer_rows: usize,
    wrap_rows: usize,
    bytes: usize,
    max_line_len: usize,
    longest_row: usize,
    valid_widths: WidthRange,
}

impl sum_tree::Summary for LineSummary {
    type Context<'a> = &'a ();

    fn zero(_: &()) -> Self {
        LineSummary {
            buffer_rows: 0,
            wrap_rows: 0,
            bytes: 0,
            max_line_len: 0,
            longest_row: 0,
            valid_widths: WidthRange::all(),
        }
    }

    fn add_summary(&mut self, other: &Self, _: &()) {
        if other.max_line_len > self.max_line_len {
            self.longest_row = self.buffer_rows + other.longest_row;
            self.max_line_len = other.max_line_len;
        }
        self.buffer_rows += other.buffer_rows;
        self.wrap_rows += other.wrap_rows;
        self.bytes += other.bytes;
        self.valid_widths.intersect(other.valid_widths);
    }
}

impl sum_tree::Item for LineItem {
    type Summary = LineSummary;

    fn summary(&self, _: &()) -> LineSummary {
        LineSummary {
            buffer_rows: 1,
            wrap_rows: self.lines_len(),
            bytes: self.len(),
            max_line_len: self.len(),
            longest_row: 0,
            valid_widths: self.valid_widths,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct BufferRows(pub usize);

impl<'a> sum_tree::Dimension<'a, LineSummary> for BufferRows {
    fn zero(_: &()) -> Self {
        BufferRows(0)
    }

    fn add_summary(&mut self, summary: &'a LineSummary, _: &()) {
        self.0 += summary.buffer_rows;
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct WrapRows(pub usize);

impl<'a> sum_tree::Dimension<'a, LineSummary> for WrapRows {
    fn zero(_: &()) -> Self {
        WrapRows(0)
    }

    fn add_summary(&mut self, summary: &'a LineSummary, _: &()) {
        self.0 += summary.wrap_rows;
    }
}

pub(crate) struct TextWrapper {
    text: Rope,
    font: Font,
    font_size: Pixels,
    wrap_width: Option<Pixels>,
    wrapping_indent: WrappingIndent,
    pub(crate) lines: SumTree<LineItem>,

    inline_metrics: Rc<[(Range<usize>, Pixels)]>,
    width_measurements: Rc<std::cell::RefCell<WidthMeasurements>>,
    version: usize,
    monospace: Option<Option<Rc<MonospaceWidths>>>,
    scratch: WrapScratch,
    char_widths: CharWidths,
    _initialized: bool,
}

#[allow(unused)]
impl TextWrapper {
    pub(crate) fn new(font: Font, font_size: Pixels, wrap_width: Option<Pixels>) -> Self {
        Self {
            text: Rope::new(),
            font,
            font_size,
            wrap_width,
            wrapping_indent: WrappingIndent::default(),
            lines: SumTree::new(&()),
            inline_metrics: Rc::from([]),
            width_measurements: Rc::default(),
            version: 0,
            monospace: None,
            scratch: WrapScratch::default(),
            char_widths: CharWidths::default(),
            _initialized: false,
        }
    }

    #[inline]
    pub(crate) fn is_prepared(&self) -> bool {
        self._initialized
    }

    #[inline]
    pub(crate) fn set_default_text(&mut self, text: &Rope) {
        self.text = text.clone();
        if !self._initialized {
            self.lines = SumTree::new(&());
            self.version = self.version.wrapping_add(1);
        }
    }

    #[inline]
    pub(crate) fn text(&self) -> &Rope {
        &self.text
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.lines.summary().wrap_rows
    }

    #[inline]
    pub(crate) fn version(&self) -> usize {
        self.version
    }

    #[inline]
    pub(crate) fn lines_count(&self) -> usize {
        self.lines.summary().buffer_rows
    }

    #[inline]
    pub(crate) fn longest_row(&self) -> usize {
        self.lines.summary().longest_row
    }

    #[inline]
    pub(crate) fn line(&self, row: usize) -> Option<&LineItem> {
        let mut cursor = self.lines.cursor::<BufferRows>(&());
        cursor.seek(&BufferRows(row), Bias::Right);
        cursor.item()
    }

    #[inline]
    pub(crate) fn iter_lines(&self) -> impl Iterator<Item = &LineItem> {
        self.lines.iter()
    }

    pub(crate) fn buffer_line_to_first_wrap_row(&self, row: usize) -> usize {
        let mut cursor = self.lines.cursor::<Dimensions<BufferRows, WrapRows>>(&());
        cursor.seek(&BufferRows(row), Bias::Right);
        cursor.start().1.0
    }

    pub(crate) fn buffer_line_to_wrap_row_range(&self, row: usize) -> Range<usize> {
        let mut cursor = self.lines.cursor::<Dimensions<BufferRows, WrapRows>>(&());
        cursor.seek(&BufferRows(row), Bias::Right);
        let start = cursor.start().1.0;
        let len = cursor.item().map(|l| l.lines_len()).unwrap_or(0);
        start..start + len
    }

    pub(crate) fn wrap_row_to_buffer_line(&self, wrap_row: usize) -> usize {
        let mut cursor = self.lines.cursor::<Dimensions<WrapRows, BufferRows>>(&());
        cursor.seek(&WrapRows(wrap_row), Bias::Right);
        match cursor.item() {
            Some(_) => cursor.start().1.0,
            None => self.lines_count().saturating_sub(1),
        }
    }

    pub(crate) fn wrap_width(&self) -> Option<Pixels> {
        self.wrap_width
    }

    pub(crate) fn font(&self) -> (&Font, Pixels) {
        (&self.font, self.font_size)
    }

    pub(crate) fn set_wrap_width(&mut self, wrap_width: Option<Pixels>, cx: &mut App) {
        if wrap_width == self.wrap_width {
            return;
        }

        let width_only = self.wrap_width.is_some() && wrap_width.is_some();
        self.wrap_width = wrap_width;
        let text = self.text.clone();
        let Some(width) = wrap_width.filter(|_| width_only) else {
            self.update_wrapped(&text, &(0..text.len()), &text, Reuse::Nothing, cx);
            return;
        };
        if self.lines.summary().valid_widths.contains(width) {
            return;
        }
        match self.stale_rows(width) {
            Some(stale_rows) => {
                let edits: Vec<(Range<usize>, Rope)> = stale_rows
                    .into_iter()
                    .map(|rows| {
                        let range =
                            text.line_start_offset(rows.start)..text.line_end_offset(rows.end - 1);
                        let new_text = Rope::from(text.slice(range.clone()));
                        (range, new_text)
                    })
                    .collect();
                self.update_wrapped_ranges(&text, &edits, Reuse::Measurements, cx);
            }
            None => self.update_wrapped(&text, &(0..text.len()), &text, Reuse::Widths, cx),
        }
    }

    fn stale_rows(&self, wrap_width: Pixels) -> Option<Vec<Range<usize>>> {
        let limit = self.lines_count() / ROWS_PER_STALE_ROW;
        let mut runs: Vec<Range<usize>> = Vec::new();
        let mut stale_count = 0;
        let mut cursor = self
            .lines
            .filter::<_, BufferRows>(&(), |summary: &LineSummary| {
                !summary.valid_widths.contains(wrap_width)
            });
        cursor.next();
        while cursor.item().is_some() {
            stale_count += 1;
            if stale_count > limit {
                return None;
            }
            let row = cursor.start().0;
            match runs.last_mut() {
                Some(run) if run.end == row => run.end += 1,
                _ => runs.push(row..row + 1),
            }
            cursor.next();
        }
        Some(runs)
    }

    pub(crate) fn set_wrapping_indent(&mut self, wrapping_indent: WrappingIndent, cx: &mut App) {
        if wrapping_indent == self.wrapping_indent {
            return;
        }

        self.wrapping_indent = wrapping_indent;
        self.update_all(&self.text.clone(), cx);
    }

    pub(crate) fn set_font(&mut self, font: Font, font_size: Pixels, cx: &mut App) {
        if self.font.eq(&font) && self.font_size == font_size {
            return;
        }

        self.font = font;
        self.font_size = font_size;
        self.monospace = None;
        self.char_widths.clear();
        self.update_all(&self.text.clone(), cx);
    }

    pub(crate) fn prepare_if_need(&mut self, text: &Rope, cx: &mut App) -> bool {
        if self._initialized {
            return false;
        }
        self._initialized = true;
        self.lines = SumTree::new(&());
        self.text = text.clone();
        self.update_all(text, cx);
        true
    }

    pub(crate) fn update(
        &mut self,
        changed_text: &Rope,
        range: &Range<usize>,
        new_text: &Rope,
        cx: &mut App,
    ) {
        self.update_wrapped(changed_text, range, new_text, Reuse::Nothing, cx);
    }

    pub(crate) fn update_batch(
        &mut self,
        old_text: &Rope,
        changed_text: &Rope,
        edits: &[(Range<usize>, usize)],
        cx: &mut App,
    ) {
        if edits.is_empty() {
            return;
        }
        let buffer_line_count = self.lines_count();
        let old_len = old_text.len();
        let new_len = changed_text.len();
        let mut byte_delta: isize = 0;
        let mut row_splices: Vec<(usize, usize, usize, usize)> = Vec::with_capacity(edits.len());

        for (range, inserted_len) in edits {
            let old_start_row = old_text
                .offset_to_point(range.start.min(old_len))
                .row
                .min(buffer_line_count.saturating_sub(1));
            let old_end_row = old_text
                .offset_to_point(range.end.min(old_len))
                .row
                .min(buffer_line_count.saturating_sub(1));
            let new_start = range.start.saturating_add_signed(byte_delta).min(new_len);
            let new_end = (new_start + *inserted_len).min(new_len);
            let new_start_row = changed_text.offset_to_point(new_start).row;
            let new_end_row = changed_text.offset_to_point(new_end).row;
            byte_delta += *inserted_len as isize - range.len() as isize;

            if let Some(last) = row_splices.last_mut()
                && (old_start_row <= last.1.saturating_add(1)
                    || new_start_row <= last.3.saturating_add(1))
            {
                last.1 = last.1.max(old_end_row);
                last.3 = last.3.max(new_end_row);
            } else {
                row_splices.push((old_start_row, old_end_row, new_start_row, new_end_row));
            }
        }

        self.with_wrap_line(Reuse::Nothing, cx, |this, wrap_line| {
            this.splice_row_ranges(changed_text, &row_splices, wrap_line);
        });
    }

    fn update_wrapped(
        &mut self,
        changed_text: &Rope,
        range: &Range<usize>,
        new_text: &Rope,
        reuse: Reuse,
        cx: &mut App,
    ) {
        self.update_wrapped_ranges(
            changed_text,
            &[(range.clone(), new_text.clone())],
            reuse,
            cx,
        );
    }

    fn update_wrapped_ranges(
        &mut self,
        changed_text: &Rope,
        edits: &[(Range<usize>, Rope)],
        reuse: Reuse,
        cx: &mut App,
    ) {
        debug_assert!(reuse != Reuse::Widths || edits.len() == 1);
        self.with_wrap_line(reuse, cx, |this, wrap_line| {
            for (range, new_text) in edits {
                this.update_lines(
                    changed_text,
                    range,
                    new_text,
                    reuse == Reuse::Widths,
                    wrap_line,
                );
            }
        });
    }

    fn with_wrap_line<R>(
        &mut self,
        reuse: Reuse,
        cx: &mut App,
        f: impl FnOnce(&mut Self, &mut dyn FnMut(&str, Pixels, usize) -> MeasuredWrap) -> R,
    ) -> R {
        let mut line_wrapper = cx
            .text_system()
            .line_wrapper(self.font.clone(), self.font_size);
        let metrics = self.inline_metrics.clone();
        let measurements = self.width_measurements.clone();
        if reuse == Reuse::Nothing {
            measurements.borrow_mut().clear();
        }
        let text_system = gpui::WindowTextSystem::new(cx.text_system().clone());
        let font = self.font.clone();
        let font_size = self.font_size;
        let wrapping_indent = self.wrapping_indent;
        let layout = |text: &str| {
            text_system.layout_line(
                text,
                font_size,
                &[gpui::TextRun {
                    len: text.len(),
                    font: font.clone(),
                    color: gpui::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
        };
        let shaped = |text: &str| layout(text).width;
        let cached = |text: &str| measurements.borrow_mut().measure(text, || shaped(text));
        let glyph_starts = |text: &str| {
            let layout = layout(text);
            let glyphs = layout.runs.iter().flat_map(|run| &run.glyphs);
            let mut starts: Vec<Pixels> = glyphs.map(|glyph| glyph.position.x).collect();
            starts.push(layout.width);
            starts
        };
        let monospace = if self.wrap_width.is_some() {
            if self.monospace.is_none() {
                self.monospace = Some(MonospaceWidths::cached(
                    &font,
                    font_size,
                    glyph_starts,
                    shaped,
                    cx,
                ));
            }
            self.monospace.clone().flatten()
        } else {
            None
        };
        let mut scratch = std::mem::take(&mut self.scratch);
        let mut char_widths = std::mem::take(&mut self.char_widths);
        let mut wrap_line = |line_str: &str, wrap_width: Pixels, line_start: usize| {
            let mut fragments = Vec::new();
            let mut offset = 0;
            let mut inlays = Vec::new();
            let mut has_elements = false;
            let first = metrics.partition_point(|(r, _)| r.end < line_start);
            for (range, width) in &metrics[first..] {
                if range.start > line_start + line_str.len() {
                    break;
                }
                if range.start < line_start || range.end > line_start + line_str.len() {
                    continue;
                }
                let range = range.start - line_start..range.end - line_start;
                if !line_str.is_char_boundary(range.start) || !line_str.is_char_boundary(range.end)
                {
                    continue;
                }
                if range.is_empty() {
                    inlays.push((range.start, *width));
                } else {
                    has_elements = true;
                }
                if offset < range.start {
                    fragments.push(LineFragment::text(&line_str[offset..range.start]));
                }
                fragments.push(LineFragment::element(*width, range.len()));
                offset = range.end;
            }
            if !has_elements {
                if !inlays.is_empty() && !line_str.is_empty() {
                    return measured_wrap_ranges(
                        line_str,
                        wrap_width,
                        wrapping_indent,
                        &mut scratch,
                        |range| {
                            let mut width = px(0.);
                            let mut start = range.start;
                            for &(at, inlay_width) in &inlays {
                                if at < range.start {
                                    continue;
                                }
                                if at > range.end || (at == range.end && at < line_str.len()) {
                                    break;
                                }
                                if start < at {
                                    width += shaped(&line_str[start..at]);
                                    start = at;
                                }
                                width += inlay_width;
                            }
                            if start < range.end {
                                width += shaped(&line_str[start..range.end]);
                            }
                            width
                        },
                    );
                }
                if let Some(monospace) = &monospace
                    && is_printable_ascii(line_str)
                {
                    return monospace_wrap(
                        line_str,
                        wrap_width,
                        wrapping_indent,
                        &mut scratch,
                        monospace,
                        cached,
                    );
                }
                let fast = true;
                if fast
                    && let Some(monospace) = &monospace
                    && let Some(widths) = char_widths.line_widths(
                        line_str,
                        monospace,
                        px(0.),
                        &mut |text: &str| shaped(text),
                        &mut |text: &str| glyph_starts(text),
                    )
                {
                    return fast_wrap(line_str, wrap_width, wrapping_indent, &mut scratch, &widths);
                }
                return measured_wrap(line_str, wrap_width, wrapping_indent, &mut scratch, cached);
            }
            if offset < line_str.len() {
                fragments.push(LineFragment::text(&line_str[offset..]));
            }
            MeasuredWrap::uncached(
                line_wrapper
                    .wrap_line(&fragments, wrap_width, gpui::IndentAdjustment::SameIndent)
                    .collect(),
            )
        };
        let result = f(self, &mut wrap_line);
        drop(wrap_line);
        scratch.release_excess();
        self.scratch = scratch;
        char_widths.release_excess();
        self.char_widths = char_widths;
        result
    }

    pub(crate) fn adjust_inline_metrics(&mut self, range: &Range<usize>, new_len: usize) {
        if self.inline_metrics.is_empty() {
            return;
        }
        let shift = new_len as isize - range.len() as isize;
        self.inline_metrics = self
            .inline_metrics
            .iter()
            .filter_map(|(token, width)| {
                if token.start < range.end && range.start < token.end {
                    return None;
                }
                let token = if token.start >= range.end {
                    token.start.checked_add_signed(shift)?..token.end.checked_add_signed(shift)?
                } else {
                    token.clone()
                };
                Some((token, *width))
            })
            .collect();
    }

    pub(crate) fn adjust_inline_metrics_batch(&mut self, edits: &[(Range<usize>, usize)]) {
        if self.inline_metrics.is_empty() || edits.is_empty() {
            return;
        }
        if edits.len() == 1 {
            self.adjust_inline_metrics(&edits[0].0, edits[0].1);
            return;
        }
        let mut prefix = Vec::with_capacity(edits.len() + 1);
        let mut delta = 0isize;
        prefix.push(delta);
        for (range, inserted_len) in edits {
            delta += *inserted_len as isize - range.len() as isize;
            prefix.push(delta);
        }
        self.inline_metrics = self
            .inline_metrics
            .iter()
            .filter_map(|(token, width)| {
                let ix = edits.partition_point(|(r, _)| r.end <= token.start);
                if let Some((r, _)) = edits.get(ix)
                    && r.start < token.end
                {
                    return None;
                }
                let shift = prefix[ix];
                let token =
                    token.start.checked_add_signed(shift)?..token.end.checked_add_signed(shift)?;
                Some((token, *width))
            })
            .collect();
    }

    fn wrap_line_item<F>(
        wrap_width: Option<Pixels>,
        wrapping_indent: WrappingIndent,
        line_str: &str,
        line_start: usize,
        wrap_line: &mut F,
    ) -> LineItem
    where
        F: FnMut(&str, Pixels, usize) -> MeasuredWrap + ?Sized,
    {
        let mut wrapped_lines = SmallVec::<[Range<usize>; 1]>::new();
        let mut prev_boundary_ix = 0;
        let mut indent_chars = 0;
        let mut valid_widths = WidthRange::all();

        if let Some(wrap_width) = wrap_width {
            match wrapping_indent {
                WrappingIndent::Same => {
                    let measured = wrap_line(line_str, wrap_width, line_start);
                    valid_widths.intersect(measured.valid_widths);
                    for boundary in measured.boundaries {
                        wrapped_lines.push(prev_boundary_ix..boundary.ix);
                        prev_boundary_ix = boundary.ix;
                        indent_chars = boundary.next_indent;
                    }
                }
                WrappingIndent::None => {
                    let boundaries = wrap_line(line_str, wrap_width, line_start);
                    valid_widths.intersect(boundaries.valid_widths);
                    if let Some(first_ix) = boundaries.boundaries.first().map(|b| b.ix) {
                        wrapped_lines.push(prev_boundary_ix..first_ix);
                        prev_boundary_ix = first_ix;

                        let continuation =
                            wrap_line(&line_str[first_ix..], wrap_width, line_start + first_ix);
                        valid_widths.intersect(continuation.valid_widths);
                        for boundary in continuation.boundaries {
                            let ix = first_ix + boundary.ix;
                            wrapped_lines.push(prev_boundary_ix..ix);
                            prev_boundary_ix = ix;
                        }
                    }
                }
            }
        }

        if prev_boundary_ix < line_str.len() || prev_boundary_ix == 0 {
            wrapped_lines.push(prev_boundary_ix..line_str.len());
        }

        LineItem {
            len: line_str.len(),
            indent: indent_chars,
            wrapped_lines,
            valid_widths,
        }
    }

    fn splice_row_ranges<F>(
        &mut self,
        changed_text: &Rope,
        row_splices: &[(usize, usize, usize, usize)],
        wrap_line: &mut F,
    ) where
        F: FnMut(&str, Pixels, usize) -> MeasuredWrap + ?Sized,
    {
        let wrap_width = self.wrap_width;
        let wrapping_indent = self.wrapping_indent;

        if self.lines.is_empty() {
            let last_row = changed_text.offset_to_point(changed_text.len()).row;
            let mut new_lines = Vec::with_capacity(last_row + 1);
            let mut lines = LinesFrom::new(changed_text, 0);
            for _ in 0..=last_row {
                let (line_start, line_str) = lines
                    .next()
                    .unwrap_or((changed_text.len(), Cow::Borrowed("")));
                new_lines.push(Self::wrap_line_item(
                    wrap_width,
                    wrapping_indent,
                    &line_str,
                    line_start,
                    wrap_line,
                ));
            }
            self.lines = SumTree::from_iter(new_lines, &());
        } else {
            let mut cursor = self.lines.cursor::<BufferRows>(&());
            let mut new_tree = SumTree::new(&());
            for &(old_start_row, old_end_row, new_start_row, new_end_row) in row_splices {
                new_tree.append(cursor.slice(&BufferRows(old_start_row), Bias::Right), &());
                cursor.seek_forward(&BufferRows(old_end_row + 1), Bias::Right);

                let mut new_lines =
                    Vec::with_capacity(new_end_row.saturating_sub(new_start_row) + 1);
                let mut lines = LinesFrom::new(changed_text, new_start_row);
                for _ in new_start_row..=new_end_row {
                    let (line_start, line_str) = lines
                        .next()
                        .unwrap_or((changed_text.len(), Cow::Borrowed("")));
                    new_lines.push(Self::wrap_line_item(
                        wrap_width,
                        wrapping_indent,
                        &line_str,
                        line_start,
                        wrap_line,
                    ));
                }
                new_tree.extend(new_lines, &());
            }
            new_tree.append(cursor.suffix(), &());
            drop(cursor);
            self.lines = new_tree;
        }

        self.text = changed_text.clone();
        self.version = self.version.wrapping_add(1);
    }

    fn update_lines<F>(
        &mut self,
        changed_text: &Rope,
        range: &Range<usize>,
        new_text: &Rope,
        reuse_rows: bool,
        wrap_line: &mut F,
    ) where
        F: FnMut(&str, Pixels, usize) -> MeasuredWrap + ?Sized,
    {
        let buffer_line_count = self.lines_count();
        let start_row = self.text.offset_to_point(range.start).row;
        let start_row = start_row.min(buffer_line_count.saturating_sub(1));
        let end_row = self.text.offset_to_point(range.end).row;
        let end_row = end_row.min(buffer_line_count.saturating_sub(1));

        let new_start_row = changed_text.offset_to_point(range.start).row;
        let new_end_row = changed_text
            .offset_to_point(range.start + new_text.len())
            .row;

        let mut new_lines = Vec::with_capacity(new_end_row.saturating_sub(new_start_row) + 1);
        let wrap_width = self.wrap_width;
        let wrapping_indent = self.wrapping_indent;
        let mut previous = self.lines.iter();
        debug_assert!(!reuse_rows || (new_start_row == 0 && range == &(0..self.text.len())));

        let mut lines = LinesFrom::new(changed_text, new_start_row);
        for _ in new_start_row..=new_end_row {
            let (line_start, line_str) = lines
                .next()
                .unwrap_or((changed_text.len(), Cow::Borrowed("")));
            if reuse_rows {
                if let Some(previous) = previous.next()
                    && wrap_width.is_some_and(|width| previous.valid_widths.contains(width))
                {
                    new_lines.push(previous.clone());
                    continue;
                }
            }
            new_lines.push(Self::wrap_line_item(
                wrap_width,
                wrapping_indent,
                &line_str,
                line_start,
                wrap_line,
            ));
        }

        drop(previous);
        if self.lines.is_empty() {
            self.lines = SumTree::from_iter(new_lines, &());
        } else {
            let mut cursor = self.lines.cursor::<BufferRows>(&());
            let mut new_tree = cursor.slice(&BufferRows(start_row), Bias::Right);
            cursor.seek_forward(&BufferRows(end_row + 1), Bias::Right);
            new_tree.extend(new_lines, &());
            new_tree.append(cursor.suffix(), &());
            drop(cursor);
            self.lines = new_tree;
        }

        self.text = changed_text.clone();
        self.version = self.version.wrapping_add(1);
    }

    fn update_all(&mut self, text: &Rope, cx: &mut App) {
        self.update(text, &(0..text.len()), &text, cx);
    }

    pub(crate) fn offset_to_display_point(&self, offset: usize) -> WrapDisplayPoint {
        self.offset_to_display_point_with_affinity(offset, false)
    }

    pub(crate) fn offset_to_display_point_with_affinity(
        &self,
        offset: usize,
        line_end_affinity: bool,
    ) -> WrapDisplayPoint {
        let row = self.text.offset_to_point(offset).row;
        let start = self.text.line_start_offset(row);

        let mut cursor = self.lines.cursor::<Dimensions<BufferRows, WrapRows>>(&());
        cursor.seek(&BufferRows(row), Bias::Right);
        let wrapped_row = cursor.start().1.0;
        let Some(line) = cursor.item() else {
            return WrapDisplayPoint::new(wrapped_row, 0, 0);
        };

        let local_offset = offset.saturating_sub(start);
        for (ix, range) in line.wrapped_lines.iter().enumerate() {
            let matches =
                range.contains(&local_offset) || (line_end_affinity && local_offset == range.end);
            if matches {
                return WrapDisplayPoint::new(
                    wrapped_row + ix,
                    ix,
                    local_offset.saturating_sub(range.start),
                );
            }
        }

        let last_range = line.wrapped_lines.last().unwrap_or(&(0..0));
        let ix = line.lines_len().saturating_sub(1);
        return WrapDisplayPoint::new(wrapped_row + ix, ix, last_range.len());
    }

    pub(crate) fn display_point_to_offset(&self, point: WrapDisplayPoint) -> usize {
        let mut cursor = self.lines.cursor::<Dimensions<WrapRows, BufferRows>>(&());
        cursor.seek(&WrapRows(point.row), Bias::Right);
        let Some(line) = cursor.item() else {
            return self.text.len();
        };
        let wrapped_row = cursor.start().0.0;
        let row = cursor.start().1.0;

        let line_start = self.text.line_start_offset(row);
        let local_row = point.row.saturating_sub(wrapped_row);
        if let Some(range) = line.wrapped_lines.get(local_row) {
            line_start + (range.start + point.column).min(range.end)
        } else {
            line_start + line.len()
        }
    }

    pub(crate) fn display_point_to_point(&self, point: WrapDisplayPoint) -> TreeSitterPoint {
        let offset = self.display_point_to_offset(point);
        self.text.offset_to_point(offset)
    }

    pub(crate) fn point_to_display_point(&self, point: TreeSitterPoint) -> WrapDisplayPoint {
        let offset = self.text.point_to_offset(point);
        self.offset_to_display_point(offset)
    }
}

struct LinesFrom<'a> {
    chunks: ropey::iter::Chunks<'a>,
    rest: &'a str,
    pending: Option<String>,
    offset: usize,
    done: bool,
}

impl<'a> LinesFrom<'a> {
    fn new(text: &'a Rope, row: usize) -> Self {
        let offset = text.line_start_offset(row);
        let (mut chunks, chunk_start) = text.chunks_at(offset);
        let rest = chunks
            .next()
            .map_or("", |chunk| &chunk[offset - chunk_start..]);
        Self {
            chunks,
            rest,
            pending: None,
            offset,
            done: false,
        }
    }
}

impl<'a> Iterator for LinesFrom<'a> {
    type Item = (usize, Cow<'a, str>);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(newline) = self.rest.find('\n') {
                let piece = &self.rest[..newline];
                self.rest = &self.rest[newline + 1..];
                return Some(self.line(piece));
            }
            match self.chunks.next() {
                Some(chunk) => {
                    if !self.rest.is_empty() {
                        self.pending
                            .get_or_insert_with(String::new)
                            .push_str(self.rest);
                    }
                    self.rest = chunk;
                }
                None if !self.done => {
                    self.done = true;
                    let piece = std::mem::take(&mut self.rest);
                    return Some(self.line(piece));
                }
                None => return None,
            }
        }
    }
}

impl<'a> LinesFrom<'a> {
    fn line(&mut self, piece: &'a str) -> (usize, Cow<'a, str>) {
        let line = match self.pending.take() {
            Some(mut pending) => {
                pending.push_str(piece);
                Cow::Owned(pending)
            }
            None => Cow::Borrowed(piece),
        };
        let start = self.offset;
        self.offset += line.len() + 1;
        (start, line)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WrapDisplayPoint {
    pub row: usize,
    pub local_row: usize,
    pub column: usize,
}

impl WrapDisplayPoint {
    pub(crate) fn new(row: usize, local_row: usize, column: usize) -> Self {
        Self {
            row,
            local_row,
            column,
        }
    }
}

pub(crate) struct LineLayout {
    len: usize,
    pub(crate) wrapped_lines: SmallVec<[InputLine; 1]>,
    pub(crate) wrap_indent: Pixels,
    pub(crate) longest_width: Pixels,
    pub(crate) align: TextAlign,
    pub(crate) whitespace_indicators: Option<WhitespaceIndicators>,
    pub(crate) whitespace_chars: Vec<(usize, Pixels, Option<Pixels>)>,
    has_background: bool,
}

impl LineLayout {
    pub(crate) fn new() -> Self {
        Self {
            len: 0,
            longest_width: px(0.),
            align: TextAlign::Left,
            wrapped_lines: SmallVec::new(),
            wrap_indent: px(0.),
            whitespace_chars: Vec::new(),
            whitespace_indicators: None,
            has_background: false,
        }
    }

    pub(crate) fn with_background(mut self, has_background: bool) -> Self {
        self.has_background = has_background;
        self
    }

    pub(crate) fn wrap_indent(mut self, wrap_indent: Pixels) -> Self {
        self.wrap_indent = wrap_indent;
        self
    }

    #[inline]
    fn line_indent(&self, line_index: usize) -> Pixels {
        if line_index == 0 {
            px(0.)
        } else {
            self.wrap_indent
        }
    }

    pub(crate) fn start_align(&self) -> TextAlign {
        let direction = self
            .wrapped_lines
            .iter()
            .map(|row| unicode_bidi::get_base_direction(row.text.as_ref()))
            .find(|direction| *direction != unicode_bidi::Direction::Mixed);
        if direction == Some(unicode_bidi::Direction::Rtl) {
            TextAlign::Right
        } else {
            TextAlign::Left
        }
    }

    pub(crate) fn row_x(&self, line_index: usize, content_width: Pixels) -> Pixels {
        let indent = self.line_indent(line_index);
        let width = self
            .wrapped_lines
            .get(line_index)
            .map_or(px(0.), |line| line.width);
        indent
            + match self.align {
                TextAlign::Left => px(0.),
                TextAlign::Center => (content_width - width).half().max(px(0.)),
                TextAlign::Right => (content_width - width).max(px(0.)),
            }
    }

    pub(crate) fn lines(mut self, wrapped_lines: SmallVec<[ShapedLine; 1]>) -> Self {
        self.set_wrapped_lines(wrapped_lines);
        self
    }

    pub(crate) fn set_wrapped_lines(&mut self, wrapped_lines: SmallVec<[ShapedLine; 1]>) {
        self.len = wrapped_lines.iter().map(|l| l.len).sum();
        let width = wrapped_lines
            .iter()
            .map(|l| l.width)
            .max()
            .unwrap_or_default();
        self.longest_width = width;
        self.wrapped_lines = wrapped_lines.into_iter().map(InputLine::from).collect();
    }

    pub(crate) fn inline_lines(mut self, lines: SmallVec<[InputLine; 1]>) -> Self {
        self.len = lines.iter().map(|line| line.len).sum();
        self.longest_width = lines
            .iter()
            .map(|line| line.width)
            .max()
            .unwrap_or_default();
        self.wrapped_lines = lines;
        self
    }

    pub(crate) fn with_whitespaces(mut self, indicators: Option<WhitespaceIndicators>) -> Self {
        self.whitespace_indicators = indicators;
        let Some(indicators) = self.whitespace_indicators.as_ref() else {
            return self;
        };

        let space_indicator_offset = indicators.space.width.half();

        for (line_index, wrapped_line) in self.wrapped_lines.iter().enumerate() {
            let chars = wrapped_line.text.char_indices();
            for (relative_offset, c) in chars {
                if matches!(c, ' ' | '\t') {
                    let is_tab = c == '\t';
                    let (start_x, end_x) = wrapped_line
                        .x_range_for_chars(relative_offset..relative_offset + c.len_utf8());
                    let x_position = if c == ' ' {
                        (start_x + end_x).half() - space_indicator_offset
                    } else {
                        start_x
                    };

                    self.whitespace_chars.push((
                        line_index,
                        x_position,
                        is_tab.then_some(end_x - start_x),
                    ));
                }
            }
        }
        self
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn position_for_index(
        &self,
        offset: usize,
        last_layout: &LastLayout,
        line_end_affinity: bool,
    ) -> Option<Point<Pixels>> {
        let mut acc_len = 0;
        let mut offset_y = px(0.);

        for (i, line) in self.wrapped_lines.iter().enumerate() {
            let is_last = i + 1 == self.wrapped_lines.len();

            let matches = if line.len == 0 {
                offset == acc_len
            } else if is_last || line_end_affinity {
                offset >= acc_len && offset <= acc_len + line.len
            } else {
                offset >= acc_len && offset < acc_len + line.len
            };

            if matches {
                let x = line.x_for_index(offset.saturating_sub(acc_len))
                    + self.row_x(i, last_layout.content_width);
                return Some(point(x, offset_y));
            }

            acc_len += if is_last { line.len + 1 } else { line.len };
            offset_y += last_layout.line_height;
        }

        None
    }

    pub(crate) fn closest_index_for_x(&self, x: Pixels, last_layout: &LastLayout) -> usize {
        let mut acc_len = 0;

        for (i, line) in self.wrapped_lines.iter().enumerate() {
            let x = x - self.row_x(i, last_layout.content_width);
            if x <= line.width {
                return acc_len + line.closest_index_for_x(x);
            }
            acc_len += line.len;
        }

        acc_len
    }

    fn wrapped_line_at(
        &self,
        pos: Point<Pixels>,
        last_layout: &LastLayout,
    ) -> Option<(usize, usize, Pixels)> {
        let mut offset = 0;
        let mut line_top = px(0.);

        for (i, line) in self.wrapped_lines.iter().enumerate() {
            let line_bottom = line_top + last_layout.line_height;
            if pos.y >= line_top && pos.y < line_bottom {
                return Some((i, offset, pos.x - self.row_x(i, last_layout.content_width)));
            }

            offset += line.len;
            line_top = line_bottom;
        }

        None
    }

    pub(crate) fn closest_index_for_position(
        &self,
        pos: Point<Pixels>,
        last_layout: &LastLayout,
    ) -> Option<(usize, bool)> {
        let (i, offset, x) = self.wrapped_line_at(pos, last_layout)?;
        let line = &self.wrapped_lines[i];
        let ix = line.closest_index_for_x(x);
        let line_end_affinity = i + 1 < self.wrapped_lines.len() && ix == line.len;

        Some((offset + ix, line_end_affinity))
    }

    pub(crate) fn columns_past_line_end(
        &self,
        pos: Point<Pixels>,
        last_layout: &LastLayout,
    ) -> usize {
        let Some((i, _, x)) = self.wrapped_line_at(pos, last_layout) else {
            return 0;
        };

        if i + 1 < self.wrapped_lines.len() || last_layout.space_width <= px(0.) {
            return 0;
        }

        let past_end = x - self.wrapped_lines[i].width;
        if past_end <= px(0.) {
            return 0;
        }

        (past_end / last_layout.space_width).round() as usize
    }

    pub(crate) fn index_for_position(
        &self,
        pos: Point<Pixels>,
        last_layout: &LastLayout,
    ) -> Option<usize> {
        let (i, offset, x) = self.wrapped_line_at(pos, last_layout)?;

        Some(offset + self.wrapped_lines[i].index_for_x(x)?)
    }

    pub(crate) fn size(&self, line_height: Pixels) -> Size<Pixels> {
        let width = self
            .wrapped_lines
            .iter()
            .enumerate()
            .map(|(ix, line)| line.width + self.line_indent(ix))
            .max()
            .unwrap_or(self.longest_width);
        size(width, self.wrapped_lines.len() * line_height)
    }

    pub(crate) fn paint_background(
        &self,
        pos: Point<Pixels>,
        line_height: Pixels,
        content_width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.has_background {
            return;
        }

        for (ix, line) in self.wrapped_lines.iter().enumerate() {
            _ = line.paint_background(
                pos + point(self.row_x(ix, content_width), ix * line_height),
                line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }
    }

    pub(crate) fn paint(
        &self,
        pos: Point<Pixels>,
        line_height: Pixels,
        content_width: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (ix, line) in self.wrapped_lines.iter().enumerate() {
            _ = line.paint(
                pos + point(self.row_x(ix, content_width), ix * line_height),
                line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        if let Some(indicators) = self.whitespace_indicators.as_ref() {
            for (line_index, x_position, tab_width) in &self.whitespace_chars {
                let origin = point(
                    pos.x + *x_position + self.row_x(*line_index, content_width),
                    pos.y + *line_index as f32 * line_height,
                );

                match tab_width {
                    Some(tab_width) => {
                        let tab_cell = ContentMask {
                            bounds: Bounds::new(origin, size(*tab_width, line_height)),
                        };
                        window.with_content_mask(Some(tab_cell), |window| {
                            _ = indicators.tab.paint(
                                origin,
                                line_height,
                                TextAlign::Left,
                                None,
                                window,
                                cx,
                            );
                        });
                    }
                    None => {
                        _ = indicators.space.paint(
                            origin,
                            line_height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            }
        }
    }
}
