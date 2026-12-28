use crate::base::input::InputModeKind;
use gpui::Corners;
use gpui::Half;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId,
};
use gpui::{
    Hitbox, HitboxBehavior, Hsla, IntoElement, LayoutId, MouseButton, MouseMoveEvent, MouseUpEvent,
    Path, Pixels, Point, Position, SharedString, Size, Style, TextAlign, TextRun, TextStyle,
    TouchDragEvent, TouchPhase, UnderlineStyle, Window, fill, point, px, relative, size,
};
use ropey::Rope;
use smallvec::SmallVec;
use std::{ops::Range, rc::Rc};

use crate::base::{
    Scrollbar, ScrollbarPlacement,
    input::{RopeExt as _, blink_cursor::CURSOR_WIDTH, display_map::LineLayout},
};

use super::{
    InputBaseState, PrepaintCaretGeometry,
    layout::{LastLayout, WhitespaceIndicators},
};

const BOTTOM_MARGIN_ROWS: usize = 3;
pub(super) const RIGHT_MARGIN: Pixels = px(10.);
#[derive(Clone, Copy, Debug, PartialEq)]
struct EditorScrollbarLayout {
    bounds: Bounds<Pixels>,
    scroll_size: Size<Pixels>,
    scroll_viewport_size: Size<Pixels>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct LongestLineKey {
    document_revision: u64,
    row: usize,
    len: usize,
    font: gpui::Font,
    text_size: Pixels,
    wrap_width: Option<Pixels>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct EditorScrollbarSnapshot {
    layout: EditorScrollbarLayout,
    cursor_scroll_offset: Point<Pixels>,
    scroll_height_f64: f64,
    scroll_y_f64: f64,
    soft_wrap: bool,
    line_height: Pixels,
    wrap_width: Option<Pixels>,
    placement: ScrollbarPlacement,
}

impl EditorScrollbarSnapshot {
    fn new<M: InputModeKind>(
        input_bounds: Bounds<Pixels>,
        last_layout: &LastLayout,
        scroll_size: Size<Pixels>,
        scroll_height_f64: f64,
        cursor_scroll_offset: Point<Pixels>,
        scroll_y_f64: f64,
        state: &InputBaseState<M>,
    ) -> Self {
        let paddings = state.paddings;
        let left = if state.scrollbar_placement.is_left() {
            -paddings.left
        } else {
            px(0.)
        };
        let bounds = Bounds::new(
            point(
                input_bounds.origin.x + left,
                input_bounds.origin.y - paddings.top,
            ),
            size(
                input_bounds.size.width - left + paddings.right,
                input_bounds.size.height + paddings.top + paddings.bottom,
            ),
        );
        let layout = EditorScrollbarLayout {
            bounds,
            scroll_size: size(
                scroll_size.width - left + paddings.right + RIGHT_MARGIN,
                scroll_size.height,
            ),
            scroll_viewport_size: size(bounds.size.width, input_bounds.size.height),
        };
        Self {
            layout,
            cursor_scroll_offset,
            scroll_height_f64,
            scroll_y_f64,
            soft_wrap: state.soft_wrap,
            line_height: last_layout.line_height,
            wrap_width: last_layout.wrap_width,
            placement: state.scrollbar_placement,
        }
    }
}

pub(super) struct EditorScrollbar<M: InputModeKind> {
    state: Entity<InputBaseState<M>>,
}

impl<M: InputModeKind> EditorScrollbar<M> {
    pub(super) fn new(state: Entity<InputBaseState<M>>) -> Self {
        Self { state }
    }
}

impl<M: InputModeKind> Element for EditorScrollbar<M> {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some("editor-scrollbar".into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.position = Position::Absolute;
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();

        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let state = self.state.read(cx);
        let snapshot = state.editor_scrollbar_snapshot.get()?;
        let scroll_handle = state.scroll_handle.clone();

        if scroll_handle.offset() != snapshot.cursor_scroll_offset {
            scroll_handle.set_offset(snapshot.cursor_scroll_offset);
        }

        let renderer = state.scrollbar_renderer.clone();
        let mut scrollbar = if let Some(renderer) = renderer {
            let padding_y_f64 = f64::from(f32::from(
                snapshot.layout.bounds.size.height - snapshot.layout.scroll_viewport_size.height,
            ));
            let presentation = super::EditorScrollbarContext {
                handle: scroll_handle,
                viewport: snapshot.layout.bounds,
                scroll_viewport: snapshot.layout.scroll_viewport_size,
                content: snapshot.layout.scroll_size,
                content_height_f64: snapshot.scroll_height_f64 + padding_y_f64,
                scroll_y_f64: snapshot.scroll_y_f64,
                axis: if snapshot.soft_wrap {
                    crate::base::ScrollbarAxis::Vertical
                } else {
                    crate::base::ScrollbarAxis::Both
                },
                placement: snapshot.placement,
            };
            renderer(presentation, window, cx)
        } else {
            if !snapshot.soft_wrap {
                Scrollbar::new(&scroll_handle)
            } else {
                Scrollbar::vertical(&scroll_handle)
            }
            .placement(snapshot.placement)
            .viewport_bounds(snapshot.layout.bounds)
            .scroll_viewport_size(snapshot.layout.scroll_viewport_size)
            .scroll_size(snapshot.layout.scroll_size)
            .into_any_element()
        };

        scrollbar.prepaint_as_root(
            snapshot.layout.bounds.origin,
            snapshot.layout.bounds.size.into(),
            window,
            cx,
        );
        Some(scrollbar)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(scrollbar) = prepaint.as_mut() {
            scrollbar.paint(window, cx);
        }
    }
}

pub(super) fn clamp_horizontal_scroll_offset(
    offset: Pixels,
    scroll_width: Pixels,
    input_width: Pixels,
    text_align: TextAlign,
) -> Pixels {
    let caret_clearance = if text_align == TextAlign::Left {
        px(0.)
    } else {
        -CURSOR_WIDTH
    };
    let min_offset = (input_width - scroll_width + caret_clearance).min(caret_clearance);
    offset.clamp(min_offset, px(0.))
}

pub(super) fn clamp_vertical_scroll_offset_f64(
    scroll_top: f64,
    scroll_height: f64,
    input_height: f64,
) -> f64 {
    scroll_top.clamp((input_height - scroll_height).min(0.0), 0.0)
}

use super::MASK_CHAR;

fn masked_display_offset(text: &Rope, original_offset: usize) -> usize {
    text.offset_to_char_index(original_offset) * MASK_CHAR.len_utf8()
}

fn ime_marked_display_range(
    text: &Rope,
    marked_range: Option<Range<usize>>,
    masked: bool,
) -> Option<Range<usize>> {
    let marked = marked_range?;
    if masked {
        Some(masked_display_offset(text, marked.start)..masked_display_offset(text, marked.end))
    } else {
        Some(marked)
    }
}

pub(super) fn viewport_visible_lines(viewport_height: Pixels, line_height: Pixels) -> usize {
    (viewport_height / line_height) as usize
}

pub(super) fn cursor_surrounding_padding(
    is_auto_grow: bool,
    override_lines: Option<usize>,
    visible_lines: usize,
    line_height: Pixels,
) -> Pixels {
    if is_auto_grow {
        return line_height;
    }
    let raw = match override_lines {
        Some(lines) => lines as f32 * line_height,
        None => {
            if visible_lines < BOTTOM_MARGIN_ROWS * 8 {
                line_height
            } else {
                BOTTOM_MARGIN_ROWS * line_height
            }
        }
    };
    let viewport_half = (visible_lines as f32 * line_height).half();
    raw.min(viewport_half)
}

pub(super) fn reveal_row_f64(
    offset: f64,
    row_top: f64,
    line_height: f64,
    viewport_height: f64,
    edge_padding: f64,
) -> f64 {
    let row_height = line_height.min(viewport_height);
    let bottom = edge_padding.max(row_height).min(viewport_height);
    let top = edge_padding.min(viewport_height - bottom);
    offset
        .clamp(top - row_top, viewport_height - bottom - row_top)
        .min(0.0)
}

fn ceil_to_device_pixel(height: Pixels, scale_factor: f32) -> Pixels {
    px((f32::from(height) * scale_factor).ceil() / scale_factor)
}

fn fit_content_height_f64(content_height: f64, viewport_height: f64, scale_factor: f32) -> f64 {
    let scale = f64::from(scale_factor);
    if (content_height * scale).round() <= (viewport_height * scale).round() {
        viewport_height
    } else {
        content_height
    }
}

pub(super) struct TextElement<M: InputModeKind> {
    pub(crate) state: Entity<InputBaseState<M>>,
    placeholder: SharedString,
}

impl<M: InputModeKind> TextElement<M> {
    pub(super) fn new(state: Entity<InputBaseState<M>>) -> Self {
        Self {
            state,
            placeholder: SharedString::default(),
        }
    }

    pub(super) fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    fn paint_mouse_listeners(&mut self, _hitbox: &Hitbox, window: &mut Window, _: &mut App) {
        window.on_mouse_event(move |event: &TouchDragEvent, phase, _, cx| {
            if phase.capture() && event.phase == TouchPhase::Started {
                crate::base::GlobalState::note_touch(cx);
            }
        });

        window.on_mouse_event({
            let state = self.state.clone();

            move |event: &MouseMoveEvent, phase, window, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    state.update(cx, |state, cx| {
                        state.on_drag_move(event, window, cx);
                    });
                } else if phase.capture() {
                    state.update(cx, |state, cx| state.cancel_mouse_gesture(cx));
                }
            }
        });
        window.on_mouse_event({
            let state = self.state.clone();
            move |_: &gpui::MouseExitEvent, phase, _, cx| {
                if phase.capture() {
                    state.update(cx, |state, cx| state.cancel_mouse_gesture(cx));
                }
            }
        });

        window.on_mouse_event({
            let state = self.state.clone();
            move |_: &MouseUpEvent, phase, _, cx| {
                if !phase.bubble() {
                    return;
                }

                state.update(cx, |state, _| {
                    state.auto_scroll.stop();
                    state.selecting = false;
                    state.column_select_start = None;
                });
            }
        });
    }

    fn resolve_vertical_scroll_f64(
        &self,
        bounds_size: Size<Pixels>,
        line_height: Pixels,
        window: &Window,
        cx: &App,
    ) -> (f64, bool, bool) {
        let state = self.state.read(cx);
        let initial_x = state.scroll_handle.offset().x;
        let initial_y_f64 = state.effective_scroll_y_f64();

        let resized = state.last_bounds.is_some_and(|old| old.size != bounds_size)
            || state
                .last_layout
                .as_ref()
                .is_some_and(|old| old.line_height != line_height);
        let reveal_on_resize = resized
            && state.deferred_scroll_offset.is_none()
            && state.deferred_scroll_y_f64.is_none()
            && state.focus_handle.is_focused(window)
            && state.prepaint_caret_geometry.is_some_and(|old| {
                if old.resize_reveal_owned {
                    return (old.scroll_y_f64 - initial_y_f64).abs() <= f64::EPSILON
                        && old.scroll_offset().x == initial_x;
                }
                let caret = old.cursor_bounds();
                let viewport = old.input_bounds();
                let top = caret.top();
                let left = caret.left() + initial_x - old.scroll_offset().x;
                top >= viewport.top()
                    && top + caret.size.height <= viewport.bottom()
                    && left >= viewport.left()
                    && left + caret.size.width <= viewport.right()
            });

        if state.is_single_line() {
            return (0.0, reveal_on_resize, false);
        }

        let line_height_f64 = f64::from(f32::from(line_height));
        let display_rows = state.display_map.display_row_count();
        let scroll_height_f64 = fit_content_height_f64(
            display_rows as f64 * line_height_f64,
            f64::from(f32::from(bounds_size.height)),
            window.scale_factor(),
        );
        let input_height_f64 = f64::from(f32::from(bounds_size.height));

        if let Some(deferred_y) = state.deferred_scroll_y_f64 {
            return (
                clamp_vertical_scroll_offset_f64(deferred_y, scroll_height_f64, input_height_f64),
                reveal_on_resize,
                false,
            );
        }
        if let Some(deferred) = state.deferred_scroll_offset {
            return (
                clamp_vertical_scroll_offset_f64(
                    f64::from(f32::from(deferred.y)),
                    scroll_height_f64,
                    input_height_f64,
                ),
                reveal_on_resize,
                false,
            );
        }

        let mut scroll_y = initial_y_f64;
        let mut resize_reveal_owned = false;

        let selection = *state.active_selection();
        let mut selected_range = selection;
        let mut cursor = selection.cursor_offset();
        if let Some(ime_marked_range) = &state.ime_marked_range {
            selected_range = (ime_marked_range.end..ime_marked_range.end).into();
            cursor = ime_marked_range.end;
        }
        let is_selected_all = selected_range.len() == state.text.len();
        let selection_changed = state.last_selected_range != Some(selected_range);
        let auto_scrolling = state.auto_scroll.is_active();
        if (selection_changed || reveal_on_resize) && !is_selected_all && !auto_scrolling {
            let display_row_for = |offset: usize| -> usize {
                if state.masked {
                    let row = state.text.offset_to_point(offset).row;
                    state.display_map.buffer_line_to_display_row(row)
                } else {
                    state
                        .display_map
                        .offset_to_display_row(offset, state.cursor_line_end_affinity)
                }
            };
            let top_bottom_margin = cursor_surrounding_padding(
                state.mode.is_auto_grow(),
                state.cursor_surrounding_lines,
                viewport_visible_lines(bounds_size.height, line_height),
                line_height,
            );
            let cursor_y_f64 = line_height_f64 * (display_row_for(cursor) as f64);
            scroll_y = reveal_row_f64(
                scroll_y,
                cursor_y_f64,
                line_height_f64,
                input_height_f64,
                f64::from(f32::from(top_bottom_margin)),
            );
            resize_reveal_owned = reveal_on_resize;

            if selection.reversed {
                let start_y_f64 = line_height_f64 * (display_row_for(selected_range.start) as f64);
                if scroll_y + start_y_f64 < 0.0 {
                    scroll_y = -start_y_f64;
                }
            } else {
                let end_y_f64 = line_height_f64 * (display_row_for(selected_range.end) as f64);
                if scroll_y + end_y_f64 <= 0.0 {
                    scroll_y = -end_y_f64;
                }
            }
        }

        (
            clamp_vertical_scroll_offset_f64(scroll_y, scroll_height_f64, input_height_f64),
            reveal_on_resize,
            resize_reveal_owned,
        )
    }

    fn layout_cursors(
        &self,
        last_layout: &LastLayout,
        bounds: &mut Bounds<Pixels>,
        scroll_size: Size<Pixels>,
        reveal_on_resize: bool,
        mut resize_reveal_owned: bool,
        cx: &mut App,
    ) -> (Vec<CursorRenderInfo>, Point<Pixels>, Option<usize>, bool) {
        let state = self.state.read(cx);

        let line_height = last_layout.line_height;
        let visible_range = &last_layout.visible_range;
        let lines = &last_layout.lines;

        let active_id = state.active_selection().id;
        let mut scroll_offset = state.scroll_handle.offset();
        let mut current_row = None;
        let mut cursor_infos: Vec<CursorRenderInfo> = Vec::with_capacity(state.selections.len());

        let visible_buffer_lines = &last_layout.visible_buffer_lines;
        let caret_for = |row: usize, offset: usize, affinity: bool| -> Point<Pixels> {
            let line_first_display_row = state.display_map.buffer_line_to_display_row(row);
            if let Some(vi) = visible_buffer_lines.iter().position(|&bl| bl == row) {
                let line = &lines[vi];
                let line_start = last_layout.visible_line_byte_offsets[vi];
                let local = offset.saturating_sub(line_start);
                if let Some(pos) = line.position_for_index(local, last_layout, affinity) {
                    let sub_row = if f32::from(line_height) > 0.0 {
                        (f32::from(pos.y) / f32::from(line_height)).round() as usize
                    } else {
                        0
                    };
                    return point(
                        pos.x,
                        last_layout.display_row_y(line_first_display_row + sub_row),
                    );
                }
            }
            if state.masked {
                return point(px(0.), last_layout.display_row_y(line_first_display_row));
            }
            point(
                px(0.),
                last_layout
                    .display_row_y(state.display_map.offset_to_display_row(offset, affinity)),
            )
        };

        let cursor_height = 0.85 * line_height;

        for selection in state.selections.iter() {
            let is_active = selection.id == active_id;

            let mut selected_range = *selection;
            let mut cursor = selection.cursor_offset();
            if is_active {
                if let Some(ime_marked_range) = &state.ime_marked_range {
                    selected_range = (ime_marked_range.end..ime_marked_range.end).into();
                    cursor = ime_marked_range.end;
                }
            }
            let is_selected_all = selected_range.len() == state.text.len();

            let cursor_row = state.text.offset_to_point(cursor).row;

            if !is_active
                && (cursor_row + 2 < visible_range.start || cursor_row > visible_range.end + 2)
            {
                continue;
            }

            if state.masked {
                selected_range.start = masked_display_offset(&state.text, selected_range.start);
                selected_range.end = masked_display_offset(&state.text, selected_range.end);
                cursor = masked_display_offset(&state.text, cursor);
            }

            let affinity = is_active && state.cursor_line_end_affinity;
            let cursor_pos = caret_for(cursor_row, cursor, affinity);

            if is_active {
                current_row = Some(cursor_row);

                let selection_changed = state.last_selected_range != Some(*selection);
                let auto_scrolling = state.auto_scroll.is_active();
                if (selection_changed || reveal_on_resize) && !is_selected_all {
                    if selection_changed {
                        let safety_margin = match last_layout.text_align {
                            TextAlign::Left => RIGHT_MARGIN,
                            TextAlign::Right => px(0.),
                            TextAlign::Center => CURSOR_WIDTH,
                        };
                        scroll_offset.x = if scroll_offset.x + cursor_pos.x
                            > (last_layout.text_width - safety_margin)
                        {
                            last_layout.text_width - safety_margin - cursor_pos.x
                        } else if scroll_offset.x + cursor_pos.x < px(0.) {
                            -cursor_pos.x
                        } else {
                            scroll_offset.x
                        };
                    }

                    if !auto_scrolling {
                        resize_reveal_owned = reveal_on_resize;
                    }
                    let sel_start_row = state.text.offset_to_point(selection.start).row;
                    let sel_end_row = state.text.offset_to_point(selection.end).row;
                    let cursor_start = caret_for(sel_start_row, selected_range.start, false);
                    let cursor_end = caret_for(sel_end_row, selected_range.end, false);
                    if selection.reversed {
                        if selection_changed && scroll_offset.x + cursor_start.x < px(0.) {
                            scroll_offset.x = -cursor_start.x;
                        }
                    } else if selection_changed && scroll_offset.x + cursor_end.x <= px(0.) {
                        scroll_offset.x = -cursor_end.x;
                    }
                }
            }

            let cursor_x = bounds.left() + cursor_pos.x + last_layout.text_origin_x;
            cursor_infos.push(CursorRenderInfo {
                bounds: Bounds::new(
                    point(
                        cursor_x,
                        bounds.top() + cursor_pos.y + ((line_height - cursor_height) / 2.),
                    ),
                    size(CURSOR_WIDTH, cursor_height),
                ),
                is_active,
            });
        }

        if let Some(deferred_scroll_offset) = state.deferred_scroll_offset {
            scroll_offset.x = deferred_scroll_offset.x;
        }
        scroll_offset.x = clamp_horizontal_scroll_offset(
            scroll_offset.x,
            scroll_size.width,
            bounds.size.width,
            last_layout.text_align,
        );
        for info in &mut cursor_infos {
            info.bounds.origin.x += scroll_offset.x;
            if last_layout.text_align == TextAlign::Right {
                info.bounds.origin.x = info.bounds.origin.x.min(bounds.right() - CURSOR_WIDTH);
            }
        }

        bounds.origin.x += scroll_offset.x;

        (
            cursor_infos,
            scroll_offset,
            current_row,
            resize_reveal_owned,
        )
    }

    pub(crate) fn layout_match_range(
        range: Range<usize>,
        last_layout: &LastLayout,
        bounds: &Bounds<Pixels>,
    ) -> Option<Path> {
        let corners = Self::layout_range_corners(&range, last_layout)?;
        let points = frame_outline_points(&corners);
        let origin = bounds.origin + point(last_layout.text_origin_x, px(0.));
        let mut builder = gpui::PathBuilder::fill();
        builder.move_to(origin + *points.first()?);
        for point in points.iter().skip(1) {
            builder.line_to(origin + *point);
        }
        builder.close();
        builder.build().ok()
    }

    fn layout_range_corners(
        range: &Range<usize>,
        last_layout: &LastLayout,
    ) -> Option<Vec<Corners<Point<Pixels>>>> {
        let range = range.start.max(last_layout.visible_range_offset.start)
            ..range.end.min(last_layout.visible_range_offset.end);
        if range.is_empty() {
            return None;
        }

        let mut y = last_layout.visible_top;
        let mut corners = Vec::new();
        for (&line_offset, line) in last_layout
            .visible_line_byte_offsets
            .iter()
            .zip(last_layout.lines.iter())
        {
            let mut offset = line_offset;
            for (row, shaped) in line.wrapped_lines.iter().enumerate() {
                let end = offset + shaped.len;
                let start_ix = range.start.max(offset);
                let end_ix = range.end.min(end);
                let is_last = row + 1 == line.wrapped_lines.len();
                let newline = is_last && range.start <= end && range.end > end;
                if start_ix < end_ix || newline {
                    let row_x = line.row_x(row, last_layout.content_width);
                    let left = row_x + shaped.x_for_index(start_ix.min(end) - offset);
                    let right = row_x
                        + if newline {
                            shaped.width + last_layout.space_width
                        } else {
                            shaped.x_for_index(end_ix - offset)
                        };
                    corners.push(Corners {
                        top_left: point(left, y),
                        top_right: point(right, y),
                        bottom_left: point(left, y + last_layout.line_height),
                        bottom_right: point(right, y + last_layout.line_height),
                    });
                }
                offset = end;
                y += last_layout.line_height;
            }
        }
        (!corners.is_empty()).then_some(corners)
    }

    fn layout_selections(
        &self,
        last_layout: &LastLayout,
        bounds: &mut Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<Path> {
        let state = self.state.read(cx);
        if !state.has_selection_focus(window, cx) {
            return vec![];
        }

        let active_id = state.active_selection().id;
        let mut paths = Vec::new();

        for selection in state.selections.iter() {
            let is_active = selection.id == active_id;
            let mut selected_range = *selection;

            if is_active {
                if let Some(ime_marked_range) = &state.ime_marked_range {
                    if !ime_marked_range.is_empty() {
                        selected_range = (ime_marked_range.end..ime_marked_range.end).into();
                    }
                }
            }
            if selected_range.is_empty() {
                continue;
            }

            if state.masked {
                selected_range.start = masked_display_offset(&state.text, selected_range.start);
                selected_range.end = masked_display_offset(&state.text, selected_range.end);
            }

            let (start_ix, end_ix) = if selected_range.start < selected_range.end {
                (selected_range.start, selected_range.end)
            } else {
                (selected_range.end, selected_range.start)
            };

            let range = start_ix.max(last_layout.visible_range_offset.start)
                ..end_ix.min(last_layout.visible_range_offset.end);

            if range.is_empty() {
                continue;
            }

            paths.extend(Self::layout_match_range(range, last_layout, bounds));
        }

        paths
    }

    fn calculate_visible_range(
        &self,
        state: &InputBaseState<M>,
        line_height: Pixels,
        input_height: Pixels,
        scroll_top_f64: f64,
    ) -> (Range<usize>, Vec<usize>, usize, Pixels, Range<usize>) {
        let extra_rows = 1;
        if state.is_single_line() {
            return (0..1, vec![0], 0, px(0.), 0..1);
        }

        let display_count = state.display_map.display_row_count();
        let buffer_line_count = state.display_map.buffer_line_count();
        if display_count == 0 || buffer_line_count == 0 {
            return (0..0, Vec::new(), 0, px(0.), 0..0);
        }

        let viewport_top = (-scroll_top_f64).max(0.0);
        let viewport_bottom = viewport_top + f64::from(f32::from(input_height));
        let line_height_f64 = f64::from(f32::from(line_height));
        let first_display =
            ((viewport_top / line_height_f64).floor() as usize).min(display_count - 1);
        let last_display =
            ((viewport_bottom / line_height_f64).ceil() as usize).min(display_count - 1);

        let start_line = state.display_map.display_row_to_buffer_line(first_display);
        let end_line = state.display_map.display_row_to_buffer_line(last_display);

        let anchor_display_row = state.display_map.buffer_line_to_display_row(start_line);
        let visible_top =
            px(((anchor_display_row as f64) * line_height_f64 + scroll_top_f64) as f32);

        let visible_range = start_line..(end_line + 1 + extra_rows).min(buffer_line_count);

        let mut visible_buffer_lines = Vec::with_capacity(visible_range.len());
        for ix in visible_range.clone() {
            if state.display_map.visible_wrap_row_count_for_buffer_line(ix) > 0 {
                visible_buffer_lines.push(ix);
            }
        }

        (
            visible_range,
            visible_buffer_lines,
            anchor_display_row,
            visible_top,
            first_display..last_display + 1,
        )
    }

    fn text_columns(state: &InputBaseState<M>, _width: Pixels, cx: &App) -> (Pixels, Pixels) {
        let mut text_origin_x = px(0.);
        let mut reserved_width = px(0.);
        if state.scrollbar_placement.is_left() {
            let clearance = (Scrollbar::vertical(&state.scroll_handle).full_width(cx)
                - state.paddings.left)
                .max(RIGHT_MARGIN);
            if text_origin_x < clearance {
                reserved_width += clearance - text_origin_x;
                text_origin_x = clearance;
            }
        }
        (text_origin_x, reserved_width)
    }

    fn wrap_width(state: &InputBaseState<M>, text_width: Pixels) -> Option<Pixels> {
        (state.is_multi_line() && state.soft_wrap).then(|| text_width - RIGHT_MARGIN)
    }

    fn layout_whitespace_indicators(
        state: &InputBaseState<M>,
        text_size: Pixels,
        style: &TextStyle,
        window: &mut Window,
        _cx: &App,
    ) -> Option<WhitespaceIndicators> {
        if !state.show_whitespaces {
            return None;
        }

        let invisible_color = state
            .style
            .invisible
            .unwrap_or(state.style.muted_foreground);

        let space_font_size = text_size.half();
        let tab_font_size = text_size;

        let space_text = SharedString::new_static("•");
        let space = window.text_system().shape_line(
            space_text.clone(),
            space_font_size,
            &[TextRun {
                len: space_text.len(),
                font: style.font(),
                color: invisible_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );

        let tab_text = SharedString::new_static("→");
        let tab = window.text_system().shape_line(
            tab_text.clone(),
            tab_font_size,
            &[TextRun {
                len: tab_text.len(),
                font: style.font(),
                color: invisible_color,
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );

        Some(WhitespaceIndicators { space, tab })
    }

    fn request_reveal(
        &self,
        input_bounds: Bounds<Pixels>,
        cursor_infos: &[CursorRenderInfo],
        _cursor_scroll_offset: Point<Pixels>,
        line_height: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) {
        const REVEAL_MARGIN: Pixels = px(8.);
        const REVEAL_MAX_HEIGHT: Pixels = px(120.);

        let focused = self.state.read(cx).focus_handle.is_focused(window);
        let viewport = window.fully_visible_bounds();
        let reveal = self.state.update(cx, |state, _| {
            let target = focused.then_some(viewport);
            let changed = state.revealed_viewport != target;
            state.revealed_viewport = target;
            focused && changed
        });
        if !reveal || input_bounds.size.height <= px(0.) {
            return;
        }

        let (top, height) = if !self.state.read(cx).is_multi_line() {
            (input_bounds.top(), input_bounds.size.height)
        } else if let Some(caret) = cursor_infos.iter().find(|info| info.is_active) {
            let top = caret
                .bounds
                .top()
                .clamp(input_bounds.top(), input_bounds.bottom());
            (top, line_height.min(input_bounds.bottom() - top))
        } else {
            (
                input_bounds.top(),
                input_bounds.size.height.min(REVEAL_MAX_HEIGHT),
            )
        };
        let request = Bounds::new(
            point(input_bounds.left(), top),
            size(input_bounds.size.width, height),
        );
        window.request_autoscroll(request.dilate(REVEAL_MARGIN));
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_lines(
        state: &InputBaseState<M>,
        display_text: &Rope,
        last_layout: &LastLayout,
        shaped_display_rows: Range<usize>,
        font_size: Pixels,
        runs: &[TextRun],
        bg_segments: &[(Range<usize>, Hsla)],
        whitespace_indicators: Option<WhitespaceIndicators>,
        window: &mut Window,
    ) -> Vec<LineLayout> {
        let is_single_line = state.is_single_line();

        if is_single_line {
            let text: SharedString = display_text.to_string().into();
            let aligned_runs = align_runs_to_char_boundaries(&text, runs);
            let line_runs = aligned_runs.as_deref().unwrap_or(runs);
            let shaped_line = window
                .text_system()
                .shape_line(text, font_size, line_runs, None);

            let line_layout = LineLayout::new()
                .lines(smallvec::smallvec![shaped_line])
                .with_background(has_background(line_runs))
                .with_whitespaces(whitespace_indicators);
            return vec![line_layout];
        }

        if state.text.len() == 0 {
            let placeholder_text = display_text.to_string();
            let mut placeholder_lines = SmallVec::new();
            let mut line_has_background = false;

            for (line, line_runs) in placeholder_line_runs(&placeholder_text, runs) {
                let shaped_line = window.text_system().shape_line(
                    line.to_string().into(),
                    font_size,
                    &line_runs,
                    None,
                );
                line_has_background |= has_background(&line_runs);
                placeholder_lines.push(shaped_line);
            }

            let line_layout = LineLayout::new()
                .lines(placeholder_lines)
                .with_background(line_has_background)
                .with_whitespaces(whitespace_indicators);
            return vec![line_layout];
        }

        use crate::base::input::display_map::InputLine;

        let mut lines = Vec::with_capacity(last_layout.visible_buffer_lines.len());
        let mut run_offset = 0;
        for (vi, &buffer_line) in last_layout.visible_buffer_lines.iter().enumerate() {
            let line_text: String = display_text.slice_line(buffer_line).into();
            let line_item = state
                .display_map
                .line(buffer_line)
                .expect("line should exists in wrapper");

            debug_assert_eq!(line_item.len(), line_text.len());

            let mut wrapped_lines: SmallVec<[InputLine; 1]> = SmallVec::with_capacity(1);
            let mut line_has_background = false;
            let first_display_row = state
                .display_map
                .buffer_line_to_display_row_range(buffer_line)
                .map(|rows| rows.start);
            let mut shape = |range: &Range<usize>, window: &mut Window| {
                let line_runs = runs_for_range(runs, run_offset, range);
                let line_runs = if bg_segments.is_empty() {
                    line_runs
                } else {
                    split_runs_by_bg_segments(
                        last_layout.visible_line_byte_offsets[vi] + (range.start),
                        &line_runs,
                        bg_segments,
                    )
                };

                let sub_line: SharedString = line_text[range.clone()].to_string().into();
                let line_runs =
                    align_runs_to_char_boundaries(&sub_line, &line_runs).unwrap_or(line_runs);
                let shaped_line = window
                    .text_system()
                    .shape_line(sub_line, font_size, &line_runs, None);

                line_has_background |= has_background(&line_runs);
                shaped_line
            };
            for (row, range) in line_item.wrapped_lines.iter().enumerate() {
                let near_viewport = row == 0
                    || first_display_row
                        .is_none_or(|first| shaped_display_rows.contains(&(first + row)));
                if !near_viewport {
                    wrapped_lines.push(InputLine::unshaped(range.len()));
                    continue;
                }
                wrapped_lines.push(InputLine::from(shape(range, window)));
            }

            let wrap_indent = if line_item.indent > 0 && wrapped_lines.len() > 1 {
                let indent_byte_len = line_text
                    .char_indices()
                    .nth(line_item.indent as usize)
                    .map(|(ix, _)| ix)
                    .unwrap_or(line_text.len());
                let last_char = line_text[..indent_byte_len]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(ix, _)| ix);
                wrapped_lines[0]
                    .x_range_for_chars(last_char..indent_byte_len)
                    .1
            } else {
                px(0.)
            };

            let line_layout = LineLayout::new()
                .inline_lines(wrapped_lines)
                .wrap_indent(wrap_indent)
                .with_background(line_has_background)
                .with_whitespaces(whitespace_indicators.clone());
            lines.push(line_layout);

            run_offset += line_text.len() + 1;
        }

        lines
    }
}

#[derive(Clone, Debug)]
struct CursorRenderInfo {
    bounds: Bounds<Pixels>,
    is_active: bool,
}

pub(super) struct PrepaintState {
    last_layout: LastLayout,
    scroll_size: Size<Pixels>,
    cursor_infos: Vec<CursorRenderInfo>,
    #[allow(dead_code)]
    cursor_scroll_offset: Point<Pixels>,
    selection_paths: Vec<Path>,
    hitbox: Hitbox,
    bounds: Bounds<Pixels>,
}

impl PrepaintState {
    fn cursor_infos_with_scroll(&self) -> Vec<CursorRenderInfo> {
        self.cursor_infos.clone()
    }
}

fn snap_caret_to_device_pixels(bounds: Bounds<Pixels>, scale_factor: f32) -> Bounds<Pixels> {
    let x = (bounds.origin.x * scale_factor).round() / scale_factor;
    let width = (bounds.size.width * scale_factor).round().max(px(1.)) / scale_factor;
    Bounds::new(point(x, bounds.origin.y), size(width, bounds.size.height))
}

fn frame_outline_points(corners: &[Corners<Point<Pixels>>]) -> Vec<Point<Pixels>> {
    let rects = corners
        .iter()
        .map(|corners| (corners.top_left, corners.bottom_right))
        .collect::<Vec<_>>();
    let mut points = Vec::with_capacity(rects.len() * 4);
    let first = rects[0];
    let last = rects[rects.len() - 1];
    points.push(first.0);
    points.push(point(first.1.x, first.0.y));
    for pair in rects.windows(2) {
        let current = pair[0];
        let next = pair[1];
        points.push(current.1);
        points.push(point(next.1.x, current.1.y));
        points.push(point(next.1.x, next.1.y));
    }
    if points.last() != Some(&last.1) {
        points.push(last.1);
    }
    points.push(point(last.0.x, last.1.y));
    for pair in rects.windows(2).rev() {
        let current = pair[1];
        let next = pair[0];
        points.push(point(current.0.x, current.0.y));
        points.push(point(next.0.x, current.0.y));
        points.push(point(next.0.x, next.0.y));
    }
    if points.last() != points.first() {
        points.push(points[0]);
    }
    points
}

impl<M: InputModeKind> Element for TextElement<M> {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        if self.state.read(cx).mode.is_auto_grow() {
            let style = window.text_style();
            let font = style.font();
            let text_size = style.font_size.to_pixels(window.rem_size());
            self.state.update(cx, |state, cx| {
                let rows = state.display_map.wrap_row_count();
                state.display_map.set_font(font, text_size, cx);
                if state.display_map.wrap_row_count() != rows {
                    state.mode.update_auto_grow(&state.display_map);
                }
            });
        }

        let state = self.state.read(cx);
        let line_height = window.line_height();

        let mut style = Style::default();
        style.size.width = relative(1.).into();
        if state.is_multi_line() {
            style.flex_grow = 1.0;
            style.size.height = relative(1.).into();
            let rows = state.mode.max_rows().min(state.mode.rows());
            style.min_size.height =
                ceil_to_device_pixel(rows * line_height, window.scale_factor()).into();
        } else {
            style.size.height = line_height.into();
        };

        if !(state.mode.is_auto_grow() && state.soft_wrap) {
            return (window.request_layout(style, [], cx), ());
        }
        let field = self.state.clone();
        let scale_factor = window.scale_factor();
        let layout_id = window.request_measured_layout(
            style,
            move |known_dimensions, available_space, _, cx| {
                let width = known_dimensions.width.or(match available_space.width {
                    AvailableSpace::Definite(width) => Some(width),
                    _ => None,
                });
                let rows = field.update(cx, |state, cx| {
                    if let Some(width) = width {
                        state.display_map.ensure_text_prepared(&state.text, cx);
                        let (_, reserved) = Self::text_columns(state, width, cx);
                        let wrap_width = Self::wrap_width(state, width - reserved);
                        state.display_map.on_layout_changed(wrap_width, cx);
                        state.mode.update_auto_grow(&state.display_map);
                    }
                    state.mode.max_rows().min(state.mode.rows())
                });
                size(
                    width.unwrap_or_default(),
                    ceil_to_device_pixel(rows * line_height, scale_factor),
                )
            },
        );
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let style = window.text_style();
        let font = style.font();
        let text_size = style.font_size.to_pixels(window.rem_size());
        let space_width = {
            let font_id = window.text_system().resolve_font(&font);
            window.text_system().layout_width(font_id, text_size, ' ')
        };

        self.state.update(cx, |state, cx| {
            state.display_map.set_font(font, text_size, cx);
            state.display_map.ensure_text_prepared(&state.text, cx);
        });

        let state = self.state.read(cx);
        let text = state.text.clone();
        let is_empty = text.len() == 0;
        let placeholder = self.placeholder.clone();

        let text_style = window.text_style();
        let disabled = state.disabled;
        let dim = |color: Hsla| if disabled { color.opacity(0.5) } else { color };
        let fg = dim(text_style.color);
        let (display_text, text_color) = if is_empty {
            (
                &Rope::from(placeholder.as_str()),
                dim(state.style.muted_foreground),
            )
        } else if state.masked {
            (
                &Rope::from(MASK_CHAR.to_string().repeat(text.chars().count())),
                fg,
            )
        } else {
            (&text, fg)
        };

        let (text_origin_x, reserved_width) = Self::text_columns(&state, bounds.size.width, cx);
        let text_width = bounds.size.width - reserved_width;

        let mut bounds = bounds;
        let wrap_width = Self::wrap_width(&state, text_width);

        let wrapping_indent = state.wrapping_indent;
        let wrap_width_changed = state
            .last_layout
            .as_ref()
            .map(|l| l.wrap_width != wrap_width)
            .unwrap_or(true);

        let wrapping_indent_changed = state
            .last_layout
            .as_ref()
            .map(|l| l.wrapping_indent != wrapping_indent)
            .unwrap_or(true);

        if wrap_width_changed || wrapping_indent_changed {
            self.state.update(cx, |state, cx| {
                state.display_map.on_layout_changed(wrap_width, cx);
                state.display_map.set_wrapping_indent(wrapping_indent, cx);
            });
        }

        let line_height = window.line_height();
        let (resolved_scroll_y_f64, reveal_on_resize, resize_reveal_owned) =
            self.resolve_vertical_scroll_f64(bounds.size, line_height, window, cx);
        let state = self.state.read(cx);

        let (
            visible_range,
            visible_buffer_lines,
            anchor_display_row,
            visible_top,
            visible_display_rows,
        ) = self.calculate_visible_range(
            &state,
            line_height,
            bounds.size.height,
            resolved_scroll_y_f64,
        );
        let visible_start_offset = state.text.line_start_offset(visible_range.start);
        let visible_end_offset = state
            .text
            .line_end_offset(visible_range.end.saturating_sub(1));

        let state = self.state.read(cx);

        let visible_line_byte_offsets: Vec<usize> = visible_buffer_lines
            .iter()
            .map(|&bl| state.text.line_start_offset(bl))
            .collect();

        let (visible_line_byte_offsets, visible_range_offset) = if state.masked {
            let offsets = visible_line_byte_offsets
                .iter()
                .map(|&o| masked_display_offset(&text, o))
                .collect();
            let range_offset = masked_display_offset(&text, visible_start_offset)
                ..masked_display_offset(&text, visible_end_offset);
            (offsets, range_offset)
        } else {
            (
                visible_line_byte_offsets,
                visible_start_offset..visible_end_offset,
            )
        };

        let mut last_layout = LastLayout {
            visible_range,
            visible_buffer_lines,
            visible_line_byte_offsets,
            visible_top,
            anchor_display_row,
            visible_range_offset,
            line_height,
            wrap_width,
            wrapping_indent,
            text_origin_x,
            text_width,
            space_width,
            lines: Rc::new(vec![]),
            cursor_bounds: None,
            text_align: state.text_align,
            content_width: bounds.size.width,
        };

        let run = TextRun {
            len: display_text.len(),
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let marked_run = TextRun {
            len: 0,
            font: style.font(),
            color: text_color,
            background_color: None,
            underline: Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(text_color),
                wavy: false,
            }),
            strikethrough: None,
        };

        let ime_marked_range = ime_marked_display_range(
            &text,
            state.ime_marked_range.as_ref().map(|m| m.start..m.end),
            state.masked,
        );

        let runs = split_run_for_ime_underline(
            run,
            0..display_text.len(),
            ime_marked_range,
            marked_run.underline,
        )
        .into_vec();

        let whitespace_indicators =
            Self::layout_whitespace_indicators(&state, text_size, &text_style, window, cx);

        let margin = visible_display_rows.len();
        let shaped_display_rows = visible_display_rows.start.saturating_sub(margin)
            ..visible_display_rows.end.saturating_add(margin);
        let mut lines = Self::layout_lines(
            &state,
            &display_text,
            &last_layout,
            shaped_display_rows.clone(),
            text_size,
            &runs,
            &[],
            whitespace_indicators.clone(),
            window,
        );
        for line in &mut lines {
            line.align = if state.is_single_line() {
                state.text_align
            } else {
                line.start_align()
            };
        }

        let mut longest_line_width = wrap_width.unwrap_or(px(0.));
        if state.is_single_line() || !state.soft_wrap {
            let widest_laid_out_line = if is_empty {
                px(0.)
            } else {
                lines
                    .iter()
                    .map(|line| line.longest_width)
                    .max()
                    .unwrap_or(px(0.))
            };

            let longest_row = state.display_map.longest_row();
            let longest_line = state.text.slice_line(longest_row);
            let key = LongestLineKey {
                document_revision: state.document_revision,
                row: longest_row,
                len: longest_line.len(),
                font: style.font(),
                text_size,
                wrap_width,
            };
            let cached = state
                .longest_line_width
                .take()
                .filter(|(cached_key, _)| *cached_key == key);
            longest_line_width = match cached {
                Some((_, width)) => width.max(widest_laid_out_line),
                None => {
                    let longest_line: SharedString = longest_line.to_string().into();
                    let shaped = window.text_system().shape_line(
                        longest_line.clone(),
                        text_size,
                        &[TextRun {
                            len: longest_line.len(),
                            font: key.font.clone(),
                            color: gpui::black(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        }],
                        wrap_width,
                    );
                    shaped.width.max(widest_laid_out_line)
                }
            };
            state
                .longest_line_width
                .set(Some((key, longest_line_width)));
        }
        last_layout.lines = Rc::new(lines);

        let display_rows = state.display_map.display_row_count();
        let scroll_height_f64 = fit_content_height_f64(
            display_rows as f64 * f64::from(f32::from(line_height)),
            f64::from(f32::from(bounds.size.height)),
            window.scale_factor(),
        );
        let final_scroll_y_f64 = if state.is_single_line() {
            0.0
        } else {
            clamp_vertical_scroll_offset_f64(
                resolved_scroll_y_f64,
                scroll_height_f64,
                f64::from(f32::from(bounds.size.height)),
            )
        };
        let mut scroll_size = size(
            if longest_line_width + reserved_width + RIGHT_MARGIN > bounds.size.width {
                longest_line_width + reserved_width + RIGHT_MARGIN
            } else {
                longest_line_width
            },
            px(scroll_height_f64 as f32),
        );

        if last_layout.text_align == TextAlign::Right || last_layout.text_align == TextAlign::Center
        {
            scroll_size.width = longest_line_width + reserved_width;
        }

        let input_bounds = bounds;

        let (cursor_infos, mut cursor_scroll_offset, _current_row, resize_reveal_owned) = self
            .layout_cursors(
                &last_layout,
                &mut bounds,
                scroll_size,
                reveal_on_resize,
                resize_reveal_owned,
                cx,
            );
        cursor_scroll_offset.y = px(final_scroll_y_f64 as f32);
        last_layout.cursor_bounds = cursor_infos
            .iter()
            .find(|info| info.is_active)
            .map(|info| info.bounds);

        let caret_geometry = last_layout.cursor_bounds.map(|cursor_bounds| {
            let mut scroll_offset = point(cursor_scroll_offset.x, px(0.));
            scroll_offset.x = clamp_horizontal_scroll_offset(
                scroll_offset.x,
                scroll_size.width,
                input_bounds.size.width,
                last_layout.text_align,
            );
            let mut geometry =
                PrepaintCaretGeometry::new(cursor_bounds, line_height, input_bounds, scroll_offset);
            geometry.scroll_y_f64 = final_scroll_y_f64;
            geometry.resize_reveal_owned = resize_reveal_owned;
            geometry
        });
        self.state.update(cx, |state, _| {
            state.prepaint_caret_geometry = caret_geometry;
        });

        let selection_paths = self.layout_selections(&last_layout, &mut bounds, window, cx);
        let state = self.state.read(cx);
        state
            .editor_scrollbar_snapshot
            .set(Some(EditorScrollbarSnapshot::new(
                input_bounds,
                &last_layout,
                scroll_size,
                scroll_height_f64,
                cursor_scroll_offset,
                final_scroll_y_f64,
                state,
            )));
        let hitbox = window.insert_hitbox(input_bounds, HitboxBehavior::Normal);
        self.request_reveal(
            input_bounds,
            &cursor_infos,
            cursor_scroll_offset,
            line_height,
            window,
            cx,
        );

        let (focused, selected_range) = {
            let state = self.state.read(cx);
            (
                state.focus_handle.is_focused(window),
                *state.active_selection(),
            )
        };
        self.state.update(cx, |state, cx| {
            let origin = state.last_bounds.map(|last| last.origin);
            let moved = origin != Some(bounds.origin);
            let same_place = |a: Point<Pixels>, b: Point<Pixels>| {
                (a.x - b.x).abs() < px(0.01) && (a.y - b.y).abs() < px(0.01)
            };
            let geometry_changed = (focused && moved)
                || state.last_bounds.map(|last| last.size) != Some(bounds.size)
                || state.input_bounds.size != input_bounds.size
                || origin.is_none_or(|origin| {
                    !same_place(
                        state.input_bounds.origin - origin,
                        input_bounds.origin - bounds.origin,
                    )
                })
                || state.scroll_size != scroll_size
                || state.last_layout.as_ref().is_none_or(|layout| {
                    let caret_moved = origin.is_none_or(|origin| {
                        match (layout.cursor_bounds, last_layout.cursor_bounds) {
                            (Some(last), Some(caret)) => {
                                last.size != caret.size
                                    || !same_place(
                                        last.origin - origin,
                                        caret.origin - bounds.origin,
                                    )
                            }
                            (last, caret) => last.is_some() != caret.is_some(),
                        }
                    });
                    caret_moved || layout.line_height != last_layout.line_height
                });
            state.last_layout = Some(last_layout.clone());
            state.last_bounds = Some(bounds);
            state.last_cursor = Some(state.cursor());
            state.set_input_bounds(input_bounds, cx);
            state.last_selected_range = Some(selected_range);
            state.scroll_size = scroll_size;
            state.scroll_height_f64 = scroll_height_f64;
            state.update_scroll_offset_parts(cursor_scroll_offset.x, final_scroll_y_f64, cx);
            state.deferred_scroll_offset = None;
            state.deferred_scroll_y_f64 = None;

            if geometry_changed {
                cx.notify();
            }
        });

        PrepaintState {
            hitbox,
            bounds,
            last_layout,
            scroll_size,
            cursor_infos,
            cursor_scroll_offset,
            selection_paths,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _input_bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus_handle, show_cursor, style) = {
            let state = self.state.read(cx);
            (
                state.focus_handle.clone(),
                state.show_cursor(window, cx),
                state.style.clone(),
            )
        };
        let focused = focus_handle.is_focused(window);
        let bounds = prepaint.bounds;
        let text_align = prepaint.last_layout.text_align;

        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.state.clone()),
            cx,
        );
        if focused {
            let anchor = (bounds.origin, prepaint.last_layout.cursor_bounds);
            let moved = self.state.update(cx, |state, _| {
                state.ime_anchor.replace(anchor) != Some(anchor)
            });
            if moved {
                window.invalidate_character_coordinates();
            }
        } else if self.state.read(cx).ime_anchor.is_some() {
            self.state.update(cx, |state, _| state.ime_anchor = None);
        }

        let line_height = window.line_height();
        let origin = bounds.origin;
        let scroll_offset = if text_align == TextAlign::Right {
            (prepaint.scroll_size.width - prepaint.bounds.size.width).max(px(0.))
        } else if text_align == TextAlign::Center {
            (prepaint.scroll_size.width - prepaint.bounds.size.width)
                .half()
                .max(px(0.))
        } else {
            px(0.)
        };

        window.with_content_mask(None, |window| {
            for (line, (top, _)) in prepaint
                .last_layout
                .lines
                .iter()
                .zip(prepaint.last_layout.row_extents())
            {
                let p = point(
                    origin.x + prepaint.last_layout.text_origin_x + scroll_offset,
                    origin.y + top,
                );

                line.paint_background(
                    p,
                    line_height,
                    prepaint.last_layout.content_width,
                    window,
                    cx,
                );
            }

            if window.is_window_active() {
                for path in prepaint.selection_paths.drain(..) {
                    window.paint_path(path, style.selection);
                }
            }

            for (line, (top, _)) in prepaint
                .last_layout
                .lines
                .iter()
                .zip(prepaint.last_layout.row_extents())
            {
                let p = point(
                    origin.x + prepaint.last_layout.text_origin_x + scroll_offset,
                    origin.y + top,
                );

                line.paint(
                    p,
                    line_height,
                    prepaint.last_layout.content_width,
                    window,
                    cx,
                );
            }

            if focused && show_cursor {
                for cursor_info in prepaint.cursor_infos_with_scroll() {
                    window.paint_quad(fill(
                        snap_caret_to_device_pixels(cursor_info.bounds, window.scale_factor()),
                        style.caret,
                    ));
                }
            }
        });

        self.paint_mouse_listeners(&prepaint.hitbox, window, cx);
    }
}

fn placeholder_line_runs<'a>(
    display_text: &'a str,
    runs: &[TextRun],
) -> Vec<(&'a str, Vec<TextRun>)> {
    let mut result = Vec::new();
    let mut line_offset = 0;

    for line in display_text.split('\n') {
        let line_runs = runs_for_range(runs, line_offset, &(0..line.len()));
        debug_assert_eq!(
            line_runs.iter().map(|run| run.len).sum::<usize>(),
            line.len()
        );
        result.push((line, line_runs));
        line_offset += line.len() + 1;
    }

    result
}

pub(super) fn runs_for_range(
    runs: &[TextRun],
    line_offset: usize,
    range: &Range<usize>,
) -> Vec<TextRun> {
    let mut result = vec![];
    let range = (line_offset + range.start)..(line_offset + range.end);
    let mut cursor = 0;

    for run in runs {
        let run_start = cursor;
        let run_end = cursor + run.len;

        if run_end <= range.start {
            cursor = run_end;
            continue;
        }

        if run_start >= range.end {
            break;
        }

        let start = range.start.max(run_start) - run_start;
        let end = range.end.min(run_end) - run_start;
        let len = end - start;

        if len > 0 {
            result.push(TextRun { len, ..run.clone() });
        }

        cursor = run_end;
    }

    result
}

pub(super) fn align_runs_to_char_boundaries(text: &str, runs: &[TextRun]) -> Option<Vec<TextRun>> {
    let mut end = 0;
    let aligned = runs.iter().all(|run| {
        end += run.len;
        end <= text.len() && text.is_char_boundary(end)
    });
    if aligned {
        return None;
    }

    let mut result = Vec::with_capacity(runs.len());
    let mut cursor = 0;
    let mut raw_end = 0;
    for run in runs {
        raw_end = (raw_end + run.len).min(text.len());
        let mut end = raw_end;
        while !text.is_char_boundary(end) {
            end += 1;
        }
        if end > cursor {
            result.push(TextRun {
                len: end - cursor,
                ..run.clone()
            });
            cursor = end;
        }
    }

    Some(result)
}

fn split_run_for_ime_underline(
    run: TextRun,
    run_range: Range<usize>,
    marked_range: Option<Range<usize>>,
    marked_underline: Option<UnderlineStyle>,
) -> SmallVec<[TextRun; 3]> {
    if run.len == 0 {
        return SmallVec::new();
    }

    let Some(marked) = marked_range else {
        return [run].into_iter().collect();
    };

    let intersection_start = run_range.start.max(marked.start);
    let intersection_end = run_range.end.min(marked.end);
    if intersection_start >= intersection_end {
        return [run].into_iter().collect();
    }

    [
        TextRun {
            len: intersection_start - run_range.start,
            ..run.clone()
        },
        TextRun {
            len: intersection_end - intersection_start,
            underline: marked_underline,
            ..run.clone()
        },
        TextRun {
            len: run_range.end - intersection_end,
            ..run
        },
    ]
    .into_iter()
    .filter(|run| run.len > 0)
    .collect()
}

fn has_background(runs: &[TextRun]) -> bool {
    runs.iter().any(|run| run.background_color.is_some())
}

fn split_runs_by_bg_segments(
    start_offset: usize,
    runs: &[TextRun],
    bg_segments: &[(Range<usize>, Hsla)],
) -> Vec<TextRun> {
    let mut result = vec![];

    let mut cursor = start_offset;
    for run in runs {
        let mut run_start = cursor;
        let run_end = cursor + run.len;

        for (bg_range, bg_color) in bg_segments {
            if run_end <= bg_range.start || run_start >= bg_range.end {
                continue;
            }

            if run_start < bg_range.start {
                result.push(TextRun {
                    len: bg_range.start - run_start,
                    ..run.clone()
                });
            }

            let overlap_start = run_start.max(bg_range.start);
            let overlap_end = run_end.min(bg_range.end);
            let text_color = if bg_color.l >= 0.5 {
                gpui::black()
            } else {
                gpui::white()
            };

            let run_len = overlap_end.saturating_sub(overlap_start);
            if run_len > 0 {
                result.push(TextRun {
                    len: run_len,
                    color: text_color,
                    ..run.clone()
                });

                cursor = bg_range.end;
                run_start = cursor;
            }
        }

        if run_end > cursor {
            result.push(TextRun {
                len: run_end - cursor,
                ..run.clone()
            });
        }

        cursor = run_end;
    }

    result
}
