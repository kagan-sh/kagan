use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ops::Range,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Element, ElementId, Entity, EntityId,
    EventEmitter, Global, GlobalElementId, Half, Hitbox, HitboxBehavior, InputEvent as _,
    InspectorElementId, IntoElement, LayoutId, LineLayout, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    ShapedGlyph, ShapedRun, SharedString, Style, Subscription, TextLayout, TouchDragEvent,
    TouchPhase, WeakEntity, Window, WrapBoundary, WrappedLineLayout, point, px,
};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::base::text_boundary::{line_range_at, word_range_at};
use crate::base::{AutoScroll, GlobalState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelectionEdge {
    Start,
    End,
}

pub(crate) fn caret_line_box(position: Point<Pixels>, line_height: Pixels) -> Bounds<Pixels> {
    Bounds::new(position, gpui::size(px(0.), line_height))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TextSelectionScopeId(u64);

impl TextSelectionScopeId {
    pub fn new() -> Self {
        static NEXT_SCOPE_ID: AtomicU64 = AtomicU64::new(1);
        let value = NEXT_SCOPE_ID
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
                value.checked_add(1)
            })
            .expect("text selection scope identifiers exhausted");
        Self(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextSelectionContentKey(u64);

impl TextSelectionContentKey {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    pub const fn value(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextSelectionEndpoint {
    entity_id: Option<EntityId>,
    point: Point<Pixels>,
    content_key: Option<TextSelectionContentKey>,
}

impl TextSelectionEndpoint {
    pub(crate) const fn new(entity_id: Option<EntityId>, point: Point<Pixels>) -> Self {
        Self {
            entity_id,
            point,
            content_key: None,
        }
    }

    pub(crate) const fn with_content_key(mut self, content_key: TextSelectionContentKey) -> Self {
        self.content_key = Some(content_key);
        self
    }

    pub const fn entity_id(&self) -> Option<EntityId> {
        self.entity_id
    }

    pub const fn content_point(&self) -> Point<Pixels> {
        self.point
    }

    pub const fn content_key(&self) -> Option<TextSelectionContentKey> {
        self.content_key
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextSelectionWindowPoints {
    anchor: Point<Pixels>,
    cursor: Point<Pixels>,
}

impl TextSelectionWindowPoints {
    pub const fn anchor(&self) -> Point<Pixels> {
        self.anchor
    }

    pub const fn cursor(&self) -> Point<Pixels> {
        self.cursor
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextSelectionSnapshot {
    anchor: TextSelectionEndpoint,
    cursor: TextSelectionEndpoint,
    is_selecting: bool,
    window_points: Option<TextSelectionWindowPoints>,
    coverage: TextSelectionCoverage,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSelectionCoverage {
    #[default]
    Bounded,
    FromStart,
    ToEnd,
    Full,
}

impl TextSelectionSnapshot {
    pub(crate) const fn new(anchor: TextSelectionEndpoint, cursor: TextSelectionEndpoint) -> Self {
        Self {
            anchor,
            cursor,
            is_selecting: false,
            window_points: None,
            coverage: TextSelectionCoverage::Bounded,
        }
    }

    pub(crate) const fn with_selecting(mut self, is_selecting: bool) -> Self {
        self.is_selecting = is_selecting;
        self
    }

    pub(crate) const fn with_window_points(
        mut self,
        window_points: Option<TextSelectionWindowPoints>,
    ) -> Self {
        self.window_points = window_points;
        self
    }

    pub const fn anchor(&self) -> TextSelectionEndpoint {
        self.anchor
    }

    pub const fn cursor(&self) -> TextSelectionEndpoint {
        self.cursor
    }

    pub const fn is_selecting(&self) -> bool {
        self.is_selecting
    }

    pub const fn window_points(&self) -> Option<TextSelectionWindowPoints> {
        self.window_points
    }

    pub const fn coverage(&self) -> TextSelectionCoverage {
        self.coverage
    }
}

struct RenderedMarker;

pub struct TextSelectionRegistration {
    hitbox: Hitbox,
    bounds: Bounds<Pixels>,
    scroll_offset: Point<Pixels>,
    scope: TextSelectionScopeId,
    containment: Containment,
    document_order: u64,
    paint_order: bool,
    text_bounds: Vec<Bounds<Pixels>>,
    self_scroll: bool,
    rendered: Option<WeakEntity<RenderedMarker>>,
}

impl TextSelectionRegistration {
    pub fn new(hitbox: Hitbox, bounds: Bounds<Pixels>) -> Self {
        Self {
            hitbox,
            bounds,
            scroll_offset: Point::default(),
            scope: TextSelectionScopeId::default(),
            containment: None,
            document_order: 0,
            paint_order: false,
            text_bounds: Vec::new(),
            self_scroll: false,
            rendered: None,
        }
    }

    pub fn with_rendered_element(
        mut self,
        participant: &TextSelectionHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        self.rendered = Some(
            window
                .use_keyed_state(
                    ElementId::NamedInteger(
                        "text-selection-participant".into(),
                        participant.entity_id().as_u64(),
                    ),
                    cx,
                    |_, _| RenderedMarker,
                )
                .downgrade(),
        );
        self
    }

    fn is_rendered(&self) -> bool {
        self.rendered
            .as_ref()
            .is_some_and(|marker| marker.upgrade().is_some())
    }

    pub(crate) fn with_self_scroll(mut self, self_scroll: bool) -> Self {
        self.self_scroll = self_scroll;
        self
    }

    pub fn with_scroll_offset(mut self, scroll_offset: Point<Pixels>) -> Self {
        self.scroll_offset = scroll_offset;
        self
    }

    pub fn with_scope(mut self, scope: TextSelectionScopeId) -> Self {
        self.scope = scope;
        self
    }

    pub fn with_document_order(mut self, document_order: u64) -> Self {
        self.document_order = document_order;
        self
    }

    pub(crate) fn in_paint_order(mut self) -> Self {
        self.paint_order = true;
        self
    }

    pub fn with_text_bounds(mut self, text_bounds: Vec<Bounds<Pixels>>) -> Self {
        self.text_bounds = text_bounds;
        self
    }

    pub fn hitbox(&self) -> &Hitbox {
        &self.hitbox
    }

    pub const fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }

    pub const fn scroll_offset(&self) -> Point<Pixels> {
        self.scroll_offset
    }

    pub const fn scope(&self) -> TextSelectionScopeId {
        self.scope
    }

    pub const fn document_order(&self) -> u64 {
        self.document_order
    }

    pub fn text_bounds(&self) -> &[Bounds<Pixels>] {
        &self.text_bounds
    }
}

#[derive(Clone)]
pub struct TextSelectionRun {
    document_order: u64,
    text: SharedString,
    layout: TextLayout,
    bounds: Bounds<Pixels>,
    triple_click: TripleClickSelection,
}

#[derive(Clone, Copy)]
enum TripleClickSelection {
    LogicalLine,
    Paragraph,
    Row(Bounds<Pixels>),
}

impl TextSelectionRun {
    pub fn new(text: impl Into<SharedString>, layout: TextLayout, bounds: Bounds<Pixels>) -> Self {
        Self {
            document_order: 0,
            text: text.into(),
            layout,
            bounds,
            triple_click: TripleClickSelection::LogicalLine,
        }
    }

    pub const fn with_document_order(mut self, document_order: u64) -> Self {
        self.document_order = document_order;
        self
    }

    pub(crate) const fn with_paragraph(mut self, row: Option<Bounds<Pixels>>) -> Self {
        self.triple_click = match row {
            Some(row) => TripleClickSelection::Row(row),
            None => TripleClickSelection::Paragraph,
        };
        self
    }

    pub const fn document_order(&self) -> u64 {
        self.document_order
    }

    pub fn text(&self) -> &SharedString {
        &self.text
    }

    pub fn layout(&self) -> &TextLayout {
        &self.layout
    }

    pub const fn bounds(&self) -> Bounds<Pixels> {
        self.bounds
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextSelectionProjection {
    ranges: Vec<Option<Range<usize>>>,
    is_active: bool,
}

impl TextSelectionProjection {
    pub fn ranges(&self) -> &[Option<Range<usize>>] {
        &self.ranges
    }

    pub const fn is_active(&self) -> bool {
        self.is_active
    }
}

fn project_ranges(
    snapshot: Option<TextSelectionSnapshot>,
    runs: &[TextSelectionRun],
) -> TextSelectionProjection {
    let Some(snapshot) = snapshot else {
        return TextSelectionProjection {
            ranges: vec![None; runs.len()],
            is_active: false,
        };
    };
    let Some(window_points) = snapshot.window_points() else {
        return TextSelectionProjection {
            ranges: vec![None; runs.len()],
            is_active: true,
        };
    };

    TextSelectionProjection {
        ranges: runs
            .iter()
            .map(|run| selection_range_for_run(run, window_points.anchor, window_points.cursor))
            .collect(),
        is_active: true,
    }
}

fn selection_range_for_run(
    run: &TextSelectionRun,
    selection_start: Point<Pixels>,
    selection_end: Point<Pixels>,
) -> Option<Range<usize>> {
    if run.text.len() != run.layout.len() || run.text.is_empty() {
        return None;
    }

    let lines = run.layout.line_layouts();
    project_selection_lines(
        &run.text,
        SelectionLayout {
            lines: &lines,
            len: run.layout.len(),
            origin: run.layout.bounds().origin,
            line_height: run.layout.line_height(),
            selection_bounds: None,
        },
        selection_start,
        selection_end,
    )
}

pub(crate) struct SelectionLayout<'a> {
    pub(crate) lines: &'a [Arc<WrappedLineLayout>],
    pub(crate) len: usize,
    pub(crate) origin: Point<Pixels>,
    pub(crate) line_height: Pixels,
    pub(crate) selection_bounds: Option<Bounds<Pixels>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum RowSelection {
    None,
    All,
    Range {
        min_x: Option<Pixels>,
        max_x: Option<Pixels>,
    },
}

fn classify_row(
    row_y: Pixels,
    row_height: Pixels,
    selection_start: Point<Pixels>,
    selection_end: Point<Pixels>,
) -> RowSelection {
    let top = selection_start.y.min(selection_end.y);
    let bottom = selection_start.y.max(selection_end.y);
    if row_y + row_height <= top || row_y > bottom {
        return RowSelection::None;
    }

    let point_in_line = |point: Point<Pixels>| point.y >= row_y && point.y < row_y + row_height;
    if point_in_line(selection_start) && point_in_line(selection_end) {
        return RowSelection::Range {
            min_x: Some(selection_start.x.min(selection_end.x)),
            max_x: Some(selection_start.x.max(selection_end.x)),
        };
    }

    let (top_point, bottom_point) = if selection_start.y < selection_end.y {
        (selection_start, selection_end)
    } else {
        (selection_end, selection_start)
    };
    if point_in_line(top_point) {
        RowSelection::Range {
            min_x: Some(top_point.x),
            max_x: None,
        }
    } else if point_in_line(bottom_point) {
        RowSelection::Range {
            min_x: None,
            max_x: Some(bottom_point.x),
        }
    } else {
        RowSelection::All
    }
}

fn x_in_row_selection(x: Pixels, min_x: Option<Pixels>, max_x: Option<Pixels>) -> bool {
    min_x.is_none_or(|min| x >= min) && max_x.is_none_or(|max| x <= max)
}

fn extend_selection(selection: &mut Option<Range<usize>>, start: usize, end: usize) {
    if start >= end {
        return;
    }
    match selection {
        Some(range) => {
            range.start = range.start.min(start);
            range.end = range.end.max(end);
        }
        None => *selection = Some(start..end),
    }
}

fn intersecting_row_range(
    line_origin_y: Pixels,
    line_height: Pixels,
    row_count: usize,
    band_top: Pixels,
    band_bottom: Pixels,
) -> (usize, usize) {
    let mut first = (((band_top - line_origin_y) / line_height).floor() as isize)
        .clamp(0, row_count as isize) as usize;
    while first > 0 && line_origin_y + (first - 1) as f32 * line_height + line_height > band_top {
        first -= 1;
    }
    while first < row_count && line_origin_y + first as f32 * line_height + line_height <= band_top
    {
        first += 1;
    }

    let mut last_excl = (((band_bottom - line_origin_y) / line_height).floor() as isize + 1)
        .clamp(0, row_count as isize) as usize;
    while last_excl < row_count && line_origin_y + last_excl as f32 * line_height <= band_bottom {
        last_excl += 1;
    }
    while last_excl > first && line_origin_y + (last_excl - 1) as f32 * line_height > band_bottom {
        last_excl -= 1;
    }

    (first, last_excl)
}

fn boundary_glyph(unwrapped: &LineLayout, boundary: WrapBoundary) -> Option<&ShapedGlyph> {
    unwrapped
        .runs
        .get(boundary.run_ix)?
        .glyphs
        .get(boundary.glyph_ix)
}

fn first_glyph_x(unwrapped: &LineLayout) -> Pixels {
    unwrapped
        .runs
        .iter()
        .find_map(|run| run.glyphs.first())
        .map_or(unwrapped.width, |glyph| glyph.position.x)
}

fn last_glyph_in_row(
    unwrapped: &LineLayout,
    start: Option<WrapBoundary>,
    end: Option<WrapBoundary>,
) -> Option<&ShapedGlyph> {
    let (start_run_ix, start_glyph_ix) = start.map_or((0, 0), |b| (b.run_ix, b.glyph_ix));
    let (mut run_ix, glyph_ix) = end.map_or((unwrapped.runs.len(), 0), |b| (b.run_ix, b.glyph_ix));

    if glyph_ix > 0 {
        let prev_glyph_ix = glyph_ix - 1;
        if (run_ix, prev_glyph_ix) < (start_run_ix, start_glyph_ix) {
            return None;
        }
        return unwrapped.runs.get(run_ix)?.glyphs.get(prev_glyph_ix);
    }

    while run_ix > start_run_ix {
        run_ix -= 1;
        let run = unwrapped.runs.get(run_ix)?;
        if let Some(last_glyph_ix) = run.glyphs.len().checked_sub(1) {
            if (run_ix, last_glyph_ix) < (start_run_ix, start_glyph_ix) {
                return None;
            }
            return run.glyphs.get(last_glyph_ix);
        }
    }
    None
}

#[derive(Clone, Copy)]
struct RowGlyphCursor<'a> {
    runs: &'a [ShapedRun],
    run_ix: usize,
    glyph_ix: usize,
    end_run_ix: usize,
    end_glyph_ix: usize,
    row_end_x: Pixels,
}

impl<'a> RowGlyphCursor<'a> {
    fn new(
        unwrapped: &'a LineLayout,
        start: Option<WrapBoundary>,
        end: Option<WrapBoundary>,
        row_end_x: Pixels,
    ) -> Self {
        let (run_ix, glyph_ix) = start.map_or((0, 0), |b| (b.run_ix, b.glyph_ix));
        let (end_run_ix, end_glyph_ix) =
            end.map_or((unwrapped.runs.len(), 0), |b| (b.run_ix, b.glyph_ix));
        let mut cursor = Self {
            runs: &unwrapped.runs,
            run_ix,
            glyph_ix,
            end_run_ix,
            end_glyph_ix,
            row_end_x,
        };
        cursor.skip_empty_runs();
        cursor
    }

    fn skip_empty_runs(&mut self) {
        while self.run_ix < self.end_run_ix {
            let Some(run) = self.runs.get(self.run_ix) else {
                self.run_ix = self.end_run_ix;
                self.glyph_ix = self.end_glyph_ix;
                return;
            };
            if self.glyph_ix < run.glyphs.len() {
                return;
            }
            self.run_ix += 1;
            self.glyph_ix = 0;
        }
    }

    fn peek(&self) -> Option<&'a ShapedGlyph> {
        if self.run_ix > self.end_run_ix
            || (self.run_ix == self.end_run_ix && self.glyph_ix >= self.end_glyph_ix)
        {
            return None;
        }
        self.runs.get(self.run_ix)?.glyphs.get(self.glyph_ix)
    }

    fn bump(&mut self) {
        self.glyph_ix += 1;
        if self.run_ix < self.end_run_ix && self.glyph_ix >= self.runs[self.run_ix].glyphs.len() {
            self.run_ix += 1;
            self.glyph_ix = 0;
            self.skip_empty_runs();
        }
    }

    fn x_for_index(&mut self, target: usize) -> Pixels {
        while let Some(glyph) = self.peek() {
            if glyph.index >= target {
                return glyph.position.x;
            }
            self.bump();
        }
        self.row_end_x
    }
}

fn cursor_is_monotonic(
    mut cursor: RowGlyphCursor<'_>,
    row_start_local: usize,
    row_end_local: usize,
) -> bool {
    let mut prev = row_start_local;
    while let Some(glyph) = cursor.peek() {
        if glyph.index < prev || glyph.index > row_end_local {
            return false;
        }
        prev = glyph.index;
        cursor.bump();
    }
    true
}

struct RowGeometry<'a> {
    text: &'a str,
    line_start: usize,
    line_len: usize,
    clamped_line_end: usize,
    unwrapped: &'a LineLayout,
    start: Option<WrapBoundary>,
    end: Option<WrapBoundary>,
    is_last_row: bool,
    has_newline: bool,
    origin_x: Pixels,
    line_height: Pixels,
}

impl<'a> RowGeometry<'a> {
    fn start_local(&self) -> usize {
        self.start
            .and_then(|b| boundary_glyph(self.unwrapped, b))
            .map_or(0, |g| g.index)
    }

    fn end_local(&self) -> usize {
        self.end
            .and_then(|b| boundary_glyph(self.unwrapped, b))
            .map_or(self.line_len, |g| g.index)
    }

    fn start_x(&self) -> Pixels {
        match self.start {
            Some(b) => boundary_glyph(self.unwrapped, b).map_or(Pixels::ZERO, |g| g.position.x),
            None => first_glyph_x(self.unwrapped),
        }
    }

    fn end_x(&self) -> Pixels {
        self.end
            .and_then(|b| boundary_glyph(self.unwrapped, b))
            .map_or(self.unwrapped.width, |g| g.position.x)
    }

    fn cursor(&self, row_end_x: Pixels) -> RowGlyphCursor<'a> {
        RowGlyphCursor::new(self.unwrapped, self.start, self.end, row_end_x)
    }

    fn extend_visual_glyph(&self, glyph: &ShapedGlyph, selection: &mut Option<Range<usize>>) {
        let byte_start = self.line_start + glyph.index;
        if byte_start < self.clamped_line_end && self.text.is_char_boundary(byte_start) {
            let cluster_len = self.text[byte_start..self.clamped_line_end]
                .graphemes(true)
                .next()
                .map_or(0, str::len);
            extend_selection(selection, byte_start, byte_start + cluster_len);
        }
    }

    fn project_all(&self, selection: &mut Option<Range<usize>>) {
        let row_start_local = self.start_local();
        let row_end_local = self.end_local();
        let row_end_x = self.end_x();
        let cursor = self.cursor(row_end_x);
        let first_glyph = cursor.peek();
        let last_glyph = last_glyph_in_row(self.unwrapped, self.start, self.end);

        let monotonic_bounds = row_start_local <= row_end_local
            && first_glyph.is_none_or(|g| g.index >= row_start_local && g.index <= row_end_local)
            && last_glyph.is_none_or(|g| g.index >= row_start_local && g.index <= row_end_local);

        if monotonic_bounds {
            let start_byte = (self.line_start + row_start_local).min(self.clamped_line_end);
            let end_byte = if self.is_last_row && self.has_newline {
                self.line_start + self.line_len + 1
            } else {
                (self.line_start + row_end_local).min(self.clamped_line_end)
            };
            extend_selection(selection, start_byte, end_byte);
        } else {
            let mut cursor = cursor;
            while let Some(glyph) = cursor.peek() {
                cursor.bump();
                self.extend_visual_glyph(glyph, selection);
            }
            if self.is_last_row && self.has_newline {
                extend_selection(
                    selection,
                    self.line_start + self.line_len,
                    self.line_start + self.line_len + 1,
                );
            }
        }
    }

    fn project_range(
        &self,
        min_x: Option<Pixels>,
        max_x: Option<Pixels>,
        selection: &mut Option<Range<usize>>,
    ) {
        let row_start_local = self.start_local();
        let row_end_local = self.end_local();
        let row_start_x = self.start_x();
        let row_end_x = self.end_x();
        let mut cursor = self.cursor(row_end_x);

        let row_start_byte = self.line_start + row_start_local;
        let row_end_byte = self.line_start + row_end_local;
        let is_monotonic = row_start_local <= row_end_local
            && row_end_byte <= self.clamped_line_end
            && self.text.is_char_boundary(row_start_byte)
            && self.text.is_char_boundary(row_end_byte)
            && cursor_is_monotonic(cursor, row_start_local, row_end_local);

        if is_monotonic {
            let row_text = &self.text[row_start_byte..row_end_byte];
            let mut cur_x = cursor.x_for_index(row_start_local);
            for (rel_offset, ch) in row_text.char_indices() {
                let local_offset = row_start_local + rel_offset;
                let local_next = local_offset + ch.len_utf8();
                let x0 = cur_x;
                let x1 = cursor.x_for_index(local_next);
                cur_x = x1;

                let pos_x = self.origin_x + (x0 - row_start_x);
                let next_x = self.origin_x + (x1 - row_start_x);
                let center_x = pos_x + (next_x - pos_x).half();
                if x_in_row_selection(center_x, min_x, max_x) {
                    extend_selection(
                        selection,
                        self.line_start + local_offset,
                        self.line_start + local_next,
                    );
                }
            }
        } else {
            while let Some(glyph) = cursor.peek() {
                cursor.bump();
                let next_x = cursor.peek().map_or(row_end_x, |next| next.position.x);
                let pos_x = self.origin_x + (glyph.position.x - row_start_x);
                let end_x = self.origin_x + (next_x - row_start_x);
                let center_x = pos_x + (end_x - pos_x).half();
                if x_in_row_selection(center_x, min_x, max_x) {
                    self.extend_visual_glyph(glyph, selection);
                }
            }
        }

        if self.is_last_row && self.has_newline {
            let newline_x = self.origin_x + (row_end_x - row_start_x);
            let center_x = newline_x + self.line_height.half().half();
            if x_in_row_selection(center_x, min_x, max_x) {
                extend_selection(
                    selection,
                    self.line_start + self.line_len,
                    self.line_start + self.line_len + 1,
                );
            }
        }
    }
}

pub(crate) fn project_selection_lines(
    text: &str,
    layout: SelectionLayout<'_>,
    selection_start: Point<Pixels>,
    selection_end: Point<Pixels>,
) -> Option<Range<usize>> {
    if text.is_empty() || layout.lines.is_empty() {
        return None;
    }

    let (rows_top, rows_bottom) = match layout.selection_bounds {
        Some(bounds) => (bounds.top(), bounds.bottom()),
        None => rows_extent_for_lines(
            layout.lines,
            layout.origin.y,
            layout.line_height,
            layout.line_height,
        ),
    };
    let band_top = selection_start.y.min(selection_end.y);
    let band_bottom = selection_start.y.max(selection_end.y);
    if rows_bottom <= band_top || rows_top > band_bottom {
        return None;
    }
    if band_top < rows_top && band_bottom >= rows_bottom && layout.len >= text.len() {
        return Some(0..text.len());
    }

    let fixed_row_selection = layout.selection_bounds.map(|bounds| {
        classify_row(
            bounds.top(),
            bounds.size.height,
            selection_start,
            selection_end,
        )
    });
    if fixed_row_selection == Some(RowSelection::None) {
        return None;
    }

    let mut selection: Option<Range<usize>> = None;
    let mut line_origin_y = layout.origin.y;
    let mut line_start = 0usize;

    for (line_ix, line) in layout.lines.iter().enumerate() {
        if line_start >= text.len() {
            break;
        }
        let line_len = line.len();
        let line_end = line_start + line_len;
        let clamped_line_end = line_end.min(text.len());
        let has_newline = line_ix + 1 < layout.lines.len()
            && line_end < text.len()
            && text.as_bytes()[line_end] == b'\n';
        let line_end_with_newline = if has_newline {
            line_end + 1
        } else {
            clamped_line_end
        };
        let row_count = line.wrap_boundaries.len() + 1;
        let line_total_height = line.size(layout.line_height).height;
        let make_row = |row_ix: usize| RowGeometry {
            text,
            line_start,
            line_len,
            clamped_line_end,
            unwrapped: &line.unwrapped_layout,
            start: row_ix.checked_sub(1).map(|prev| line.wrap_boundaries[prev]),
            end: line.wrap_boundaries.get(row_ix).copied(),
            is_last_row: row_ix + 1 == row_count,
            has_newline,
            origin_x: layout.origin.x,
            line_height: layout.line_height,
        };

        if let Some(fixed) = fixed_row_selection {
            match fixed {
                RowSelection::None => break,
                RowSelection::All => {
                    extend_selection(&mut selection, line_start, line_end_with_newline);
                }
                RowSelection::Range { min_x, max_x } => {
                    for row_ix in 0..row_count {
                        make_row(row_ix).project_range(min_x, max_x, &mut selection);
                    }
                }
            }
            line_origin_y += line_total_height;
            line_start = line_end + 1;
            continue;
        }

        let (first_row, last_row_excl) = if layout.line_height > Pixels::ZERO {
            let last_row_y = line_origin_y + line.wrap_boundaries.len() as f32 * layout.line_height;
            let last_row_bottom = last_row_y + layout.line_height;
            if last_row_bottom <= band_top {
                line_origin_y += line_total_height;
                line_start = line_end + 1;
                continue;
            }
            if line_origin_y > band_bottom {
                break;
            }
            if band_top < line_origin_y && band_bottom >= last_row_bottom {
                extend_selection(&mut selection, line_start, line_end_with_newline);
                line_origin_y += line_total_height;
                line_start = line_end + 1;
                continue;
            }
            intersecting_row_range(
                line_origin_y,
                layout.line_height,
                row_count,
                band_top,
                band_bottom,
            )
        } else {
            (0, row_count)
        };

        for row_ix in first_row..last_row_excl {
            let row_y = line_origin_y + row_ix as f32 * layout.line_height;
            match classify_row(row_y, layout.line_height, selection_start, selection_end) {
                RowSelection::None => {}
                RowSelection::All => make_row(row_ix).project_all(&mut selection),
                RowSelection::Range { min_x, max_x } => {
                    make_row(row_ix).project_range(min_x, max_x, &mut selection);
                }
            }
        }

        line_origin_y += line_total_height;
        line_start = line_end + 1;
    }

    selection
}

pub(crate) fn rows_extent_for_lines(
    lines: &[Arc<WrappedLineLayout>],
    top: Pixels,
    layout_line_height: Pixels,
    row_height: Pixels,
) -> (Pixels, Pixels) {
    let mut last_line_top = top;
    for line in lines.iter().take(lines.len().saturating_sub(1)) {
        last_line_top += line.size(layout_line_height).height;
    }
    let last_row_top = lines.last().map_or(top, |line| {
        last_line_top + line.wrap_boundaries.len() as f32 * layout_line_height
    });
    (top, last_row_top + row_height)
}

fn carets_for_multi_click(
    runs: &[TextSelectionRun],
    position: Point<Pixels>,
    click_count: usize,
) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
    let run = runs.iter().find(|run| run.bounds.contains(&position))?;
    if run.text.len() != run.layout.len() {
        return None;
    }
    let offset = match run.layout.index_for_position(position) {
        Ok(offset) => offset,
        Err(nearest) if click_count >= 3 => nearest,
        Err(_) => return None,
    };
    unit_carets(run, offset, click_count)
}

fn unit_carets(
    run: &TextSelectionRun,
    offset: usize,
    click_count: usize,
) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
    let range = match click_count {
        2 => word_range_at(&run.text, offset)?,
        3.. => match run.triple_click {
            TripleClickSelection::LogicalLine => line_range_at(&run.text, offset),
            TripleClickSelection::Paragraph => 0..run.text.len(),
            TripleClickSelection::Row(row) => {
                return Some((
                    caret_line_box(row.origin, row.size.height),
                    caret_line_box(row.top_right(), row.size.height),
                ));
            }
        },
        _ => return None,
    };
    if range.is_empty() {
        return None;
    }
    let line_height = run.layout.line_height();
    Some((
        caret_line_box(run.layout.position_for_index(range.start)?, line_height),
        caret_line_box(run.layout.position_for_index(range.end)?, line_height),
    ))
}

type FocusCallback = Rc<dyn Fn(&mut Window, &mut App)>;
type ClearHandler = Rc<dyn Fn(&mut App)>;
type CopyCallback = Rc<dyn Fn(&mut App) -> String>;
type ContentKeyResolver = Rc<dyn Fn(Point<Pixels>, &App) -> Option<TextSelectionContentKey>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextSelectionEvent {
    SelectionChanged(Option<TextSelectionSnapshot>),
    AutoScroll(Option<Pixels>),
    Cleared,
}

struct CopyItem {
    document_order: u64,
    callback: Option<CopyCallback>,
    fallback: String,
}

fn resolve_copy_items(mut items: Vec<CopyItem>, cx: &mut App) -> String {
    items.sort_by_key(|item| item.document_order);
    items
        .into_iter()
        .map(|item| {
            item.callback
                .map(|callback| callback(cx))
                .unwrap_or(item.fallback)
        })
        .filter(|text| !text.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn dispatch_clear_handlers(handlers: Vec<ClearHandler>, cx: &mut App) {
    for handler in handlers {
        handler(cx);
    }
}

fn clear_departed_participants(
    participants: Vec<Entity<SelectableTextState>>,
    cx: &mut App,
) -> Vec<ClearHandler> {
    participants
        .into_iter()
        .filter_map(|participant| {
            participant
                .read(cx)
                .has_selection_to_clear()
                .then(|| participant.update(cx, |state, cx| state.clear_state(cx)))
                .flatten()
        })
        .collect()
}

struct SelectableTextState {
    fallback_copy_text: String,
    window_selection: RefCell<Option<WeakEntity<WindowSelectionState>>>,
    projected_copy_text: RefCell<Option<String>>,
    runs: RefCell<Vec<TextSelectionRun>>,
    local_selection: bool,
    snapshot: Option<TextSelectionSnapshot>,
    on_focus: Option<FocusCallback>,
    clear: Option<ClearHandler>,
    copy: Option<CopyCallback>,
    content_key_resolver: Option<ContentKeyResolver>,
}

impl EventEmitter<TextSelectionEvent> for SelectableTextState {}

impl SelectableTextState {
    fn new(fallback_copy_text: impl Into<String>) -> Self {
        Self {
            fallback_copy_text: fallback_copy_text.into(),
            window_selection: RefCell::new(None),
            projected_copy_text: RefCell::new(None),
            runs: RefCell::new(Vec::new()),
            local_selection: false,
            snapshot: None,
            on_focus: None,
            clear: None,
            copy: None,
            content_key_resolver: None,
        }
    }

    fn snapshot(&self) -> Option<TextSelectionSnapshot> {
        self.snapshot
    }

    fn set_fallback_copy_text(&mut self, text: impl Into<String>) {
        self.fallback_copy_text = text.into();
        *self.projected_copy_text.get_mut() = None;
    }

    fn set_local_selection(&mut self, active: bool) {
        self.local_selection = active;
    }

    fn update_runs(&self, runs: &[TextSelectionRun]) -> TextSelectionProjection {
        *self.runs.borrow_mut() = runs.to_vec();
        let states = project_ranges(self.snapshot, runs);
        let mut selected_runs = runs
            .iter()
            .zip(states.ranges())
            .enumerate()
            .filter_map(|(index, (run, state))| {
                state.as_ref().map(|range| {
                    debug_assert!(run.text.is_char_boundary(range.start));
                    debug_assert!(run.text.is_char_boundary(range.end));
                    (
                        run.document_order,
                        index,
                        run.text[range.clone()].to_string(),
                    )
                })
            })
            .collect::<Vec<_>>();
        selected_runs.sort_by_key(|(order, index, _)| (*order, *index));
        *self.projected_copy_text.borrow_mut() =
            Some(selected_runs.into_iter().map(|(_, _, text)| text).collect());
        states
    }

    fn set_focus_handler(&mut self, callback: impl Fn(&mut Window, &mut App) + 'static) {
        self.on_focus = Some(Rc::new(callback));
    }

    fn clear_with(&mut self, callback: impl Fn(&mut App) + 'static) {
        self.clear = Some(Rc::new(callback));
    }

    fn copy_with(&mut self, callback: impl Fn(&mut App) -> String + 'static) {
        self.copy = Some(Rc::new(callback));
    }

    fn resolve_content_key_with(
        &mut self,
        callback: impl Fn(Point<Pixels>, &App) -> Option<TextSelectionContentKey> + 'static,
    ) {
        self.content_key_resolver = Some(Rc::new(callback));
    }

    fn set_snapshot_quietly(&mut self, snapshot: Option<TextSelectionSnapshot>) -> bool {
        if self.snapshot == snapshot {
            return false;
        }
        self.snapshot = snapshot;
        *self.projected_copy_text.get_mut() = None;
        true
    }

    fn set_snapshot(&mut self, snapshot: Option<TextSelectionSnapshot>, cx: &mut Context<Self>) {
        if self.set_snapshot_quietly(snapshot) {
            cx.emit(TextSelectionEvent::SelectionChanged(snapshot));
        }
    }

    fn has_selection_to_clear(&self) -> bool {
        self.snapshot.is_some() || self.local_selection
    }

    fn clear_state(&mut self, cx: &mut Context<Self>) -> Option<ClearHandler> {
        self.snapshot = None;
        *self.projected_copy_text.get_mut() = None;
        self.local_selection = false;
        cx.emit(TextSelectionEvent::Cleared);
        cx.emit(TextSelectionEvent::SelectionChanged(None));
        self.clear.clone()
    }

    fn set_auto_scroll(&self, delta: Option<Pixels>, cx: &mut Context<Self>) {
        cx.emit(TextSelectionEvent::AutoScroll(delta));
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        if let Some(callback) = self.on_focus.clone() {
            window.defer(cx, move |window, cx| callback(window, cx));
        }
    }

    fn copy_item(&self, document_order: u64) -> Option<CopyItem> {
        (self.snapshot.is_some() || self.local_selection).then(|| CopyItem {
            document_order,
            callback: self.copy.clone(),
            fallback: self
                .projected_copy_text
                .borrow()
                .clone()
                .unwrap_or_else(|| self.fallback_copy_text.clone()),
        })
    }
}

#[derive(Clone)]
pub struct TextSelectionHandle(Entity<SelectableTextState>);

impl TextSelectionHandle {
    pub fn new(fallback_copy_text: impl Into<String>, cx: &mut App) -> Self {
        Self(cx.new(|_| SelectableTextState::new(fallback_copy_text)))
    }

    pub fn entity_id(&self) -> EntityId {
        self.0.entity_id()
    }

    pub fn snapshot(&self, cx: &App) -> Option<TextSelectionSnapshot> {
        self.0.read(cx).snapshot()
    }

    pub(crate) fn record_table_cell(&self, bounds: Bounds<Pixels>, cx: &App) {
        let Some(state) = self.window_selection(cx) else {
            return;
        };
        let state = state.read(cx);
        let Some(snapshot) = self.snapshot(cx) else {
            return;
        };
        if snapshot.anchor().entity_id() == Some(self.entity_id())
            && snapshot
                .window_points()
                .is_some_and(|points| bounds.contains(&points.anchor()))
        {
            state
                .table_cell_anchor
                .set(Some((snapshot.anchor(), bounds)));
        }
    }

    pub(crate) fn table_cell_selection(&self, cx: &App) -> Option<Bounds<Pixels>> {
        let state = self.window_selection(cx)?;
        let state = state.read(cx);
        let (anchor, bounds) = state.table_cell_anchor.get()?;
        (self.snapshot(cx)?.anchor() == anchor).then_some(bounds)
    }

    pub(crate) fn clear_table_cell_selection(&self, cx: &App) {
        if let Some(state) = self.window_selection(cx) {
            let state = state.read(cx);
            if state
                .table_cell_anchor
                .get()
                .is_some_and(|(endpoint, _)| endpoint.entity_id() == Some(self.entity_id()))
            {
                state.table_cell_anchor.set(None);
            }
        }
    }

    fn window_selection(&self, cx: &App) -> Option<Entity<WindowSelectionState>> {
        self.0
            .read(cx)
            .window_selection
            .borrow()
            .as_ref()?
            .upgrade()
    }

    pub fn set_fallback_copy_text(&self, text: impl Into<String>, cx: &mut App) {
        self.0
            .update(cx, |state, _| state.set_fallback_copy_text(text));
    }

    pub fn set_local_selection(&self, active: bool, cx: &mut App) {
        self.0
            .update(cx, |state, _| state.set_local_selection(active));
    }

    pub fn has_local_selection(&self, cx: &App) -> bool {
        self.0.read(cx).local_selection
    }

    pub fn register(
        &self,
        mut registration: TextSelectionRegistration,
        window: &mut Window,
        cx: &mut App,
    ) {
        let window_id = window.window_handle().window_id();
        if let Some(scope) = current_text_selection_scope(window_id, cx) {
            registration.scope = scope;
        }
        registration.containment = current_text_selection_containment(window_id, cx);
        let Some(state) = WindowSelectionState::existing(window, cx) else {
            return;
        };
        *self.0.read(cx).window_selection.borrow_mut() = Some(state.downgrade());
        state.read(cx).register_quietly(self, registration);
        let snapshot = state.read(cx).participant_snapshot(self.entity_id());
        if self.snapshot(cx) != snapshot {
            self.0.update(cx, |participant, _| {
                participant.set_snapshot_quietly(snapshot);
            });
            state
                .read(cx)
                .draw_changed
                .borrow_mut()
                .insert(self.entity_id(), self.downgrade());
        }
        schedule_selection_frame(&state, window, cx);
    }

    pub fn update_runs(&self, runs: &[TextSelectionRun], cx: &mut App) -> TextSelectionProjection {
        self.0.read(cx).update_runs(runs)
    }

    pub(crate) fn projected_copy_text(&self, cx: &App) -> Option<String> {
        self.0
            .read(cx)
            .copy_item(0)
            .filter(|item| item.callback.is_none())
            .map(|item| item.fallback)
    }

    pub(crate) fn set_hit_test_runs(&self, runs: &[TextSelectionRun], cx: &mut App) {
        *self.0.read(cx).runs.borrow_mut() = runs.to_vec();
    }

    pub(crate) fn hold_multi_click(
        &self,
        start: Bounds<Pixels>,
        end: Bounds<Pixels>,
        click_count: usize,
        cx: &mut App,
    ) {
        let Some(state) = self.window_selection(cx) else {
            return;
        };
        state.update(cx, |state, cx| {
            if let Some(unit) = state.unit_of(&self.0, start, end, click_count, cx) {
                state.hold_unit(unit, cx);
            }
        });
    }

    pub fn subscribe(
        &self,
        mut callback: impl FnMut(&TextSelectionEvent, &mut App) + 'static,
        cx: &mut App,
    ) -> Subscription {
        cx.subscribe(&self.0, move |_, event, cx| callback(event, cx))
    }

    #[must_use = "retain the subscription or explicitly detach it"]
    pub fn refresh_window_on_change(&self, window: &Window, cx: &mut App) -> Subscription {
        let window = window.window_handle();
        self.subscribe(
            move |event, cx| {
                if matches!(event, TextSelectionEvent::SelectionChanged(_)) {
                    _ = window.update(cx, |_, window, _| window.refresh());
                }
            },
            cx,
        )
    }

    pub fn focus_with(&self, callback: impl Fn(&mut Window, &mut App) + 'static, cx: &mut App) {
        self.0
            .update(cx, |state, _| state.set_focus_handler(callback));
    }

    pub fn clear_with(&self, callback: impl Fn(&mut App) + 'static, cx: &mut App) {
        self.0.update(cx, |state, _| state.clear_with(callback));
    }

    pub fn copy_with(&self, callback: impl Fn(&mut App) -> String + 'static, cx: &mut App) {
        self.0.update(cx, |state, _| state.copy_with(callback));
    }

    pub fn resolve_content_key_with(
        &self,
        callback: impl Fn(Point<Pixels>, &App) -> Option<TextSelectionContentKey> + 'static,
        cx: &mut App,
    ) {
        self.0
            .update(cx, |state, _| state.resolve_content_key_with(callback));
    }

    fn downgrade(&self) -> WeakEntity<SelectableTextState> {
        self.0.downgrade()
    }
}

#[derive(Clone)]
struct ParticipantRegistration {
    participant: WeakEntity<SelectableTextState>,
    registration: Rc<TextSelectionRegistration>,
    document_order: u64,
    generation: u64,
}

#[derive(Clone)]
struct SelectionEndpoint {
    participant: Option<WeakEntity<SelectableTextState>>,
    point: Point<Pixels>,
    inside: bool,
    inside_text: bool,
    content_key: Option<TextSelectionContentKey>,
    content_key_resolver: Option<(ContentKeyResolver, Point<Pixels>)>,
}

impl SelectionEndpoint {
    fn snapshot(&self) -> TextSelectionEndpoint {
        let snapshot = TextSelectionEndpoint::new(self.entity_id(), self.point);
        if let Some(content_key) = self.content_key {
            snapshot.with_content_key(content_key)
        } else {
            snapshot
        }
    }

    fn resolve(
        &self,
        participants: &HashMap<EntityId, ParticipantRegistration>,
    ) -> Option<Point<Pixels>> {
        let participant = self.participant.as_ref()?;
        let registration = participants.get(&participant.entity_id())?;
        participant.upgrade()?;
        Some(
            self.point
                + registration.registration.scroll_offset
                + registration.registration.bounds.origin,
        )
    }

    fn entity_id(&self) -> Option<EntityId> {
        self.participant
            .as_ref()
            .map(|participant| participant.entity_id())
    }

    fn moved(&self, delta: Point<Pixels>) -> Self {
        let point = self.point + delta;
        Self {
            point,
            content_key: None,
            content_key_resolver: self
                .content_key_resolver
                .clone()
                .map(|(resolver, _)| (resolver, point)),
            ..self.clone()
        }
    }
}

#[derive(Clone)]
struct SelectionUnit {
    click_count: usize,
    start: SelectionEndpoint,
    end: SelectionEndpoint,
    row_heights: (Pixels, Pixels),
}

#[derive(Default)]
struct ParticipantPaintOrder {
    next: u64,
    painted: Vec<EntityId>,
    last: Option<u64>,
    dirty: bool,
    refresh_requested: bool,
}

#[derive(Default)]
struct WindowSelectionState {
    participants: RefCell<HashMap<EntityId, ParticipantRegistration>>,
    active_scope: TextSelectionScopeId,
    table_cell_anchor: Cell<Option<(TextSelectionEndpoint, Bounds<Pixels>)>>,
    anchor: Option<SelectionEndpoint>,
    cursor: Option<SelectionEndpoint>,
    pending_extension_anchor: Option<SelectionEndpoint>,
    unit: Option<SelectionUnit>,
    is_selecting: bool,
    did_hit_text: bool,
    frame_generation: Cell<u64>,
    finish_frame_scheduled: Cell<bool>,
    layer_painted: Cell<bool>,
    paint_order: RefCell<ParticipantPaintOrder>,
    draw_changed: RefCell<HashMap<EntityId, WeakEntity<SelectableTextState>>>,
    refresh_held_cursor: Cell<bool>,
    mouse_down_prepared: bool,
    mouse_lifecycle: Vec<Subscription>,
    auto_scroll: AutoScroll,
    auto_scroll_stall: (Option<(Bounds<Pixels>, Point<Pixels>)>, u8),
    keep_regions: HashMap<GlobalElementId, Hitbox>,
    containment_regions: HashMap<GlobalElementId, ContainmentRegion>,
    containment_draws: u64,
    drag_containment: Option<Containment>,
}

impl WindowSelectionState {
    fn resolve_content_keys(state: &Entity<Self>, cx: &mut App) {
        let pending = state.read_with(cx, |state, _| {
            [
                state
                    .anchor
                    .as_ref()
                    .and_then(|endpoint| endpoint.content_key_resolver.clone()),
                state
                    .cursor
                    .as_ref()
                    .and_then(|endpoint| endpoint.content_key_resolver.clone()),
            ]
        });
        if pending.iter().all(Option::is_none) && !state.read(cx).is_active() {
            return;
        }
        let resolved =
            pending.map(|pending| pending.and_then(|(callback, point)| callback(point, cx)));
        state.update(cx, |state, cx| {
            if let (Some(endpoint), Some(key)) = (state.anchor.as_mut(), resolved[0]) {
                endpoint.content_key = Some(key);
                endpoint.content_key_resolver = None;
            }
            if let (Some(endpoint), Some(key)) = (state.cursor.as_mut(), resolved[1]) {
                endpoint.content_key = Some(key);
                endpoint.content_key_resolver = None;
            }
            state.publish_snapshots(cx);
        });
    }
    fn acquire(window_id: gpui::WindowId, cx: &mut App) -> Entity<Self> {
        if !cx.has_global::<SelectionStateRegistry>() {
            cx.set_global(SelectionStateRegistry::default());
        }
        if let Some(state) = cx
            .global::<SelectionStateRegistry>()
            .0
            .get(&window_id)
            .and_then(WeakEntity::upgrade)
        {
            return state;
        }

        let active_scope = if cx.has_global::<PendingTextSelectionScopes>() {
            cx.global_mut::<PendingTextSelectionScopes>()
                .0
                .remove(&window_id)
                .unwrap_or_default()
        } else {
            TextSelectionScopeId::default()
        };

        let state = cx.new(move |cx| {
            let entity_id = cx.entity_id();
            cx.on_release(move |state: &mut WindowSelectionState, cx| {
                let handlers = state.clear_state(cx);
                if cx.has_global::<SelectionStateRegistry>() {
                    let registry = &mut cx.global_mut::<SelectionStateRegistry>().0;
                    if registry
                        .get(&window_id)
                        .is_some_and(|state| state.entity_id() == entity_id)
                    {
                        registry.remove(&window_id);
                    }
                }
                if !handlers.is_empty() {
                    cx.defer(move |cx| dispatch_clear_handlers(handlers, cx));
                }
            })
            .detach();
            Self {
                active_scope,
                ..Self::default()
            }
        });
        cx.global_mut::<SelectionStateRegistry>()
            .0
            .insert(window_id, state.downgrade());
        state
    }

    fn existing(window: &Window, cx: &App) -> Option<Entity<Self>> {
        if !cx.has_global::<SelectionStateRegistry>() {
            return None;
        }
        cx.global::<SelectionStateRegistry>()
            .0
            .get(&window.window_handle().window_id())
            .and_then(WeakEntity::upgrade)
    }

    fn set_active_scope_state(
        &mut self,
        scope: TextSelectionScopeId,
        cx: &mut App,
    ) -> Vec<ClearHandler> {
        if self.active_scope == scope {
            return Vec::new();
        }
        let handlers = self.clear_state(cx);
        self.active_scope = scope;
        self.publish_snapshots(cx);
        handlers
    }

    fn stale_participants(
        &self,
        full_frame: bool,
    ) -> Vec<(EntityId, WeakEntity<SelectableTextState>)> {
        let generation = self.frame_generation.get();
        self.participants
            .borrow()
            .iter()
            .filter_map(|(id, participant)| {
                let registration = &participant.registration;
                let missed_frame = participant.generation != generation
                    && !registration.is_rendered()
                    && (full_frame || registration.rendered.is_some());
                (missed_frame || participant.participant.upgrade().is_none())
                    .then(|| (*id, participant.participant.clone()))
            })
            .collect()
    }

    fn endpoint_departed(&self, stale: &[(EntityId, WeakEntity<SelectableTextState>)]) -> bool {
        stale.iter().any(|(id, _)| {
            [
                self.anchor.as_ref(),
                self.cursor.as_ref(),
                self.pending_extension_anchor.as_ref(),
            ]
            .into_iter()
            .flatten()
            .chain(self.unit.iter().flat_map(|unit| [&unit.start, &unit.end]))
            .any(|endpoint| endpoint.entity_id() == Some(*id))
        })
    }

    fn remove_stale_participants(
        &self,
        stale: Vec<(EntityId, WeakEntity<SelectableTextState>)>,
    ) -> Vec<Entity<SelectableTextState>> {
        let mut participants = self.participants.borrow_mut();
        stale
            .into_iter()
            .filter_map(|(id, participant)| {
                participants.remove(&id);
                participant.upgrade()
            })
            .collect()
    }

    fn finish_registrations(&self) -> bool {
        let generation = self.frame_generation.get();
        let mut participants = self.participants.borrow_mut();
        let mut order = self.paint_order.borrow_mut();
        let complete = participants.values().all(|participant| {
            !participant.registration.paint_order || participant.generation == generation
        });
        let refresh = if complete {
            let mut next = 0;
            for id in order.painted.drain(..) {
                if let Some(participant) = participants.get_mut(&id)
                    && participant.registration.paint_order
                {
                    next += 1;
                    participant.document_order = next;
                }
            }
            order.next = next;
            order.dirty = false;
            order.refresh_requested = false;
            false
        } else {
            let refresh = order.dirty && !order.refresh_requested;
            order.refresh_requested |= refresh;
            order.painted.clear();
            refresh
        };
        order.last = None;
        self.finish_frame_scheduled.set(false);
        self.layer_painted.set(false);
        self.frame_generation.set(generation.wrapping_add(1));
        refresh
    }

    fn schedule_finish_frame(&self) -> bool {
        !self.finish_frame_scheduled.replace(true)
    }

    fn is_active(&self) -> bool {
        self.anchor.is_some()
            || self.cursor.is_some()
            || self.pending_extension_anchor.is_some()
            || self.is_selecting
            || self.refresh_held_cursor.get()
    }

    fn register_quietly(
        &self,
        selection: &TextSelectionHandle,
        registration: TextSelectionRegistration,
    ) {
        let mut participants = self.participants.borrow_mut();
        let previous = participants.get(&selection.entity_id());
        if self.is_selecting
            && registration.self_scroll
            && self.anchor.as_ref().and_then(SelectionEndpoint::entity_id)
                == Some(selection.entity_id())
            && previous.is_some_and(|previous| {
                previous.registration.scroll_offset != registration.scroll_offset
                    || previous.registration.bounds != registration.bounds
            })
        {
            self.refresh_held_cursor.set(true);
        }
        let generation = self.frame_generation.get();
        let document_order = if registration.paint_order {
            let mut order = self.paint_order.borrow_mut();
            let previous = previous.filter(|previous| previous.registration.paint_order);
            let number = previous.map_or_else(
                || {
                    order.next += 1;
                    order.dirty = true;
                    order.next
                },
                |previous| previous.document_order,
            );
            if previous.is_some_and(|previous| {
                previous
                    .registration
                    .rendered
                    .as_ref()
                    .map(|marker| marker.entity_id())
                    != registration
                        .rendered
                        .as_ref()
                        .map(|marker| marker.entity_id())
            }) {
                order.dirty = true;
            }
            let inverted = order.last.is_some_and(|last| last > number);
            order.dirty |= inverted;
            order.last = Some(number);
            order.painted.push(selection.entity_id());
            number
        } else {
            registration.document_order
        };
        participants.insert(
            selection.entity_id(),
            ParticipantRegistration {
                participant: selection.downgrade(),
                registration: Rc::new(registration),
                document_order,
                generation,
            },
        );
    }

    pub fn end(&mut self, cx: &mut App) {
        self.pending_extension_anchor = None;
        if !self.is_selecting {
            return;
        }
        self.is_selecting = false;
        if !self.did_hit_text {
            self.anchor = None;
            self.cursor = None;
        }
        self.stop_anchor_auto_scroll(cx);
        self.publish_snapshots(cx);
    }

    pub fn clear(&mut self, cx: &mut App) {
        let handlers = self.clear_state(cx);
        dispatch_clear_handlers(handlers, cx);
    }

    fn clear_state(&mut self, cx: &mut App) -> Vec<ClearHandler> {
        self.draw_changed.get_mut().clear();
        self.table_cell_anchor.set(None);
        self.stop_anchor_auto_scroll(cx);
        self.anchor = None;
        self.cursor = None;
        self.pending_extension_anchor = None;
        self.unit = None;
        self.drag_containment = None;
        self.is_selecting = false;
        self.did_hit_text = false;
        self.prune_dead_participants();
        self.participants
            .borrow()
            .values()
            .filter_map(|registration| registration.participant.upgrade())
            .filter_map(|participant| participant.update(cx, |state, cx| state.clear_state(cx)))
            .collect()
    }

    fn keeps_selection_at(&self, position: Point<Pixels>, window: &Window) -> bool {
        self.keep_regions.values().any(|hitbox| {
            hitbox.bounds.contains(&position) && hitbox.is_hovered_at(position, window)
        })
    }

    fn copy_items(&self, cx: &App) -> Vec<CopyItem> {
        self.participants
            .borrow()
            .values()
            .filter_map(|registration| {
                let participant = registration.participant.upgrade()?;
                participant.read(cx).copy_item(registration.document_order)
            })
            .collect()
    }

    pub fn has_selection(&self, cx: &App) -> bool {
        self.snapshot().is_some()
            || self.participants.borrow().values().any(|registration| {
                registration
                    .participant
                    .upgrade()
                    .is_some_and(|participant| participant.read(cx).local_selection)
            })
    }

    pub fn snapshot(&self) -> Option<TextSelectionSnapshot> {
        if !self.did_hit_text {
            return None;
        }
        let anchor_endpoint = self.anchor.as_ref()?;
        let cursor_endpoint = self.cursor.as_ref()?;
        let anchor = anchor_endpoint.resolve(&self.participants.borrow())?;
        let cursor = cursor_endpoint.resolve(&self.participants.borrow())?;
        (anchor != cursor).then(|| {
            TextSelectionSnapshot::new(anchor_endpoint.snapshot(), cursor_endpoint.snapshot())
                .with_selecting(self.is_selecting)
                .with_window_points(Some(TextSelectionWindowPoints { anchor, cursor }))
        })
    }

    fn prepare_for_mouse_down(&mut self, extend: bool, cx: &mut App) -> Vec<ClearHandler> {
        let pending_extension_anchor = extend.then(|| self.anchor.clone()).flatten();
        let unit = extend.then(|| self.unit.take()).flatten();
        if !extend {
            self.table_cell_anchor.set(None);
        }
        self.stop_anchor_auto_scroll(cx);
        self.anchor = None;
        self.cursor = None;
        self.pending_extension_anchor = None;
        self.unit = unit;
        self.is_selecting = false;
        self.did_hit_text = false;
        self.prune_dead_participants();
        let handlers = self
            .participants
            .borrow()
            .values()
            .filter_map(|registration| registration.participant.upgrade())
            .filter_map(|participant| participant.update(cx, |state, cx| state.clear_state(cx)))
            .collect();
        self.pending_extension_anchor = pending_extension_anchor;
        handlers
    }

    fn begin_in_window(
        &mut self,
        position: Point<Pixels>,
        extend: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.begin_impl(position, extend, true, Some(window), cx);
    }

    fn update_in_window(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !cx.has_active_drag() {
            self.update_impl(position, Some(window), cx);
            self.update_auto_scroll(position, window, cx);
        }
    }

    fn select_at(
        &mut self,
        position: Point<Pixels>,
        click_count: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<SelectionUnit> {
        GlobalState::init(cx);
        if GlobalState::is_text_selection_suppressed(cx) {
            return None;
        }
        let hit = self.endpoint(position, Some(window), None, cx);
        if !hit.inside_text {
            return None;
        }
        let participant = hit.participant?.upgrade()?;
        let (start, end) =
            carets_for_multi_click(&participant.read(cx).runs.borrow(), position, click_count)?;
        let unit = self.unit_of(&participant, start, end, click_count, cx)?;
        self.anchor = Some(unit.start.clone());
        self.cursor = Some(unit.end.clone());
        self.drag_containment = None;
        self.did_hit_text = true;
        self.is_selecting = false;
        participant.update(cx, |state, cx| state.focus(window, cx));
        self.publish_snapshots(cx);
        Some(unit)
    }

    fn unit_of(
        &self,
        participant: &Entity<SelectableTextState>,
        start: Bounds<Pixels>,
        end: Bounds<Pixels>,
        click_count: usize,
        cx: &App,
    ) -> Option<SelectionUnit> {
        let registration = self
            .participants
            .borrow()
            .get(&participant.entity_id())?
            .registration
            .clone();
        let content_key_resolver = participant.read(cx).content_key_resolver.clone();
        let to_endpoint = |point: Point<Pixels>| {
            let content_point = point - registration.bounds.origin - registration.scroll_offset;
            SelectionEndpoint {
                participant: Some(participant.downgrade()),
                point: content_point,
                inside: true,
                inside_text: true,
                content_key: None,
                content_key_resolver: content_key_resolver
                    .clone()
                    .map(|resolver| (resolver, content_point)),
            }
        };
        Some(SelectionUnit {
            click_count,
            start: to_endpoint(start.origin),
            end: to_endpoint(end.origin),
            row_heights: (start.size.height, end.size.height),
        })
    }

    fn hold_unit(&mut self, unit: SelectionUnit, cx: &mut App) {
        self.unit = Some(unit);
        self.is_selecting = true;
        self.publish_snapshots(cx);
    }

    fn extend_unit(
        &mut self,
        unit: &SelectionUnit,
        position: Point<Pixels>,
        endpoint: SelectionEndpoint,
        cx: &App,
    ) {
        let (start, end) = {
            let participants = self.participants.borrow();
            (
                unit.start.resolve(&participants),
                unit.end.resolve(&participants),
            )
        };
        let (Some(start), Some(end)) = (start, end) else {
            self.did_hit_text |= endpoint.inside_text;
            self.cursor = Some(endpoint);
            return;
        };
        let (start_height, end_height) = unit.row_heights;
        let before =
            position.y < start.y || (position.y < start.y + start_height && position.x < start.x);
        let after = position.y >= end.y + end_height || (position.y >= end.y && position.x > end.x);
        if !before && !after {
            if self.anchor.is_some() {
                self.anchor = Some(unit.start.clone());
                self.cursor = Some(unit.end.clone());
                self.did_hit_text = true;
            }
            return;
        }
        let (edge, anchor) = if before {
            (SelectionEdge::Start, &unit.end)
        } else {
            (SelectionEdge::End, &unit.start)
        };
        let cursor = Self::unit_edge_at(&endpoint, position, unit.click_count, edge, cx);
        self.anchor = Some(anchor.clone());
        self.cursor = Some(cursor.unwrap_or(endpoint));
        self.did_hit_text = true;
    }

    fn unit_edge_at(
        endpoint: &SelectionEndpoint,
        position: Point<Pixels>,
        click_count: usize,
        edge: SelectionEdge,
        cx: &App,
    ) -> Option<SelectionEndpoint> {
        if !endpoint.inside {
            return None;
        }
        let participant = endpoint.participant.as_ref()?.upgrade()?;
        let runs = participant.read(cx).runs.borrow();
        let run = runs.iter().find(|run| run.bounds.contains(&position))?;
        if run.text.len() != run.layout.len() {
            return None;
        }
        let offset = run
            .layout
            .index_for_position(position)
            .unwrap_or_else(|closest| closest);
        let (start, end) = unit_carets(run, offset, click_count)?;
        let caret = match edge {
            SelectionEdge::Start => start,
            SelectionEdge::End => end,
        };
        Some(endpoint.moved(caret.origin - position))
    }

    fn begin_impl(
        &mut self,
        position: Point<Pixels>,
        extend: bool,
        already_prepared: bool,
        window: Option<&mut Window>,
        cx: &mut App,
    ) {
        GlobalState::init(cx);
        if GlobalState::is_text_selection_suppressed(cx) {
            self.pending_extension_anchor = None;
            return;
        }
        let previous_anchor = extend
            .then(|| {
                self.pending_extension_anchor
                    .take()
                    .or_else(|| self.anchor.clone())
            })
            .flatten()
            .filter(|anchor| anchor.resolve(&self.participants.borrow()).is_some());
        if !extend && !already_prepared {
            self.clear(cx);
        }
        let (endpoint, containment) = self.press_endpoint(position, window.as_deref(), cx);
        let focus_participant = endpoint
            .inside
            .then(|| endpoint.participant.clone())
            .flatten();
        let previous_anchor = previous_anchor
            .filter(|anchor| self.containment_of(anchor).as_ref() == Some(&containment));
        if self.unit.as_ref().is_some_and(|unit| {
            self.containment_of(&unit.start)
                .is_some_and(|unit_containment| unit_containment != containment)
        }) {
            self.unit = None;
        }
        let anchor = previous_anchor.unwrap_or_else(|| endpoint.clone());
        self.anchor = Some(anchor.clone());
        self.cursor = Some(endpoint.clone());
        self.drag_containment = Some(containment);
        self.did_hit_text = anchor.inside_text || endpoint.inside_text;
        self.is_selecting = true;
        if let Some(unit) = extend.then(|| self.unit.clone()).flatten() {
            self.extend_unit(&unit, position, endpoint, cx);
        }
        if let Some(participant) = focus_participant.and_then(|participant| participant.upgrade()) {
            if let Some(window) = window {
                participant.update(cx, |state, cx| state.focus(window, cx));
            }
        }
        self.publish_snapshots(cx);
    }

    fn update_impl(&mut self, position: Point<Pixels>, window: Option<&Window>, cx: &mut App) {
        if !self.is_selecting {
            return;
        }
        let containment = self.drag_containment.clone().or_else(|| {
            self.anchor
                .as_ref()
                .and_then(|anchor| self.containment_of(anchor))
        });
        let endpoint = self.endpoint(position, window, containment.as_ref(), cx);
        match self.unit.clone() {
            Some(unit) => self.extend_unit(&unit, position, endpoint, cx),
            None => {
                self.did_hit_text |= endpoint.inside_text;
                self.cursor = Some(endpoint);
            }
        }
        if window.is_none() {
            self.update_participant_auto_scroll(position, cx);
        }
        self.publish_snapshots(cx);
    }

    fn endpoint(
        &mut self,
        position: Point<Pixels>,
        window: Option<&Window>,
        within: Option<&Containment>,
        cx: &App,
    ) -> SelectionEndpoint {
        self.prune_dead_participants();
        let mut hit: Option<(ParticipantRegistration, f32)> = None;
        let mut predecessor: Option<ParticipantRegistration> = None;
        let mut first: Option<ParticipantRegistration> = None;

        for registration in self.participants.borrow().values() {
            if registration.registration.scope != self.active_scope
                || within.is_some_and(|within| registration.registration.containment != *within)
                || registration.participant.upgrade().is_none()
            {
                continue;
            }
            let participant_geometry = &registration.registration;
            let hovered = window.map_or_else(
                || participant_geometry.bounds.contains(&position),
                |window| participant_geometry.hitbox.is_hovered(window),
            );
            if hovered {
                let area = f32::from(participant_geometry.bounds.size.width)
                    * f32::from(participant_geometry.bounds.size.height);
                if hit.as_ref().is_none_or(|(best, best_area)| {
                    area < *best_area
                        || (area == *best_area && registration.document_order < best.document_order)
                }) {
                    hit = Some((registration.clone(), area));
                }
            }
            if participant_geometry.bounds.top() <= position.y
                && predecessor.as_ref().is_none_or(|best| {
                    participant_geometry.bounds.top() > best.registration.bounds.top()
                        || (participant_geometry.bounds.top() == best.registration.bounds.top()
                            && registration.document_order < best.document_order)
                })
            {
                predecessor = Some(registration.clone());
            }
            if first.as_ref().is_none_or(|best| {
                participant_geometry.bounds.top() < best.registration.bounds.top()
                    || (participant_geometry.bounds.top() == best.registration.bounds.top()
                        && registration.document_order < best.document_order)
            }) {
                first = Some(registration.clone());
            }
        }

        let selection = hit.map(|(participant, _)| (participant, true)).or_else(|| {
            predecessor
                .or(first)
                .map(|participant| (participant, false))
        });
        match selection {
            Some((participant, inside)) => {
                let registration = participant.registration;
                let participant = participant.participant;
                let point = position - registration.bounds.origin - registration.scroll_offset;
                let content_key_resolver = participant.upgrade().and_then(|participant| {
                    participant
                        .read(cx)
                        .content_key_resolver
                        .clone()
                        .map(|callback| (callback, point))
                });
                SelectionEndpoint {
                    point,
                    participant: Some(participant),
                    inside,
                    inside_text: inside
                        && registration
                            .text_bounds
                            .iter()
                            .any(|bounds| bounds.contains(&position)),
                    content_key: None,
                    content_key_resolver,
                }
            }
            None => SelectionEndpoint {
                participant: None,
                point: position,
                inside: false,
                inside_text: false,
                content_key: None,
                content_key_resolver: None,
            },
        }
    }

    fn publish_snapshots(&mut self, cx: &mut App) {
        self.prune_dead_participants();
        for (participant, snapshot) in self.changed_snapshots(cx) {
            self.draw_changed.get_mut().remove(&participant.entity_id());
            participant.update(cx, |state, cx| state.set_snapshot(snapshot, cx));
        }
    }

    fn participant_snapshot(&self, id: EntityId) -> Option<TextSelectionSnapshot> {
        let participants = self.participants.borrow();
        let registration = participants.get(&id)?;
        (registration.registration.scope == self.active_scope
            && self.participates(id, registration)
            && self.single_participant().is_none_or(|single| single == id))
        .then(|| self.snapshot())
        .flatten()
        .map(|mut snapshot| {
            snapshot.coverage = self.coverage_for(id);
            snapshot
        })
    }

    fn changed_snapshots(
        &self,
        cx: &App,
    ) -> Vec<(Entity<SelectableTextState>, Option<TextSelectionSnapshot>)> {
        self.participants
            .borrow()
            .iter()
            .filter_map(|(id, registration)| {
                let participant = registration.participant.upgrade()?;
                let snapshot = self.participant_snapshot(*id);
                (participant.read(cx).snapshot != snapshot).then_some((participant, snapshot))
            })
            .collect()
    }

    fn coverage_for(&self, id: EntityId) -> TextSelectionCoverage {
        let Some(anchor) = self.anchor.as_ref().and_then(SelectionEndpoint::entity_id) else {
            return TextSelectionCoverage::Bounded;
        };
        let Some(cursor) = self.cursor.as_ref().and_then(SelectionEndpoint::entity_id) else {
            return TextSelectionCoverage::Bounded;
        };
        if anchor == cursor {
            return TextSelectionCoverage::Bounded;
        }
        let anchor_order = self.participants.borrow()[&anchor].document_order;
        let cursor_order = self.participants.borrow()[&cursor].document_order;
        if id != anchor && id != cursor {
            TextSelectionCoverage::Full
        } else if (id == anchor) == (anchor_order < cursor_order) {
            TextSelectionCoverage::ToEnd
        } else {
            TextSelectionCoverage::FromStart
        }
    }

    fn single_participant(&self) -> Option<EntityId> {
        let anchor = self.anchor.as_ref()?.entity_id()?;
        let cursor = self.cursor.as_ref()?.entity_id()?;
        (anchor == cursor).then_some(anchor)
    }

    fn participates(&self, id: EntityId, registration: &ParticipantRegistration) -> bool {
        let Some(anchor) = self.anchor.as_ref().and_then(SelectionEndpoint::entity_id) else {
            return false;
        };
        let Some(cursor) = self.cursor.as_ref().and_then(SelectionEndpoint::entity_id) else {
            return false;
        };
        let Some(anchor_registration) = self.participants.borrow().get(&anchor).cloned() else {
            return false;
        };
        let Some(cursor_registration) = self.participants.borrow().get(&cursor).cloned() else {
            return false;
        };
        if registration.registration.containment != anchor_registration.registration.containment {
            return false;
        }
        let start = anchor_registration
            .document_order
            .min(cursor_registration.document_order);
        let end = anchor_registration
            .document_order
            .max(cursor_registration.document_order);
        (start..=end).contains(&registration.document_order) || id == anchor || id == cursor
    }

    fn update_auto_scroll(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selecting {
            return;
        }
        let Some((_, registration)) = self.anchor_registration() else {
            return;
        };
        if registration.self_scroll {
            self.auto_scroll.stop();
            self.update_participant_auto_scroll(position, cx);
            return;
        }
        const HIT_TEST_INSET: Pixels = px(1.);
        let Some(visible_bounds) = self.auto_scroll_viewport(&registration).filter(|bounds| {
            bounds.size.width >= HIT_TEST_INSET * 2. && bounds.size.height >= HIT_TEST_INSET * 2.
        }) else {
            self.stop_anchor_auto_scroll(cx);
            return;
        };
        let delta = AutoScroll::compute_delta(position.y, visible_bounds);
        let event_position = point(
            position.x.clamp(
                visible_bounds.left() + HIT_TEST_INSET,
                visible_bounds.right() - HIT_TEST_INSET,
            ),
            position.y.clamp(
                visible_bounds.top() + HIT_TEST_INSET,
                visible_bounds.bottom() - HIT_TEST_INSET,
            ),
        );
        self.auto_scroll.last_drag_position = Some(event_position);
        self.auto_scroll_stall = (None, 0);
        let window = window.window_handle();
        self.auto_scroll.set(delta, cx, move |delta, state, cx| {
            let Some(position) = state.auto_scroll.last_drag_position else {
                return;
            };
            const STALLED_TICKS: u8 = 3;
            let geometry = state
                .anchor_registration()
                .map(|(_, registration)| (registration.bounds, registration.scroll_offset));
            let (last, stalled) = &mut state.auto_scroll_stall;
            if *last == geometry {
                *stalled = stalled.saturating_add(1);
                if *stalled >= STALLED_TICKS {
                    return;
                }
            } else {
                *last = geometry;
                *stalled = 0;
            }
            let window = window;
            cx.defer(move |cx| {
                _ = window.update(cx, |_, window, cx| {
                    window.dispatch_event(
                        ScrollEvent {
                            position,
                            delta: ScrollDelta::Pixels(point(px(0.), -delta)),
                            ..Default::default()
                        }
                        .to_platform_input(),
                        cx,
                    );
                });
            });
        });
    }

    fn auto_scroll_viewport(&self, anchor: &TextSelectionRegistration) -> Option<Bounds<Pixels>> {
        const NO_EDGE: Pixels = px(1e7);
        let anchor_mask = anchor.hitbox.content_mask.bounds;
        let mut top = None::<Pixels>;
        let mut bottom = None::<Pixels>;
        for participant in self.participants.borrow().values() {
            let registration = &participant.registration;
            if registration.scope != self.active_scope
                || registration.containment != anchor.containment
            {
                continue;
            }
            let mask = registration.hitbox.content_mask.bounds;
            if registration.bounds.top() < mask.top() && mask.top() <= anchor_mask.top() {
                top = Some(top.map_or(mask.top(), |top| top.max(mask.top())));
            }
            if registration.bounds.bottom() > mask.bottom() && mask.bottom() >= anchor_mask.bottom()
            {
                bottom = Some(bottom.map_or(mask.bottom(), |bottom| bottom.min(mask.bottom())));
            }
        }
        if top.is_none() && bottom.is_none() {
            return None;
        }
        Some(Bounds::from_corners(
            point(anchor_mask.left(), top.unwrap_or(-NO_EDGE)),
            point(anchor_mask.right(), bottom.unwrap_or(NO_EDGE)),
        ))
    }

    fn update_participant_auto_scroll(&self, position: Point<Pixels>, cx: &mut App) {
        let Some((participant, registration)) = self.anchor_registration() else {
            return;
        };
        let visible_bounds = registration
            .bounds
            .intersect(&registration.hitbox.content_mask.bounds);
        let delta = if visible_bounds.size.width > px(0.) && visible_bounds.size.height > px(0.) {
            AutoScroll::compute_delta(position.y, visible_bounds)
        } else {
            None
        };
        participant.update(cx, |state, cx| state.set_auto_scroll(delta, cx));
    }

    fn stop_anchor_auto_scroll(&mut self, cx: &mut App) {
        self.auto_scroll.stop();
        let Some(participant) = self.anchor_participant() else {
            return;
        };
        participant.update(cx, |state, cx| state.set_auto_scroll(None, cx));
    }

    fn anchor_participant(&self) -> Option<Entity<SelectableTextState>> {
        self.anchor
            .as_ref()
            .filter(|anchor| anchor.inside)?
            .participant
            .as_ref()?
            .upgrade()
    }

    fn anchor_registration(
        &self,
    ) -> Option<(Entity<SelectableTextState>, Rc<TextSelectionRegistration>)> {
        let participant = self.anchor_participant()?;
        let registration = self
            .participants
            .borrow()
            .get(&participant.entity_id())?
            .clone();
        Some((participant, registration.registration))
    }

    fn containment_of(&self, endpoint: &SelectionEndpoint) -> Option<Containment> {
        let id = endpoint.entity_id()?;
        let participants = self.participants.borrow();
        Some(participants.get(&id)?.registration.containment.clone())
    }

    fn press_endpoint(
        &mut self,
        position: Point<Pixels>,
        window: Option<&Window>,
        cx: &App,
    ) -> (SelectionEndpoint, Containment) {
        let hit = self.endpoint(position, window, None, cx);
        if self.containment_regions.is_empty() {
            return (hit, None);
        }
        if hit.inside
            && let Some(containment) = self.containment_of(&hit)
        {
            return (hit, containment);
        }
        let containment = self.containment_at(position, window);
        let endpoint = self.endpoint(position, window, Some(&containment), cx);
        (endpoint, containment)
    }

    fn containment_at(&self, position: Point<Pixels>, window: Option<&Window>) -> Containment {
        if self.containment_regions.is_empty() {
            return None;
        }
        self.containment_regions
            .iter()
            .filter(|(_, region)| {
                region.hitbox.bounds.contains(&position)
                    && window.is_none_or(|window| region.hitbox.is_hovered_at(position, window))
            })
            .max_by_key(|(_, region)| (region.depth, region.drawn))
            .map(|(id, _)| id.clone())
    }

    fn prune_dead_participants(&mut self) {
        self.participants
            .get_mut()
            .retain(|_, registration| registration.participant.upgrade().is_some());
    }
}

#[derive(Default)]
struct SelectionStateRegistry(HashMap<gpui::WindowId, WeakEntity<WindowSelectionState>>);

impl Global for SelectionStateRegistry {}

#[derive(Default)]
struct PendingTextSelectionScopes(HashMap<gpui::WindowId, TextSelectionScopeId>);

impl Global for PendingTextSelectionScopes {}

type Containment = Option<GlobalElementId>;

struct ContainmentRegion {
    hitbox: Hitbox,
    depth: usize,
    drawn: u64,
}

#[derive(Clone)]
enum TextSelectionMark {
    Scope(TextSelectionScopeId),
    Containment(GlobalElementId),
}

#[derive(Default)]
struct TextSelectionScopeStacks(HashMap<gpui::WindowId, Vec<TextSelectionMark>>);

impl Global for TextSelectionScopeStacks {}

fn push_text_selection_mark(window_id: gpui::WindowId, mark: TextSelectionMark, cx: &mut App) {
    if !cx.has_global::<TextSelectionScopeStacks>() {
        cx.set_global(TextSelectionScopeStacks::default());
    }
    cx.global_mut::<TextSelectionScopeStacks>()
        .0
        .entry(window_id)
        .or_default()
        .push(mark);
}

fn pop_text_selection_mark(window_id: gpui::WindowId, cx: &mut App) {
    let stacks = &mut cx.global_mut::<TextSelectionScopeStacks>().0;
    let remove_stack = stacks.get_mut(&window_id).is_some_and(|stack| {
        stack.pop();
        stack.is_empty()
    });
    if remove_stack {
        stacks.remove(&window_id);
    }
}

fn current_text_selection_scope(
    window_id: gpui::WindowId,
    cx: &App,
) -> Option<TextSelectionScopeId> {
    cx.has_global::<TextSelectionScopeStacks>()
        .then(|| {
            cx.global::<TextSelectionScopeStacks>()
                .0
                .get(&window_id)
                .and_then(|stack| {
                    stack.iter().rev().find_map(|mark| match mark {
                        TextSelectionMark::Scope(scope) => Some(*scope),
                        TextSelectionMark::Containment(_) => None,
                    })
                })
        })
        .flatten()
}

fn text_selection_containment_depth(window_id: gpui::WindowId, cx: &App) -> usize {
    cx.try_global::<TextSelectionScopeStacks>()
        .and_then(|stacks| stacks.0.get(&window_id))
        .map_or(0, |stack| {
            stack
                .iter()
                .filter(|mark| matches!(mark, TextSelectionMark::Containment(_)))
                .count()
        })
}

fn current_text_selection_containment(
    window_id: gpui::WindowId,
    cx: &App,
) -> Option<GlobalElementId> {
    cx.has_global::<TextSelectionScopeStacks>()
        .then(|| {
            cx.global::<TextSelectionScopeStacks>()
                .0
                .get(&window_id)
                .and_then(|stack| {
                    stack.iter().rev().find_map(|mark| match mark {
                        TextSelectionMark::Containment(id) => Some(id.clone()),
                        TextSelectionMark::Scope(_) => None,
                    })
                })
        })
        .flatten()
}

fn with_text_selection_scope<T>(
    window_id: gpui::WindowId,
    scope: TextSelectionScopeId,
    cx: &mut App,
    callback: impl FnOnce(&mut App) -> T,
) -> T {
    with_text_selection_mark(window_id, TextSelectionMark::Scope(scope), cx, callback)
}

fn with_text_selection_mark<T>(
    window_id: gpui::WindowId,
    mark: TextSelectionMark,
    cx: &mut App,
    callback: impl FnOnce(&mut App) -> T,
) -> T {
    push_text_selection_mark(window_id, mark, cx);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(cx)));
    pop_text_selection_mark(window_id, cx);
    match result {
        Ok(result) => result,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

pub struct TextSelection;

impl TextSelection {
    pub fn is_selectable_at(position: Point<Pixels>, window: &Window, cx: &mut App) -> bool {
        live_text_selection_state(window, cx).is_some_and(|state| {
            state.update(cx, |state, cx| {
                !state.keeps_selection_at(position, window)
                    && state.endpoint(position, Some(window), None, cx).inside_text
            })
        })
    }

    pub fn selected_text(window: &mut Window, cx: &mut App) -> String {
        let Some(state) = live_text_selection_state(window, cx) else {
            return String::new();
        };
        let items = state.read(cx).copy_items(cx);
        resolve_copy_items(items, cx)
    }

    pub fn has_selection(window: &mut Window, cx: &mut App) -> bool {
        live_text_selection_state(window, cx).is_some_and(|state| state.read(cx).has_selection(cx))
    }

    pub fn clear(window: &mut Window, cx: &mut App) {
        if let Some(state) = live_text_selection_state(window, cx) {
            let handlers = state.update(cx, |state, cx| state.clear_state(cx));
            dispatch_clear_handlers(handlers, cx);
        }
    }

    pub fn clear_for_window(window_id: gpui::WindowId, cx: &mut App) {
        clear_window_text_selection(window_id, cx);
    }

    pub fn end(window: &mut Window, cx: &mut App) {
        if let Some(state) = live_text_selection_state(window, cx) {
            state.update(cx, |state, cx| state.end(cx));
        }
    }

    pub fn activate_scope(scope: TextSelectionScopeId, window: &mut Window, cx: &mut App) {
        let Some(state) = WindowSelectionState::existing(window, cx) else {
            if !cx.has_global::<PendingTextSelectionScopes>() {
                cx.set_global(PendingTextSelectionScopes::default());
            }
            cx.global_mut::<PendingTextSelectionScopes>()
                .0
                .insert(window.window_handle().window_id(), scope);
            return;
        };
        if state.read(cx).active_scope == scope {
            return;
        }
        let handlers = state.update(cx, |state, cx| state.set_active_scope_state(scope, cx));
        dispatch_clear_handlers(handlers, cx);
    }
}

pub struct TextSelectionLayer;

pub(crate) fn keep_text_selection(id: ElementId) -> impl IntoElement {
    KeepTextSelection { id }
}

struct KeepTextSelection {
    id: ElementId,
}

impl Element for KeepTextSelection {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.position = gpui::Position::Absolute;
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.size = gpui::size(gpui::relative(1.).into(), gpui::relative(1.).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        if let (Some(id), Some(state)) = (id, WindowSelectionState::existing(window, cx)) {
            state.update(cx, |state, _| {
                state.keep_regions.insert(id.clone(), hitbox);
            });
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

pub(crate) fn text_selection_scope(
    scope: TextSelectionScopeId,
    element: impl IntoElement,
) -> impl IntoElement {
    TextSelectionScopeMarker {
        scope,
        element: element.into_element(),
    }
}

pub(crate) fn contain_text_selection(id: ElementId, element: impl IntoElement) -> impl IntoElement {
    TextSelectionContainment {
        id,
        element: element.into_any_element(),
    }
}

struct TextSelectionContainment {
    id: ElementId,
    element: AnyElement,
}

impl Element for TextSelectionContainment {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = self.with_mark(id, window, cx, |element, window, cx| {
            element.request_layout(window, cx)
        });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let window_id = window.window_handle().window_id();
        let depth = text_selection_containment_depth(window_id, cx);
        self.with_mark(id, window, cx, |element, window, cx| {
            element.prepaint(window, cx)
        });
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        if let (Some(id), Some(state)) = (id, WindowSelectionState::existing(window, cx)) {
            state.update(cx, |state, _| {
                state.containment_draws += 1;
                let region = ContainmentRegion {
                    hitbox,
                    depth,
                    drawn: state.containment_draws,
                };
                state.containment_regions.insert(id.clone(), region);
            });
        }
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.with_mark(id, window, cx, |element, window, cx| {
            element.paint(window, cx)
        });
    }
}

impl TextSelectionContainment {
    fn with_mark<T>(
        &mut self,
        id: Option<&GlobalElementId>,
        window: &mut Window,
        cx: &mut App,
        callback: impl FnOnce(&mut AnyElement, &mut Window, &mut App) -> T,
    ) -> T {
        let id = id
            .expect("contain_text_selection has an element id")
            .clone();
        let window_id = window.window_handle().window_id();
        let element = &mut self.element;
        with_text_selection_mark(window_id, TextSelectionMark::Containment(id), cx, |cx| {
            callback(element, window, cx)
        })
    }
}

struct TextSelectionScopeMarker<E> {
    scope: TextSelectionScopeId,
    element: E,
}

impl<E: Element> Element for TextSelectionScopeMarker<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.element.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.element.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let window_id = window.window_handle().window_id();
        with_text_selection_scope(window_id, self.scope, cx, |cx| {
            self.element.request_layout(id, inspector_id, window, cx)
        })
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let window_id = window.window_handle().window_id();
        with_text_selection_scope(window_id, self.scope, cx, |cx| {
            self.element
                .prepaint(id, inspector_id, bounds, request_layout, window, cx)
        })
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let window_id = window.window_handle().window_id();
        with_text_selection_scope(window_id, self.scope, cx, |cx| {
            self.element.paint(
                id,
                inspector_id,
                bounds,
                request_layout,
                prepaint,
                window,
                cx,
            );
        });
    }
}

#[doc(hidden)]
pub struct TextSelectionLayerPrepaintState(Entity<WindowSelectionState>);

impl Element for TextSelectionLayer {
    type RequestLayoutState = ();
    type PrepaintState = TextSelectionLayerPrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some("window-text-selection".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (window.request_layout(Style::default(), [], cx), ())
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        GlobalState::init(cx);
        let state = retain_text_selection_state(global_id, window, cx);
        state.read(cx).layer_painted.set(true);
        TextSelectionLayerPrepaintState(state)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        state: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        paint_text_selection(&state.0, window, cx);
    }
}

fn retain_text_selection_state(
    global_id: Option<&GlobalElementId>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<WindowSelectionState> {
    let window_id = window.window_handle().window_id();
    let state = window.with_element_state::<Entity<WindowSelectionState>, _>(
        global_id.expect("TextSelection has a stable element id"),
        |retained, _| {
            let state = retained.unwrap_or_else(|| WindowSelectionState::acquire(window_id, cx));
            (state.clone(), state)
        },
    );
    let registered = cx.has_global::<SelectionStateRegistry>()
        && cx
            .global::<SelectionStateRegistry>()
            .0
            .get(&window_id)
            .is_some_and(|registered| registered.entity_id() == state.entity_id());
    if !registered {
        if !cx.has_global::<SelectionStateRegistry>() {
            cx.set_global(SelectionStateRegistry::default());
        }
        cx.global_mut::<SelectionStateRegistry>()
            .0
            .insert(window_id, state.downgrade());
    }
    state.update(cx, |state, cx| {
        if state.mouse_lifecycle.is_empty() {
            state.mouse_lifecycle = vec![
                cx.observe_window_bounds(window, |state, _, cx| state.end(cx)),
                cx.observe_window_activation(window, |state, window, cx| {
                    if !window.is_window_active() {
                        state.end(cx);
                    }
                }),
            ];
        }
    });
    state
}

fn schedule_selection_frame(
    state: &Entity<WindowSelectionState>,
    window: &mut Window,
    cx: &mut App,
) {
    if state.read(cx).schedule_finish_frame() {
        let state = state.downgrade();
        window.defer(cx, move |window, cx| {
            let Some(state) = state.upgrade() else {
                return;
            };
            let stale = state
                .read(cx)
                .stale_participants(state.read(cx).layer_painted.get());
            let mut handlers = if state.read(cx).endpoint_departed(&stale) {
                state.update(cx, |state, cx| state.clear_state(cx))
            } else {
                Vec::new()
            };
            let departed = state.read(cx).remove_stale_participants(stale);
            handlers.extend(clear_departed_participants(departed, cx));
            let refresh_order = state.read(cx).finish_registrations();
            let mut changes = state
                .read(cx)
                .changed_snapshots(cx)
                .into_iter()
                .map(|(participant, snapshot)| (participant.entity_id(), (participant, snapshot)))
                .collect::<HashMap<_, _>>();
            let drawn = std::mem::take(&mut *state.read(cx).draw_changed.borrow_mut());
            for (id, participant) in drawn {
                if let Some(participant) = participant.upgrade() {
                    changes.entry(id).or_insert_with(|| {
                        let snapshot = participant.read(cx).snapshot;
                        (participant, snapshot)
                    });
                }
            }
            for (_, (participant, snapshot)) in changes {
                participant.update(cx, |participant, cx| {
                    participant.set_snapshot_quietly(snapshot);
                    cx.emit(TextSelectionEvent::SelectionChanged(snapshot));
                });
            }
            dispatch_clear_handlers(handlers, cx);
            if refresh_order {
                window.refresh();
            }
            if state.read(cx).refresh_held_cursor.replace(false) && state.read(cx).is_selecting {
                state.update(cx, |state, cx| {
                    state.update_in_window(window.mouse_position(), window, cx);
                });
                WindowSelectionState::resolve_content_keys(&state, cx);
            }
        });
    }
}

fn press_is_in_viewport(position: Point<Pixels>, window: &Window) -> bool {
    Bounds::new(Point::default(), window.viewport_size()).contains(&position)
}

fn paint_text_selection(state: &Entity<WindowSelectionState>, window: &mut Window, cx: &mut App) {
    schedule_selection_frame(state, window, cx);

    let mouse_down_state = state.downgrade();
    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
        if event.button != MouseButton::Left {
            return;
        }
        if !press_is_in_viewport(event.position, window) {
            return;
        }
        let Some(state) = mouse_down_state.upgrade() else {
            return;
        };
        if state.read(cx).keeps_selection_at(event.position, window) {
            return;
        }
        if phase.capture() {
            GlobalState::init(cx);
            GlobalState::reset_text_selection_suppression(cx);
            let handlers = state.update(cx, |state, cx| {
                if state.mouse_down_prepared {
                    return Vec::new();
                }
                state.mouse_down_prepared = true;
                state.prepare_for_mouse_down(event.click_count == 1 && event.modifiers.shift, cx)
            });
            dispatch_clear_handlers(handlers, cx);

            let latch = state.downgrade();
            cx.defer(move |cx| {
                if let Some(state) = latch.upgrade() {
                    state.update(cx, |state, _| state.mouse_down_prepared = false);
                }
            });
        } else if event.click_count == 1 {
            if GlobalState::is_text_selection_suppressed(cx) {
                state.update(cx, |state, _| state.pending_extension_anchor = None);
                return;
            }
            state.update(cx, |state, cx| {
                if !state.is_selecting {
                    state.begin_in_window(event.position, event.modifiers.shift, window, cx)
                }
            });
            WindowSelectionState::resolve_content_keys(&state, cx);
        } else if event.click_count >= 2 {
            if GlobalState::is_text_selection_suppressed(cx) {
                return;
            }
            state.update(cx, |state, cx| {
                if let Some(unit) = state.select_at(event.position, event.click_count, window, cx) {
                    state.hold_unit(unit, cx);
                }
            });
            WindowSelectionState::resolve_content_keys(&state, cx);
        }
    });

    window.on_mouse_event(move |event: &TouchDragEvent, phase, _, cx| {
        if phase.capture() && event.phase == TouchPhase::Started {
            GlobalState::note_touch(cx);
        }
    });

    let mouse_move_state = state.downgrade();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase.capture() && event.pressed_button != Some(MouseButton::Left) {
            if let Some(state) = mouse_move_state.upgrade() {
                state.update(cx, |state, cx| state.end(cx));
            }
            return;
        }
        if phase.bubble()
            && event.pressed_button == Some(MouseButton::Left)
            && let Some(state) = mouse_move_state.upgrade()
            && state.read(cx).is_selecting
        {
            state.update(cx, |state, cx| {
                state.update_in_window(event.position, window, cx)
            });
            WindowSelectionState::resolve_content_keys(&state, cx);
        }
    });

    let mouse_exit_state = state.downgrade();
    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
        if phase.capture()
            && let Some(state) = mouse_exit_state.upgrade()
        {
            state.update(cx, |state, cx| state.end(cx));
        }
    });

    let mouse_up_state = state.downgrade();
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
        if phase.capture()
            && let Some(state) = mouse_up_state.upgrade()
        {
            state.update(cx, |state, cx| state.end(cx));
        }
    });

    let scroll_state = state.downgrade();
    window.on_mouse_event(move |_event: &ScrollEvent, phase, window, cx| {
        let Some(state) = scroll_state.upgrade() else {
            return;
        };
        if phase.capture() {
            return;
        }
        if phase.bubble() && state.read(cx).is_selecting {
            let position = window.mouse_position();
            state.update(cx, |state, cx| state.update_in_window(position, window, cx));
            WindowSelectionState::resolve_content_keys(&state, cx);
        }
    });
}

fn live_text_selection_state(
    window: &Window,
    cx: &mut App,
) -> Option<Entity<WindowSelectionState>> {
    WindowSelectionState::existing(window, cx)
}

pub(crate) fn clear_window_text_selection(window_id: gpui::WindowId, cx: &mut App) {
    if !cx.has_global::<SelectionStateRegistry>() {
        return;
    }
    let Some(state) = cx
        .global::<SelectionStateRegistry>()
        .0
        .get(&window_id)
        .and_then(WeakEntity::upgrade)
    else {
        return;
    };
    let handlers = state.update(cx, |state, cx| state.clear_state(cx));
    dispatch_clear_handlers(handlers, cx);
}
