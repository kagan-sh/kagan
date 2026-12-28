use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    sync::{Arc, Mutex},
};
use unicode_segmentation::UnicodeSegmentation as _;

use gpui::{
    AbsoluteLength, AnyElement, App, AvailableSpace, Bounds, DefiniteLength, Element, ElementId,
    GlobalElementId, Hsla, ImageSource, InspectorElementId, InteractiveElement as _, IntoElement,
    LayoutId, LineFragment as WrapLineFragment, ObjectFit, ParentElement as _, PathBuilder, Pixels,
    Refineable as _, RenderOnce, ShapedLine, SharedString, Size, StyleRefinement, Styled,
    StyledImage as _, TextAlign, TextRun, TextStyle, WhiteSpace, Window, canvas, div, img, point,
    prelude::FluentBuilder as _, px, relative, size,
};

use super::node::VerticalAlign;
use super::state::ParagraphRows;
use crate::base::text::text_view::{LinkClickHandlerFn, linked_image};

use super::{
    inline::{
        Inline, InlineHighlight, InlineState, aligned_row_left, code_insets, text_runs,
        text_size_ranges,
    },
    node::LinkMark,
};

const IMAGE_LEN: usize = 1;
pub(super) const INLINE_CODE_PADDING: f32 = 4.;

pub(super) struct InlineFlow {
    id: ElementId,
    items: Vec<InlineFlowItem>,
    link_click_handler: Option<Arc<LinkClickHandlerFn>>,
}

pub(super) enum InlineFlowItem {
    Text {
        state: Arc<Mutex<InlineState>>,
        text: SharedString,
        links: Arc<[(Range<usize>, LinkMark)]>,
        highlights: Arc<[(Range<usize>, InlineHighlight)]>,
    },
    Image {
        source: ImageSource,
        link: Option<LinkMark>,
        title: String,
        alt: SharedString,
        width: Option<DefiniteLength>,
        height: Option<DefiniteLength>,
        vertical_align: VerticalAlign,
    },
}

pub(crate) struct InlineFlowLayoutState {
    typography: InlineFlowTypography,
    frame_state: Rc<RefCell<InlineFlowFrameState>>,
    current: Rc<RefCell<Option<Rc<InlineFlowLayout>>>>,
}

#[derive(Default)]
struct InlineFlowFrameState {
    fragment_states: Vec<Arc<Mutex<InlineState>>>,
    key: Option<FlowLayoutKey>,
    layouts: Vec<Rc<InlineFlowLayout>>,
}

const LAYOUTS_PER_FLOW: usize = 6;

impl InlineFlowFrameState {
    fn fragment_state(&mut self, fragment_ix: usize) -> Arc<Mutex<InlineState>> {
        if self.fragment_states.len() <= fragment_ix {
            self.fragment_states
                .resize_with(fragment_ix + 1, Default::default);
        }
        self.fragment_states[fragment_ix].clone()
    }

    fn set_key(&mut self, key: FlowLayoutKey) {
        if !self
            .key
            .as_ref()
            .is_some_and(|current| current.matches(&key))
        {
            self.layouts.clear();
        }
        self.key = Some(key);
    }

    fn layout_at(&mut self, wrap_width: Option<Pixels>) -> Option<Rc<InlineFlowLayout>> {
        let ix = self
            .layouts
            .iter()
            .position(|layout| layout.wrap_width == wrap_width)?;
        self.layouts[ix..].rotate_left(1);
        self.layouts.last().cloned()
    }

    fn push_layout(&mut self, layout: Rc<InlineFlowLayout>) {
        if self.layouts.len() >= LAYOUTS_PER_FLOW {
            self.layouts.remove(0);
        }
        self.layouts.push(layout);
    }
}

struct FlowLayoutKey {
    items: Vec<MeasureItem>,
    image_sizes: Vec<Option<Size<Pixels>>>,
    typography: InlineFlowTypography,
}

impl FlowLayoutKey {
    fn matches(&self, other: &Self) -> bool {
        self.items.len() == other.items.len()
            && self
                .items
                .iter()
                .zip(&other.items)
                .all(|(item, other)| item.same_layout_input(other))
            && self.image_sizes == other.image_sizes
            && self.typography == other.typography
    }
}

#[derive(Clone, PartialEq)]
struct InlineFlowTypography {
    text_style: TextStyle,
    rem_size: Pixels,
    line_height: Pixels,
    scale_factor: f32,
}

#[derive(Default)]
struct InlineFlowLayout {
    fragments: Vec<PositionedFragment>,
    lines: Vec<(usize, Pixels)>,
    size: Size<Pixels>,
    wrap_width: Option<Pixels>,
}

enum PositionedFragment {
    Text {
        item_ix: usize,
        origin: gpui::Point<Pixels>,
        size: Size<Pixels>,
        source_range: Range<usize>,
        font_size: Pixels,
        text: SharedString,
        links: Vec<(Range<usize>, LinkMark)>,
        highlights: Vec<(Range<usize>, InlineHighlight)>,
        selection_bounds: Bounds<Pixels>,
        code_background: Option<CodeBox>,
    },
    Image {
        item_ix: usize,
        origin: gpui::Point<Pixels>,
        size: Size<Pixels>,
    },
}

fn paragraph_rows(fragments: &[PositionedFragment], bounds: Bounds<Pixels>) -> ParagraphRows {
    let rows = fragments.iter().filter_map(|fragment| match fragment {
        PositionedFragment::Text {
            selection_bounds, ..
        } => Some(*selection_bounds),
        PositionedFragment::Image { .. } => None,
    });
    let mut first: Option<Bounds<Pixels>> = None;
    let mut last: Option<Bounds<Pixels>> = None;
    for row in rows {
        if first.is_none_or(|first| row.top() < first.top()) {
            first = Some(row);
        }
        if last.is_none_or(|last| row.bottom() > last.bottom()) {
            last = Some(row);
        }
    }
    let (Some(first), Some(last)) = (first, last) else {
        return ParagraphRows::single(bounds);
    };
    ParagraphRows {
        bounds: Bounds::from_corners(
            point(bounds.left(), bounds.top() + first.top()),
            point(bounds.right(), bounds.top() + last.bottom()),
        ),
        first_row_height: first.size.height,
        last_row_height: last.size.height,
    }
}

enum MeasureItem {
    Text {
        text: SharedString,
        links: Arc<[(Range<usize>, LinkMark)]>,
        highlights: Arc<[(Range<usize>, InlineHighlight)]>,
    },
    Image {
        source: ImageSource,
        alt: SharedString,
        width: Option<DefiniteLength>,
        height: Option<DefiniteLength>,
        vertical_align: VerticalAlign,
    },
}

struct LineFragmentLayout {
    item_ix: usize,
    kind: LineFragmentKind,
    size: Size<Pixels>,
    source_range: Range<usize>,
    baseline: Pixels,
}

enum LineFragmentKind {
    Text {
        font_size: Pixels,
        text: SharedString,
        links: Vec<(Range<usize>, LinkMark)>,
        highlights: Vec<(Range<usize>, InlineHighlight)>,
        code_background: Option<CodeBox>,
    },
    Image,
}

#[derive(Clone, Debug)]
struct CodeBox {
    bounds: Bounds<Pixels>,
    style: Arc<StyleRefinement>,
}

impl CodeBox {
    fn offset(self, by: gpui::Point<Pixels>) -> Self {
        Self {
            bounds: Bounds::new(by + self.bounds.origin, self.bounds.size),
            ..self
        }
    }
}

pub(super) struct FlowPaintItem {
    element: AnyElement,
    background: Option<CodeBox>,
}

impl InlineFlow {
    pub(super) fn new(
        id: impl Into<ElementId>,
        items: Vec<InlineFlowItem>,
        link_click_handler: Option<Arc<LinkClickHandlerFn>>,
    ) -> Self {
        Self {
            id: id.into(),
            items,
            link_click_handler,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn image_element(
        ix: usize,
        source: &ImageSource,
        link: &Option<LinkMark>,
        _title: &str,
        alt: &SharedString,
        text_style: &TextStyle,
        rem_size: Pixels,
        size: Size<Pixels>,
        link_click_handler: Option<Arc<LinkClickHandlerFn>>,
    ) -> AnyElement {
        let alt = alt.clone();
        let text_style = text_style.clone();
        img(source.clone())
            .id(ix)
            .object_fit(ObjectFit::Contain)
            .max_w(relative(1.))
            .w(size.width)
            .h(size.height)
            .with_fallback(move || broken_image(alt.clone(), &text_style, rem_size))
            .when_some(link.clone(), |this, link| {
                linked_image(this, link.url, link_click_handler)
            })
            .into_any_element()
    }
}

impl Element for InlineFlow {
    type RequestLayoutState = InlineFlowLayoutState;
    type PrepaintState = Vec<FlowPaintItem>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let frame_state = window.with_optional_element_state(id, |state, _| {
            let state: Rc<RefCell<InlineFlowFrameState>> = state.flatten().unwrap_or_default();
            (state.clone(), Some(state))
        });
        let measure_items = self.items.iter().map(MeasureItem::from).collect::<Vec<_>>();
        let typography = InlineFlowTypography {
            text_style: window.text_style(),
            rem_size: window.rem_size(),
            line_height: window.line_height(),
            scale_factor: window.scale_factor(),
        };
        let image_sizes = measure_items
            .iter()
            .enumerate()
            .map(|(ix, item)| match item {
                MeasureItem::Image {
                    source,
                    alt,
                    width,
                    height,
                    ..
                } => Some(measure_image_size(
                    ix,
                    source,
                    alt,
                    *width,
                    *height,
                    &typography.text_style,
                    typography.line_height,
                    typography.rem_size,
                    window,
                    cx,
                )),
                MeasureItem::Text { .. } => None,
            })
            .collect::<Vec<_>>();
        frame_state.borrow_mut().set_key(FlowLayoutKey {
            items: measure_items,
            image_sizes,
            typography: typography.clone(),
        });
        let layout_state = InlineFlowLayoutState {
            typography: typography.clone(),
            frame_state: frame_state.clone(),
            current: Rc::default(),
        };
        let current = layout_state.current.clone();

        let layout_id = window.request_measured_layout(Default::default(), {
            move |known_dimensions, available_space, window, cx| {
                let wrap_width = if typography.text_style.white_space == WhiteSpace::Normal {
                    known_dimensions.width.or(match available_space.width {
                        AvailableSpace::Definite(width) => Some(width),
                        _ => None,
                    })
                } else {
                    None
                };
                let mut state = frame_state.borrow_mut();
                if let Some(layout) = state.layout_at(wrap_width) {
                    let size = layout.size;
                    *current.borrow_mut() = Some(layout);
                    return size;
                }
                let state = &mut *state;
                let key = state.key.as_ref().expect("set by request_layout");
                let layout = window.with_rem_size(Some(typography.rem_size), |window| {
                    window.with_text_style(
                        Some(typography.text_style.subtract(&Default::default())),
                        |window| {
                            layout_measured_flow(
                                &key.items,
                                &key.image_sizes,
                                &typography.text_style,
                                wrap_width,
                                window,
                                cx,
                            )
                        },
                    )
                });
                let size = layout.size;
                let layout = Rc::new(layout);
                *current.borrow_mut() = Some(layout.clone());
                state.push_layout(layout);
                size
            }
        });

        (layout_id, layout_state)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let frame_state = request_layout.frame_state.clone();
        let Some(layout) = request_layout.current.borrow().clone() else {
            return Vec::new();
        };
        let typography = request_layout.typography.clone();
        let text_style = &typography.text_style;
        let mut elements = Vec::with_capacity(layout.fragments.len());
        let align = text_style.text_align;
        let line_left =
            |width: Pixels| aligned_row_left(align, bounds.size.width, width).max(Pixels::ZERO);
        let fragment_lefts = match align {
            TextAlign::Left => Vec::new(),
            _ => layout
                .lines
                .iter()
                .flat_map(|(count, width)| std::iter::repeat_n(line_left(*width), *count))
                .collect(),
        };

        let paragraph_rows = paragraph_rows(&layout.fragments, bounds);
        let mut text_fragment_count = 0;
        for (fragment_ix, fragment) in layout.fragments.iter().enumerate() {
            let flow_origin = bounds.origin
                + point(
                    fragment_lefts.get(fragment_ix).copied().unwrap_or_default(),
                    px(0.),
                );
            match fragment {
                PositionedFragment::Text {
                    item_ix,
                    origin,
                    size: fragment_size,
                    source_range,
                    font_size,
                    text,
                    links,
                    highlights,
                    selection_bounds,
                    code_background,
                } => {
                    let InlineFlowItem::Text {
                        state: source_state,
                        ..
                    } = &self.items[*item_ix]
                    else {
                        continue;
                    };
                    let (origin, fragment_size, font_size) = (*origin, *fragment_size, *font_size);
                    let state = frame_state.borrow_mut().fragment_state(text_fragment_count);
                    text_fragment_count += 1;
                    if let Ok(mut state) = state.lock() {
                        state.set_text(text.clone());
                    }

                    let insets = code_insets(highlights, font_size, window.rem_size());
                    let background = code_background
                        .as_ref()
                        .map(|code| code.clone().offset(flow_origin));
                    let mut fragment_style = text_style.clone();
                    fragment_style.font_size = font_size.into();
                    fragment_style.line_height =
                        (fragment_size.height - insets.top - insets.bottom).into();
                    fragment_style.white_space = WhiteSpace::Nowrap;
                    fragment_style.text_align = TextAlign::Left;
                    let element = Inline::new(
                        state,
                        links.clone(),
                        highlights.clone(),
                        self.link_click_handler.clone(),
                    )
                    .selection_source(source_state.clone(), source_range.clone())
                    .text_style(fragment_style.clone());
                    let mut element = element
                        .selection_bounds(Bounds::new(
                            point(bounds.left(), bounds.top() + selection_bounds.top()),
                            size(bounds.size.width, selection_bounds.size.height),
                        ))
                        .paragraph_rows(paragraph_rows)
                        .paint_origin(flow_origin + origin + point(insets.left, insets.top))
                        .into_any_element();
                    window.with_rem_size(Some(typography.rem_size), |window| {
                        window.with_text_style(
                            Some(fragment_style.subtract(&Default::default())),
                            |window| {
                                element.prepaint_as_root(
                                    flow_origin + origin + point(insets.left, insets.top),
                                    size(
                                        AvailableSpace::Definite(
                                            fragment_size.width - insets.left - insets.right,
                                        ),
                                        AvailableSpace::Definite(
                                            fragment_size.height - insets.top - insets.bottom,
                                        ),
                                    ),
                                    window,
                                    cx,
                                );
                            },
                        );
                    });
                    elements.push(FlowPaintItem {
                        element,
                        background,
                    });
                }
                PositionedFragment::Image {
                    item_ix,
                    origin,
                    size: fragment_size,
                } => {
                    let InlineFlowItem::Image {
                        source,
                        link,
                        title,
                        alt,
                        ..
                    } = &self.items[*item_ix]
                    else {
                        continue;
                    };
                    let (origin, fragment_size) = (*origin, *fragment_size);
                    let mut element = Self::image_element(
                        elements.len(),
                        source,
                        link,
                        title.as_str(),
                        alt,
                        text_style,
                        window.rem_size(),
                        fragment_size,
                        self.link_click_handler.clone(),
                    );
                    element.prepaint_as_root(
                        flow_origin + origin,
                        size(
                            AvailableSpace::Definite(fragment_size.width),
                            AvailableSpace::Definite(fragment_size.height),
                        ),
                        window,
                        cx,
                    );
                    elements.push(FlowPaintItem {
                        element,
                        background: None,
                    });
                }
            }
        }

        frame_state
            .borrow_mut()
            .fragment_states
            .truncate(text_fragment_count);

        elements
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let view = crate::base::GlobalState::global(cx).text_view_state();
        let preserve_selection = view
            .as_ref()
            .is_some_and(|view| view.read(cx).preserve_inline_selection);
        for item in &self.items {
            if !preserve_selection
                && let InlineFlowItem::Text { state, .. } = item
                && let Ok(mut state) = state.lock()
            {
                state.selection = None;
            }
        }
        let radius = crate::base::Theme::global(cx).tokens.radius.sm;
        for FlowPaintItem {
            element,
            background,
        } in prepaint
        {
            if let Some(code) = background {
                let mut style = gpui::Style::default();
                style.corner_radii = gpui::Corners {
                    top_left: radius.into(),
                    top_right: radius.into(),
                    bottom_left: radius.into(),
                    bottom_right: radius.into(),
                };
                style.refine(&code.style);
                style.paint(code.bounds, window, cx, |_, _| {});
            }
            element.paint(window, cx);
        }
    }
}

impl From<&InlineFlowItem> for MeasureItem {
    fn from(item: &InlineFlowItem) -> Self {
        match item {
            InlineFlowItem::Text {
                state: _,
                text,
                links,
                highlights,
                ..
            } => MeasureItem::Text {
                text: text.clone(),
                links: links.clone(),
                highlights: highlights.clone(),
            },
            InlineFlowItem::Image {
                source,
                alt,
                width,
                height,
                vertical_align,
                ..
            } => MeasureItem::Image {
                source: source.clone(),
                alt: alt.clone(),
                width: *width,
                height: *height,
                vertical_align: *vertical_align,
            },
        }
    }
}

impl MeasureItem {
    fn len(&self) -> usize {
        match self {
            MeasureItem::Text { text, .. } => text.len(),
            MeasureItem::Image { .. } => IMAGE_LEN,
        }
    }

    fn same_layout_input(&self, other: &Self) -> bool {
        match (self, other) {
            (
                MeasureItem::Text {
                    text,
                    links,
                    highlights,
                },
                MeasureItem::Text {
                    text: other_text,
                    links: other_links,
                    highlights: other_highlights,
                },
            ) => {
                (std::ptr::eq::<str>(&**text, &**other_text) || text == other_text)
                    && (Arc::ptr_eq(links, other_links) || links == other_links)
                    && (Arc::ptr_eq(highlights, other_highlights) || highlights == other_highlights)
            }
            (
                MeasureItem::Image {
                    alt,
                    width,
                    height,
                    vertical_align,
                    ..
                },
                MeasureItem::Image {
                    alt: other_alt,
                    width: other_width,
                    height: other_height,
                    vertical_align: other_vertical_align,
                    ..
                },
            ) => {
                alt == other_alt
                    && width == other_width
                    && height == other_height
                    && vertical_align == other_vertical_align
            }
            _ => false,
        }
    }
}

pub(super) fn intrinsic_width(
    items: &[InlineFlowItem],
    window: &mut Window,
    cx: &mut App,
) -> Pixels {
    let items = items.iter().map(MeasureItem::from).collect::<Vec<_>>();
    let line_height = window.line_height();
    let rem_size = window.rem_size();
    let text_style = window.text_style();
    let images = items
        .iter()
        .enumerate()
        .map(|(ix, item)| match item {
            MeasureItem::Image {
                source,
                alt,
                width,
                height,
                ..
            } => Some(measure_image_size(
                ix,
                source,
                alt,
                *width,
                *height,
                &text_style,
                line_height,
                rem_size,
                window,
                cx,
            )),
            _ => None,
        })
        .collect::<Vec<_>>();
    layout_flow(&items, &images, &text_style, None, window, cx)
        .size
        .width
}

fn layout_flow(
    items: &[MeasureItem],
    image_sizes: &[Option<Size<Pixels>>],
    text_style: &TextStyle,
    wrap_width: Option<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> InlineFlowLayout {
    layout_measured_flow(items, image_sizes, text_style, wrap_width, window, cx)
}

fn count_line_work(units: usize) {
    let _ = units;
}

fn layout_measured_flow(
    items: &[MeasureItem],
    image_sizes: &[Option<Size<Pixels>>],
    text_style: &TextStyle,
    wrap_width: Option<Pixels>,
    window: &mut Window,
    _cx: &mut App,
) -> InlineFlowLayout {
    let rem_size = window.rem_size();
    let line_height = plain_line_height(text_style, rem_size, window);
    let font_size = text_style.font_size.to_pixels(rem_size);
    let flow = FlowItems::new(items, font_size, rem_size);
    if flow.len() == 0 {
        return InlineFlowLayout::default();
    }

    let image_sizes = image_sizes
        .iter()
        .map(|image_size| {
            image_size.map(|mut size| {
                if let Some(wrap_width) = wrap_width
                    && size.width > wrap_width
                {
                    size.height *= wrap_width / size.width;
                    size.width = wrap_width;
                }
                size
            })
        })
        .collect::<Vec<_>>();
    let line_ranges = line_ranges(&flow, &image_sizes, text_style, wrap_width, window);
    let mut fragments = Vec::new();
    let mut lines = Vec::with_capacity(line_ranges.len());
    let mut max_width = Pixels::ZERO;
    let mut y = Pixels::ZERO;

    let body_runs = text_runs(1, text_style, &[]);
    let body_line = shape_line(" ".into(), font_size, &body_runs, window);
    let body_baseline = centered_baseline(&body_line, line_height);
    let body_overflow_above = (body_line.ascent - body_baseline).max(Pixels::ZERO);
    let body_overflow_below = (body_line.descent - (line_height - body_baseline)).max(Pixels::ZERO);

    for line_range in line_ranges {
        let mut line_fragments = Vec::new();
        let mut line_width = Pixels::ZERO;
        let mut line_ascent = body_baseline;
        let mut line_descent = line_height - body_baseline;
        for (item_ix, item, item_range) in flow.over(&line_range) {
            let (item_start, item_end) = (item_range.start, item_range.end);
            match item {
                MeasureItem::Text { text, .. } => {
                    let ranges = flow.text_ranges(item_ix);
                    let local_start = line_range.start.max(item_start) - item_start;
                    let local_end = line_range.end.min(item_end) - item_start;
                    for (segment, scale) in ranges.sizes().overlapping(local_start..local_end) {
                        let start = local_start.max(segment.start);
                        let end = local_end.min(segment.end);
                        if start >= end {
                            continue;
                        }
                        let subtext = SharedString::from(text[start..end].to_string());
                        let mut highlights = slice_ranges(
                            ranges.highlights.overlapping(start..end),
                            start,
                            end,
                            |range, style| (range, style.clone()),
                        );
                        let links = slice_ranges(
                            ranges.links.overlapping(start..end),
                            start,
                            end,
                            |range, link| (range, link.clone()),
                        );
                        let runs = text_runs(subtext.len(), text_style, &highlights);
                        let segment_font_size = font_size * *scale;
                        let shaped_line =
                            shape_line(subtext.clone(), segment_font_size, &runs, window);
                        let is_code = highlights.iter().any(|(_, h)| h.code_style.is_some());
                        let insets = code_insets(&highlights, segment_font_size, window.rem_size());
                        let width = shaped_line.width() + insets.left + insets.right;
                        let glyph_size = size(
                            width,
                            shaped_line.ascent + shaped_line.descent + insets.top + insets.bottom,
                        );
                        let baseline = shaped_line.ascent + insets.top;
                        let code_background = is_code
                            .then(|| {
                                code_background(
                                    &shaped_line,
                                    &runs,
                                    segment_font_size,
                                    &mut highlights,
                                    glyph_size,
                                    baseline,
                                    window,
                                )
                            })
                            .flatten();
                        line_ascent = line_ascent.max(baseline - body_overflow_above);
                        line_descent =
                            line_descent.max(glyph_size.height - baseline - body_overflow_below);
                        let trailing = subtext.len() - subtext.trim_end_matches(' ').len();
                        line_width += if trailing > 0 && item_start + end == line_range.end {
                            shaped_line.x_for_index(subtext.len() - trailing)
                                + insets.left
                                + insets.right
                        } else {
                            width
                        };
                        line_fragments.push(LineFragmentLayout {
                            item_ix,
                            kind: LineFragmentKind::Text {
                                font_size: segment_font_size,
                                text: subtext,
                                links,
                                highlights,
                                code_background,
                            },
                            size: glyph_size,
                            source_range: start..end,
                            baseline: baseline,
                        });
                    }
                }
                MeasureItem::Image { .. } => {
                    if line_range.start <= item_start && item_end <= line_range.end {
                        let size = image_sizes[item_ix]
                            .expect("image size should be measured before layout");
                        line_width += size.width;
                        let baseline = size.height;
                        line_ascent = line_ascent.max(baseline);
                        line_descent = line_descent.max(size.height - baseline);
                        line_fragments.push(LineFragmentLayout {
                            item_ix,
                            kind: LineFragmentKind::Image,
                            size,
                            source_range: 0..IMAGE_LEN,
                            baseline,
                        });
                    }
                }
            }
        }

        lines.push((line_fragments.len(), line_width));
        let mut x = Pixels::ZERO;
        for mut fragment in line_fragments {
            let leading = match fragment.kind {
                LineFragmentKind::Text { .. } => (line_ascent - fragment.baseline)
                    .min(line_descent - (fragment.size.height - fragment.baseline))
                    .max(-fragment.size.height / 2.),
                _ => Pixels::ZERO,
            };
            fragment.size.height += leading * 2.;
            fragment.baseline += leading;
            let baseline_shift = match &fragment.kind {
                LineFragmentKind::Text {
                    font_size,
                    highlights,
                    ..
                } => highlights
                    .iter()
                    .find_map(|(_, highlight)| highlight.baseline_shift_em)
                    .map(|em| *font_size * em)
                    .unwrap_or(Pixels::ZERO),
                _ => Pixels::ZERO,
            };
            let origin = point(x, y + line_ascent - fragment.baseline - baseline_shift);
            let selection_bounds = Bounds::new(
                point(x, y),
                size(fragment.size.width, line_ascent + line_descent),
            );
            let positioned = match fragment.kind {
                LineFragmentKind::Text {
                    font_size,
                    text,
                    links,
                    highlights,
                    code_background,
                } => PositionedFragment::Text {
                    item_ix: fragment.item_ix,
                    origin,
                    size: fragment.size,
                    source_range: fragment.source_range,
                    selection_bounds,
                    font_size,
                    text,
                    links,
                    highlights,
                    code_background: code_background
                        .map(|code| code.offset(origin + point(Pixels::ZERO, leading))),
                },
                LineFragmentKind::Image => PositionedFragment::Image {
                    item_ix: fragment.item_ix,
                    origin,
                    size: fragment.size,
                },
            };
            x += fragment.size.width;
            fragments.push(positioned);
        }

        max_width = max_width.max(line_width);
        y += line_ascent + line_descent;
    }

    InlineFlowLayout {
        fragments,
        lines,
        size: size(max_width, y),
        wrap_width,
    }
}

fn code_background(
    shaped_line: &ShapedLine,
    runs: &[TextRun],
    font_size: Pixels,
    highlights: &mut [(Range<usize>, InlineHighlight)],
    fragment_size: Size<Pixels>,
    baseline: Pixels,
    window: &Window,
) -> Option<CodeBox> {
    let cap_height = runs
        .iter()
        .map(|run| {
            let font = window.text_system().resolve_font(&run.font);
            window.text_system().cap_height(font, font_size)
        })
        .fold(Pixels::ZERO, Pixels::max);
    let vertical_padding = font_size * 0.125 + shaped_line.descent / 2.;
    let color = highlights
        .iter()
        .find_map(|(_, h)| h.style.background_color);
    let mut style = highlights
        .iter()
        .find_map(|(_, h)| h.code_style.clone())
        .unwrap_or_default();
    if style.background.is_none() {
        style.background = color.map(Into::into);
    }
    for (_, highlight) in highlights.iter_mut() {
        highlight.style.background_color = None;
    }
    let insets = code_insets(highlights, font_size, window.rem_size());
    let top = if style.padding.top.is_some() {
        shaped_line.ascent - cap_height + insets.top
    } else {
        vertical_padding
            + style
                .border_widths
                .top
                .map(|width| width.to_pixels(window.rem_size()))
                .unwrap_or_default()
    };
    let bottom = if style.padding.bottom.is_some() {
        shaped_line.descent + insets.bottom
    } else {
        vertical_padding
            + style
                .border_widths
                .bottom
                .map(|width| width.to_pixels(window.rem_size()))
                .unwrap_or_default()
    };
    Some(CodeBox {
        bounds: Bounds::new(
            point(Pixels::ZERO, baseline - cap_height - top),
            size(fragment_size.width, cap_height + top + bottom),
        ),
        style: Arc::new(style),
    })
}

struct FlowItems<'a> {
    items: &'a [MeasureItem],
    starts: Vec<usize>,
    text_ranges: Vec<Option<TextRanges<'a>>>,
}

impl<'a> FlowItems<'a> {
    fn new(items: &'a [MeasureItem], font_size: Pixels, rem_size: Pixels) -> Self {
        let starts = std::iter::once(0)
            .chain(items.iter().scan(0, |end, item| {
                *end += item.len();
                Some(*end)
            }))
            .collect();
        let text_ranges = items
            .iter()
            .map(|item| match item {
                MeasureItem::Text {
                    text,
                    links,
                    highlights,
                } => Some(TextRanges::new(
                    text, highlights, links, font_size, rem_size,
                )),
                MeasureItem::Image { .. } => None,
            })
            .collect();
        Self {
            items,
            starts,
            text_ranges,
        }
    }

    fn len(&self) -> usize {
        self.starts[self.items.len()]
    }

    fn text_ranges(&self, ix: usize) -> &TextRanges<'a> {
        self.text_ranges[ix]
            .as_ref()
            .expect("only a text item has text ranges")
    }

    fn over(
        &self,
        range: &Range<usize>,
    ) -> impl Iterator<Item = (usize, &'a MeasureItem, Range<usize>)> {
        let items = self.items;
        let first = self.starts[1..].partition_point(|end| *end <= range.start);
        let end = range.end;
        (first..items.len())
            .map(move |ix| (ix, &items[ix], self.starts[ix]..self.starts[ix + 1]))
            .take_while(move |(_, _, item)| item.start < end)
            .inspect(|_| count_line_work(1))
    }
}

struct TextRanges<'a> {
    highlights: Ranges<'a, InlineHighlight>,
    links: Ranges<'a, LinkMark>,
    sizes: Vec<(Range<usize>, f32)>,
    sizes_sorted: bool,
}

impl<'a> TextRanges<'a> {
    fn new(
        text: &str,
        highlights: &'a [(Range<usize>, InlineHighlight)],
        links: &'a [(Range<usize>, LinkMark)],
        font_size: Pixels,
        rem_size: Pixels,
    ) -> Self {
        let sizes = text_size_ranges(text.len(), highlights, font_size, rem_size);
        Self {
            highlights: Ranges::new(highlights),
            links: Ranges::new(links),
            sizes_sorted: are_sorted(&sizes, |(range, _)| range),
            sizes,
        }
    }

    fn sizes(&self) -> Ranges<'_, f32> {
        Ranges {
            ranges: &self.sizes,
            sorted: self.sizes_sorted,
        }
    }
}

struct Ranges<'a, T> {
    ranges: &'a [(Range<usize>, T)],
    sorted: bool,
}

impl<'a, T> Ranges<'a, T> {
    fn new(ranges: &'a [(Range<usize>, T)]) -> Self {
        Self {
            ranges,
            sorted: are_sorted(ranges, |(range, _)| range),
        }
    }

    fn overlapping(&self, range: Range<usize>) -> &'a [(Range<usize>, T)] {
        let ranges = overlapping(self.ranges, self.sorted, &range, |(range, _)| range);
        count_line_work(ranges.len());
        ranges
    }
}

fn are_sorted<T>(entries: &[T], range: impl Fn(&T) -> &Range<usize>) -> bool {
    entries
        .iter()
        .all(|entry| range(entry).start <= range(entry).end)
        && entries
            .windows(2)
            .all(|pair| range(&pair[0]).end <= range(&pair[1]).start)
}

fn overlapping<'a, T>(
    entries: &'a [T],
    sorted: bool,
    range: &Range<usize>,
    range_of: impl Fn(&T) -> &Range<usize>,
) -> &'a [T] {
    if !sorted {
        return entries;
    }
    let first = entries.partition_point(|entry| range_of(entry).end <= range.start);
    let len = entries[first..].partition_point(|entry| range_of(entry).start < range.end);
    &entries[first..first + len]
}

fn line_ranges(
    flow: &FlowItems,
    image_sizes: &[Option<Size<Pixels>>],
    text_style: &TextStyle,
    wrap_width: Option<Pixels>,
    window: &mut Window,
) -> Vec<Range<usize>> {
    let mut hard_lines = Vec::new();
    let mut line_start = 0;

    for (item, item_start) in flow.items.iter().zip(&flow.starts) {
        if let MeasureItem::Text { text, .. } = item {
            for (newline, _) in text.match_indices('\n') {
                let newline = item_start + newline;
                hard_lines.push(line_start..newline);
                line_start = newline + 1;
            }
        }
    }
    hard_lines.push(line_start..flow.len());

    let Some(wrap_width) = wrap_width else {
        return hard_lines;
    };
    let rem_size = window.rem_size();
    let font_size = text_style.font_size.to_pixels(rem_size);
    let mut wrapper = window
        .text_system()
        .line_wrapper(text_style.font(), font_size);
    let mut ranges = Vec::new();

    for hard_line in hard_lines {
        if hard_line.is_empty() {
            ranges.push(hard_line);
            continue;
        }
        let mut wrap_fragments = Vec::new();
        for (ix, item, item_range) in flow.over(&hard_line) {
            match item {
                MeasureItem::Text { text, .. } => {
                    let start = hard_line.start.max(item_range.start) - item_range.start;
                    let end = hard_line.end.min(item_range.end) - item_range.start;
                    if start < end {
                        push_text_wrap_fragments(
                            &mut wrap_fragments,
                            text,
                            flow.text_ranges(ix).highlights.overlapping(start..end),
                            start..end,
                            text_style,
                            wrap_width,
                            window,
                        );
                    }
                }
                MeasureItem::Image { .. } => {
                    if hard_line.start <= item_range.start && item_range.end <= hard_line.end {
                        wrap_fragments.push(WrapLineFragment::element(
                            image_sizes[ix]
                                .expect("image size should be measured before wrapping")
                                .width,
                            IMAGE_LEN,
                        ));
                    }
                }
            }
        }

        let spans = shaped_spans(flow, image_sizes, text_style, &hard_line, window);
        let mut fragments = WrapFragments::new(wrap_fragments);
        let mut opportunities = None;
        let mut start = hard_line.start;
        while start < hard_line.end {
            fragments.start_line(start - hard_line.start);
            let mut budget = wrap_width;
            let mut end = fragments.next_wrap(&mut wrapper, budget, start, hard_line.end);
            let mut overflow = spans.width(start..end) - wrap_width;
            let mut step = overflow;
            while overflow > Pixels::ZERO {
                budget -= step.max(px(0.5));
                if budget <= Pixels::ZERO {
                    break;
                }
                let tighter = fragments.next_wrap(&mut wrapper, budget, start, hard_line.end);
                if tighter < end {
                    end = tighter;
                    overflow = spans.width(start..end) - wrap_width;
                    step = overflow;
                } else {
                    step = step * 2.;
                }
            }
            if end < hard_line.end && spans.fit(start..hard_line.end, wrap_width) {
                end = hard_line.end;
            }
            if end < hard_line.end {
                let opportunities =
                    opportunities.get_or_insert_with(|| fragments.break_opportunities());
                let after = opportunities.partition_point(|&ix| hard_line.start + ix <= end);
                for &ix in &opportunities[after..] {
                    if !spans.fit(start..hard_line.start + ix, wrap_width) {
                        break;
                    }
                    end = hard_line.start + ix;
                }
            }
            if end > start && end < hard_line.end {
                end += hanging_len(flow, &fragments, hard_line.start, end, hard_line.end);
            }
            ranges.push(start..end);
            start = end;
        }

        if hard_line.is_empty() {
            ranges.push(hard_line.clone());
        }
    }

    ranges
}

fn hanging_len(
    flow: &FlowItems,
    fragments: &WrapFragments<'_>,
    hard_line_start: usize,
    ix: usize,
    end: usize,
) -> usize {
    let Some((_, MeasureItem::Text { .. }, item)) = flow.over(&(ix..end)).next() else {
        return 0;
    };
    if ix == item.start {
        return 0;
    }
    let Some(rest) = fragments.text_at(ix - hard_line_start) else {
        return 0;
    };
    let rest_len = end.min(item.end).saturating_sub(ix);
    let Some(rest) = rest.get(..rest.len().min(rest_len)) else {
        return 0;
    };
    let marks: usize = rest
        .chars()
        .take(2)
        .take_while(|c| {
            matches!(
                c,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '\u{201D}' | '\u{2019}'
            )
        })
        .map(char::len_utf8)
        .sum();
    let after = &rest[marks..];
    if after.starts_with(|c: char| !c.is_whitespace()) {
        return 0;
    }
    marks + after.len() - after.trim_start_matches(' ').len()
}

const FIRST_WRAP_REACH: usize = 256;
const MIN_WRAP_REACH: usize = 32;

struct WrapFragments<'a> {
    fragments: Vec<WrapLineFragment<'a>>,
    cuts: Vec<usize>,
    len: usize,
    line_start: usize,
    reach: usize,
    ix: usize,
    ix_start: usize,
    input: Vec<WrapLineFragment<'a>>,
    untrimmed: Option<&'a str>,
}

impl<'a> WrapFragments<'a> {
    fn new(fragments: Vec<WrapLineFragment<'a>>) -> Self {
        let mut cuts = Vec::new();
        let mut len = 0;
        for fragment in &fragments {
            if let WrapLineFragment::Text { text } = fragment {
                let mut previous = None;
                for (ix, c) in text.char_indices() {
                    if previous.is_some_and(|previous| is_wrap_cut(previous, c)) {
                        cuts.push(len + ix + c.len_utf8());
                    }
                    previous = Some(c);
                }
            }
            len += fragment_len(fragment);
        }
        Self {
            fragments,
            cuts,
            len,
            line_start: 0,
            reach: FIRST_WRAP_REACH,
            ix: 0,
            ix_start: 0,
            input: Vec::new(),
            untrimmed: None,
        }
    }

    fn text_at(&self, offset: usize) -> Option<&'a str> {
        let mut frag_start = self.ix_start;
        for fragment in &self.fragments[self.ix..] {
            let len = fragment_len(fragment);
            if frag_start + len > offset {
                return match *fragment {
                    WrapLineFragment::Text { text } => text.get(offset.checked_sub(frag_start)?..),
                    WrapLineFragment::Element { .. } => None,
                };
            }
            frag_start += len;
        }
        None
    }

    fn start_line(&mut self, start: usize) {
        if start > self.line_start {
            self.reach = (2 * (start - self.line_start)).max(MIN_WRAP_REACH);
            self.line_start = start;
        }
        while let Some(fragment) = self.fragments.get(self.ix) {
            let len = fragment_len(fragment);
            if self.ix_start + len > start {
                break;
            }
            self.ix_start += len;
            if let Some(text) = self.untrimmed.take() {
                self.fragments[self.ix] = WrapLineFragment::text(text);
            }
            self.ix += 1;
        }
        if let Some(&WrapLineFragment::Text { text }) = self.fragments.get(self.ix)
            && start > self.ix_start
        {
            self.untrimmed.get_or_insert(text);
            self.fragments[self.ix] = WrapLineFragment::text(&text[start - self.ix_start..]);
            self.ix_start = start;
        }
    }

    fn break_opportunities(&self) -> Vec<usize> {
        let mut text = String::with_capacity(self.len);
        for (ix, fragment) in self.fragments.iter().enumerate() {
            match *fragment {
                WrapLineFragment::Text { text: fragment } => {
                    text.push_str(self.untrimmed.filter(|_| ix == self.ix).unwrap_or(fragment))
                }
                WrapLineFragment::Element { len_utf8, .. } => {
                    text.extend(std::iter::repeat_n('a', len_utf8));
                }
            }
        }
        let ends: Vec<usize> = text
            .grapheme_indices(true)
            .map(|(ix, grapheme)| ix + grapheme.len())
            .collect();
        unicode_linebreak::linebreaks(&text)
            .map(|(ix, _)| ix)
            .filter(|&ix| ix < text.len() && ends.binary_search(&ix).is_ok())
            .collect()
    }

    fn next_wrap(
        &mut self,
        wrapper: &mut gpui::LineWrapperHandle,
        wrap_width: Pixels,
        start: usize,
        end: usize,
    ) -> usize {
        let mut reach = self.reach;
        loop {
            let cut = self
                .cuts
                .get(
                    self.cuts
                        .partition_point(|cut| *cut < self.line_start + reach),
                )
                .copied()
                .filter(|cut| *cut < self.len);
            self.input.clear();
            let mut offset = self.ix_start;
            for fragment in &self.fragments[self.ix..] {
                if cut.is_some_and(|cut| offset >= cut) {
                    break;
                }
                let len = fragment_len(fragment);
                self.input.push(match *fragment {
                    WrapLineFragment::Text { text } => WrapLineFragment::text(
                        cut.filter(|cut| offset + len > *cut)
                            .map_or(text, |cut| &text[..cut - offset]),
                    ),
                    WrapLineFragment::Element { width, len_utf8 } => {
                        WrapLineFragment::element(width, len_utf8)
                    }
                });
                offset += len;
            }
            count_line_work(self.input.len());
            if let Some(boundary) = wrapper
                .wrap_line(&self.input, wrap_width, gpui::IndentAdjustment::SameIndent)
                .next()
            {
                return (start + boundary.ix).min(end);
            }
            if cut.is_none() {
                return end;
            }
            reach *= 2;
        }
    }
}

fn is_wrap_cut(previous: char, last: char) -> bool {
    let is_ideograph = |c: char| ('\u{4E00}'..='\u{9FFF}').contains(&c);
    (previous.is_ascii_alphanumeric() && last == ' ')
        || (is_ideograph(previous) && is_ideograph(last))
}

fn fragment_len(fragment: &WrapLineFragment) -> usize {
    match fragment {
        WrapLineFragment::Text { text } => text.len(),
        WrapLineFragment::Element { len_utf8, .. } => *len_utf8,
    }
}

enum ShapedSpan {
    Text {
        range: Range<usize>,
        line: Box<ShapedLine>,
        padding: Pixels,
        glyphs: Option<Vec<(usize, Pixels)>>,
    },
    Fixed {
        range: Range<usize>,
        width: Pixels,
    },
}

fn shaped_spans(
    flow: &FlowItems,
    image_sizes: &[Option<Size<Pixels>>],
    text_style: &TextStyle,
    hard_line: &Range<usize>,
    window: &mut Window,
) -> ShapedSpans {
    let font_size = text_style.font_size.to_pixels(window.rem_size());
    let mut spans = Vec::new();
    for (ix, item, item_range) in flow.over(hard_line) {
        let (item_start, item_end) = (item_range.start, item_range.end);
        match item {
            MeasureItem::Text { text, .. } => {
                let ranges = flow.text_ranges(ix);
                let local_start = hard_line.start.max(item_start) - item_start;
                let local_end = hard_line.end.min(item_end) - item_start;
                for (segment, scale) in ranges.sizes().overlapping(local_start..local_end) {
                    let start = local_start.max(segment.start);
                    let end = local_end.min(segment.end);
                    if start >= end {
                        continue;
                    }
                    let highlights = slice_ranges(
                        ranges.highlights.overlapping(start..end),
                        start,
                        end,
                        |range, style| (range, style.clone()),
                    );
                    let runs = text_runs(end - start, text_style, &highlights);
                    let line = shape_line(
                        SharedString::from(text[start..end].to_string()),
                        font_size * *scale,
                        &runs,
                        window,
                    );
                    let insets = code_insets(&highlights, font_size * *scale, window.rem_size());
                    spans.push(ShapedSpan::text(
                        item_start + start..item_start + end,
                        line,
                        insets.left + insets.right,
                    ));
                }
            }
            MeasureItem::Image { .. } => {
                if let Some(size) = image_sizes[ix] {
                    spans.push(ShapedSpan::Fixed {
                        range: item_range,
                        width: size.width,
                    });
                }
            }
        }
    }
    ShapedSpans::new(spans)
}

impl ShapedSpan {
    fn text(range: Range<usize>, line: ShapedLine, padding: Pixels) -> Self {
        let glyphs = line
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .map(|glyph| (glyph.index, glyph.position.x))
            .collect::<Vec<_>>();
        Self::Text {
            range,
            line: Box::new(line),
            padding,
            glyphs: glyphs
                .is_sorted_by_key(|(index, _)| *index)
                .then_some(glyphs),
        }
    }

    fn range(&self) -> &Range<usize> {
        match self {
            Self::Text { range, .. } | Self::Fixed { range, .. } => range,
        }
    }

    fn width_in(&self, range: &Range<usize>) -> Pixels {
        match self {
            Self::Text {
                range: span_range,
                line,
                padding,
                glyphs,
            } => {
                let start = range.start.max(span_range.start);
                let end = range.end.min(span_range.end);
                if start >= end {
                    return Pixels::ZERO;
                }
                let x_for_index = |index: usize| match glyphs {
                    Some(glyphs) => glyphs
                        .get(glyphs.partition_point(|(glyph, _)| *glyph < index))
                        .map_or(line.width(), |(_, x)| *x),
                    None => line.x_for_index(index),
                };
                x_for_index(end - span_range.start) - x_for_index(start - span_range.start)
                    + *padding
            }
            Self::Fixed {
                range: span_range,
                width,
            } => {
                if range.start <= span_range.start && span_range.end <= range.end {
                    *width
                } else {
                    Pixels::ZERO
                }
            }
        }
    }

    fn is_nonnegative(&self) -> bool {
        match self {
            Self::Text {
                line,
                padding,
                glyphs,
                ..
            } => {
                *padding >= Pixels::ZERO
                    && glyphs.as_ref().is_some_and(|glyphs| {
                        glyphs.is_sorted_by(|(_, x), (_, next)| x <= next)
                            && glyphs.last().is_none_or(|(_, x)| *x <= line.width())
                    })
            }
            Self::Fixed { width, .. } => *width >= Pixels::ZERO,
        }
    }
}

struct ShapedSpans {
    spans: Vec<ShapedSpan>,
    sorted: bool,
    nonnegative: bool,
}

impl ShapedSpans {
    fn new(spans: Vec<ShapedSpan>) -> Self {
        Self {
            sorted: are_sorted(&spans, ShapedSpan::range),
            nonnegative: spans.iter().all(ShapedSpan::is_nonnegative),
            spans,
        }
    }

    fn width(&self, range: Range<usize>) -> Pixels {
        let spans = overlapping(&self.spans, self.sorted, &range, ShapedSpan::range);
        count_line_work(spans.len());
        spans.iter().map(|span| span.width_in(&range)).sum()
    }

    fn fit(&self, range: Range<usize>, width: Pixels) -> bool {
        let mut sum = Pixels::ZERO;
        for span in overlapping(&self.spans, self.sorted, &range, ShapedSpan::range) {
            count_line_work(1);
            sum += span.width_in(&range);
            if self.nonnegative && sum > width {
                return false;
            }
        }
        sum <= width
    }
}

fn push_text_wrap_fragments<'a>(
    fragments: &mut Vec<WrapLineFragment<'a>>,
    text: &'a str,
    highlights: &[(Range<usize>, InlineHighlight)],
    range: Range<usize>,
    text_style: &TextStyle,
    wrap_width: Pixels,
    window: &mut Window,
) {
    let font_size = text_style.font_size.to_pixels(window.rem_size());
    let mut cursor = range.start;
    for (highlight_range, highlight) in highlights {
        if highlight.font_family.is_none() {
            continue;
        }
        let start = highlight_range.start.max(cursor);
        let end = highlight_range.end.min(range.end);
        if start >= end {
            continue;
        }
        if cursor < start {
            fragments.push(WrapLineFragment::text(&text[cursor..start]));
        }
        let span = &text[start..end];
        let rem_size = window.rem_size();
        let measured_font_size = highlight.font_size(font_size, rem_size);
        let measure = |text: &str| {
            let runs = text_runs(
                text.len(),
                text_style,
                &[(0..text.len(), highlight.clone())],
            );
            window
                .text_system()
                .layout_line(text, measured_font_size, &runs, None)
                .width
        };
        let insets = highlight.code_insets(measured_font_size, rem_size);
        let padding = insets.left + insets.right;
        let width = measure(span) + padding;
        if width <= wrap_width {
            fragments.push(WrapLineFragment::element(width, span.len()));
        } else {
            for word in span.split_word_bounds() {
                let width = measure(word);
                if width + padding <= wrap_width {
                    fragments.push(WrapLineFragment::element(width, word.len()));
                } else {
                    for grapheme in word.graphemes(true) {
                        fragments
                            .push(WrapLineFragment::element(measure(grapheme), grapheme.len()));
                    }
                }
            }
        }
        cursor = end;
    }
    if cursor < range.end {
        fragments.push(WrapLineFragment::text(&text[cursor..range.end]));
    }
}

#[allow(clippy::too_many_arguments)]
fn measure_image_size(
    ix: usize,
    source: &ImageSource,
    alt: &str,
    width: Option<DefiniteLength>,
    height: Option<DefiniteLength>,
    text_style: &TextStyle,
    line_height: Pixels,
    rem_size: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Size<Pixels> {
    let intrinsic = if width.is_some() && height.is_some() {
        IntrinsicImage::Pending
    } else {
        intrinsic_image_size(ix, source, width, height, window, cx)
    };
    match intrinsic {
        IntrinsicImage::Failed if width.is_none() && height.is_none() => {
            broken_image_size(alt, text_style, line_height, rem_size, window)
        }
        IntrinsicImage::Loaded(size) => {
            image_size(width, height, Some(size), line_height, rem_size)
        }
        IntrinsicImage::Pending | IntrinsicImage::Failed => {
            image_size(width, height, None, line_height, rem_size)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum IntrinsicImage {
    Loaded(Size<Pixels>),
    Pending,
    Failed,
}

fn intrinsic_image_size(
    ix: usize,
    source: &ImageSource,
    width: Option<DefiniteLength>,
    height: Option<DefiniteLength>,
    window: &mut Window,
    cx: &mut App,
) -> IntrinsicImage {
    let failed = Rc::new(Cell::new(false));
    let mut element = img(source.clone())
        .id(ix)
        .object_fit(ObjectFit::Contain)
        .max_w(relative(1.))
        .when_some(width, |this, width| this.w(width))
        .when_some(height, |this, height| this.h(height))
        .with_fallback({
            let failed = failed.clone();
            move || {
                failed.set(true);
                gpui::Empty.into_any_element()
            }
        })
        .into_any_element();
    let measured_size = element.layout_as_root(AvailableSpace::min_size(), window, cx);

    if failed.get() {
        IntrinsicImage::Failed
    } else if measured_size.width <= Pixels::ZERO || measured_size.height <= Pixels::ZERO {
        IntrinsicImage::Pending
    } else {
        IntrinsicImage::Loaded(measured_size)
    }
}

fn broken_image_metrics(font_size: Pixels) -> (Pixels, Pixels) {
    (font_size.max(px(1.)), font_size * 0.25)
}

pub(super) fn broken_image_size(
    alt: &str,
    text_style: &TextStyle,
    line_height: Pixels,
    rem_size: Pixels,
    window: &mut Window,
) -> Size<Pixels> {
    let font_size = text_style.font_size.to_pixels(rem_size);
    let (icon, gap) = broken_image_metrics(font_size);
    let mut width = icon;
    if !alt.is_empty() {
        let alt = SharedString::from(alt.to_string());
        let run = text_style.to_run(alt.len());
        width += gap + shape_line(alt, font_size, &[run], window).width;
    }
    size(width.ceil(), line_height.max(icon))
}

#[derive(IntoElement)]
pub(super) struct BrokenImage {
    alt: SharedString,
}

impl BrokenImage {
    pub(super) fn new(alt: SharedString) -> Self {
        Self { alt }
    }
}

impl RenderOnce for BrokenImage {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let text_style = window.text_style();
        let rem_size = window.rem_size();
        let line_height = window.line_height();
        let size = broken_image_size(&self.alt, &text_style, line_height, rem_size, window);
        div()
            .w(size.width)
            .max_w_full()
            .h(size.height)
            .child(broken_image(self.alt, &text_style, rem_size))
    }
}

fn broken_image(alt: SharedString, text_style: &TextStyle, rem_size: Pixels) -> AnyElement {
    let color = text_style.color;
    let mut style = text_style.clone();
    style.white_space = WhiteSpace::Nowrap;
    let (icon, gap) = broken_image_metrics(style.font_size.to_pixels(rem_size));
    let mut element = div()
        .size_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(gap)
        .overflow_hidden()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paint_broken_image_icon(bounds, color, window),
            )
            .flex_none()
            .size(icon),
        )
        .when(!alt.is_empty(), |this| {
            this.child(div().flex_none().child(alt))
        });
    element.style().text = style.subtract(&Default::default());
    element.into_any_element()
}

fn paint_broken_image_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let side = bounds.size.width.min(bounds.size.height);
    let stroke = (side / 12.).max(px(1.));
    let inset = side * 0.125;
    let at = |x: f32, y: f32| {
        point(
            bounds.origin.x + inset + (side - inset * 2.) * x,
            bounds.origin.y + inset + (side - inset * 2.) * y,
        )
    };
    let mut builder = PathBuilder::stroke(stroke);
    builder.add_polygon(&[at(0., 0.), at(1., 0.), at(1., 1.), at(0., 1.)], true);
    builder.add_polygon(
        &[at(0., 0.8), at(0.35, 0.45), at(0.6, 0.7), at(1., 0.4)],
        false,
    );
    builder.move_to(at(-0.1, -0.1));
    builder.line_to(at(1.1, 1.1));
    if let Ok(path) = builder.build() {
        window.paint_path(path, color.opacity(0.75));
    }
}

fn image_size(
    width: Option<DefiniteLength>,
    height: Option<DefiniteLength>,
    intrinsic_size: Option<Size<Pixels>>,
    line_height: Pixels,
    rem_size: Pixels,
) -> Size<Pixels> {
    let base_size = AbsoluteLength::Pixels(line_height);
    match (width, height) {
        (Some(width), Some(height)) => size(
            width.to_pixels(base_size, rem_size),
            height.to_pixels(base_size, rem_size),
        ),
        (Some(width), None) => {
            let width = width.to_pixels(base_size, rem_size);
            let height = intrinsic_size
                .and_then(|intrinsic_size| {
                    (intrinsic_size.width > Pixels::ZERO && intrinsic_size.height > Pixels::ZERO)
                        .then(|| width * (intrinsic_size.height / intrinsic_size.width))
                })
                .unwrap_or(line_height);
            size(width, height)
        }
        (None, Some(height)) => {
            let height = height.to_pixels(base_size, rem_size);
            let width = intrinsic_size
                .and_then(|intrinsic_size| {
                    (intrinsic_size.width > Pixels::ZERO && intrinsic_size.height > Pixels::ZERO)
                        .then(|| height * (intrinsic_size.width / intrinsic_size.height))
                })
                .unwrap_or(height);
            size(width, height)
        }
        (None, None) => intrinsic_size.unwrap_or_else(|| inline_image_size_for_line(line_height)),
    }
}

fn inline_image_size_for_line(line_height: Pixels) -> Size<Pixels> {
    let side = (line_height * 0.75).max(px(1.));
    size(side, side)
}

fn shape_line(
    text: SharedString,
    font_size: Pixels,
    runs: &[TextRun],
    window: &mut Window,
) -> ShapedLine {
    window.text_system().shape_line(text, font_size, runs, None)
}

fn plain_line_height(text_style: &TextStyle, rem_size: Pixels, window: &Window) -> Pixels {
    window.pixel_snap(
        text_style
            .line_height
            .to_pixels(text_style.font_size, rem_size),
    )
}

fn centered_baseline(shaped_line: &ShapedLine, line_height: Pixels) -> Pixels {
    (line_height - shaped_line.ascent - shaped_line.descent) / 2. + shaped_line.ascent
}

pub(super) fn slice_ranges<T, U>(
    ranges: &[(Range<usize>, T)],
    start: usize,
    end: usize,
    map: impl Fn(Range<usize>, &T) -> U,
) -> Vec<U> {
    ranges
        .iter()
        .filter_map(|(range, value)| {
            let clipped_start = range.start.max(start);
            let clipped_end = range.end.min(end);
            (clipped_start < clipped_end)
                .then(|| map((clipped_start - start)..(clipped_end - start), value))
        })
        .collect()
}
