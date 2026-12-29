use std::{ops::Range, rc::Rc, sync::Arc};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, AnyView, App, Bounds, ClickEvent, ContentMask, Element, ElementId, Entity, Global,
    GlobalElementId, Hitbox, HitboxBehavior, Img, InspectorElementId, InteractiveElement,
    IntoElement, LayoutId, MouseButton, ParentElement, Pixels, Refineable as _, SharedString,
    Stateful, StatefulInteractiveElement as _, StyleRefinement, Styled, Window, div, point, px,
};

use crate::base::StyledExt;
use crate::base::input::a11y_text::A11yTextRuns;
use crate::base::text::markdown_ext::{MarkdownExtensions, MarkdownNode};
use crate::base::text::node::{CodeBlock, TableData};
use crate::base::text::state::{LineSpan, SelectionFormat, TextViewState};
use crate::base::{GlobalState, TextSelection, text::TextViewStyle};

pub(crate) type CodeBlockActionsFn =
    dyn Fn(&CodeBlock, &mut Window, &mut App) -> AnyElement + Send + Sync;

pub(crate) type CodeBlockHighlighterFn =
    dyn Fn(&CodeBlock) -> Vec<(Range<usize>, gpui::HighlightStyle)> + Send + Sync;

#[derive(Clone, Default)]
pub struct TextViewDefaults {
    style: Option<TextViewStyle>,
    code_block_highlighter: Option<Arc<CodeBlockHighlighterFn>>,
    inherit_text_color: bool,
}

impl Global for TextViewDefaults {}

impl TextViewDefaults {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_style(mut self, style: TextViewStyle) -> Self {
        self.style = Some(style);
        self
    }

    pub fn with_code_block_highlighter<F>(mut self, highlighter: F) -> Self
    where
        F: Fn(&CodeBlock) -> Vec<(Range<usize>, gpui::HighlightStyle)> + Send + Sync + 'static,
    {
        self.code_block_highlighter = Some(Arc::new(highlighter));
        self
    }

    pub fn with_inherit_text_color(mut self, inherit: bool) -> Self {
        self.inherit_text_color = inherit;
        self
    }

    pub fn install(self, cx: &mut App) {
        cx.set_global(self);
    }

    pub fn global(cx: &App) -> Self {
        cx.try_global::<Self>().cloned().unwrap_or_default()
    }

    pub fn has_code_block_highlighter(&self) -> bool {
        self.code_block_highlighter.is_some()
    }

    pub fn inherit_text_color(&self) -> bool {
        self.inherit_text_color
    }
}

pub(crate) type TableActionsFn =
    dyn Fn(&TableData, &mut Window, &mut App) -> AnyElement + Send + Sync;

pub(crate) type ImageSourceFn = dyn Fn(&gpui::SharedUri) -> gpui::ImageSource + Send + Sync;

pub(crate) type LinkFn = dyn Fn(&Link, &App) -> Option<Link> + Send + Sync;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Link {
    pub url: SharedString,
    pub title: Option<SharedString>,
}

impl Link {
    pub fn new(url: impl Into<SharedString>) -> Self {
        Self {
            url: url.into(),
            title: None,
        }
    }

    pub fn url(mut self, url: impl Into<SharedString>) -> Self {
        self.url = url.into();
        self
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }
}

pub(crate) type LinkClickHandlerFn =
    dyn Fn(&SharedString, &ClickEvent, &mut Window, &mut App) -> bool + Send + Sync;

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TextViewSelection {
    pub text: String,
    pub source_range: Option<std::ops::Range<usize>>,
    pub position: Option<gpui::Point<Pixels>>,
}

pub(crate) type SelectionChangeHandlerFn =
    dyn Fn(Option<&TextViewSelection>, &mut Window, &mut App);

pub(crate) type LinkTooltipFn =
    dyn Fn(&SharedString, &mut Window, &mut App) -> AnyView + Send + Sync;
pub(crate) type TaskToggleHandlerFn = dyn Fn(&TaskToggleEvent, &mut Window, &mut App) + Send + Sync;

#[derive(Debug, Clone)]
pub struct TaskToggleEvent {
    checked: bool,
    item_range: Range<usize>,
    marker_range: Range<usize>,
}

impl TaskToggleEvent {
    pub(crate) fn new(checked: bool, item_range: Range<usize>, marker_range: Range<usize>) -> Self {
        Self {
            checked,
            item_range,
            marker_range,
        }
    }

    pub fn checked(&self) -> bool {
        self.checked
    }

    pub fn item_range(&self) -> Range<usize> {
        self.item_range.clone()
    }

    pub fn marker_range(&self) -> Range<usize> {
        self.marker_range.clone()
    }
}

pub(super) fn linked_image(
    image: Stateful<Img>,
    url: SharedString,
    click_handler: Option<Arc<LinkClickHandlerFn>>,
) -> Stateful<Img> {
    let aux_url = url.clone();
    let aux_handler = click_handler.clone();
    image
        .cursor_pointer()
        .on_click(move |event, window, cx| {
            TextSelection::end(window, cx);
            cx.stop_propagation();
            handle_link_click(&click_handler, url.clone(), event.clone(), window, cx);
        })
        .on_aux_click(move |event, window, cx| {
            TextSelection::end(window, cx);
            cx.stop_propagation();
            handle_link_click(&aux_handler, aux_url.clone(), event.clone(), window, cx);
        })
}

pub(crate) fn handle_link_click(
    handler: &Option<Arc<LinkClickHandlerFn>>,
    url: SharedString,
    event: ClickEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if let Some(handler) = handler {
        handler(&url, &event, window, cx)
    } else if match &event {
        ClickEvent::Mouse(click) => {
            matches!(click.up.button, MouseButton::Left | MouseButton::Middle)
        }
        ClickEvent::Keyboard(_) => true,
        ClickEvent::Touch(click) => !click.long_press,
    } {
        cx.open_url(&url);
        true
    } else {
        false
    }
}

#[derive(Clone)]
pub struct TextView {
    id: ElementId,
    text: Option<SharedString>,
    pub(crate) state: Option<Entity<TextViewState>>,
    text_view_style: Option<TextViewStyle>,
    inline_code_style: Option<StyleRefinement>,
    list_style: Option<StyleRefinement>,
    blockquote_style: Option<StyleRefinement>,
    style: StyleRefinement,
    selectable: bool,
    selection_format: SelectionFormat,
    scrollable: bool,
    max_lines: Option<usize>,
    code_block_actions: Option<Arc<CodeBlockActionsFn>>,
    code_block_highlighter: Option<Arc<CodeBlockHighlighterFn>>,
    table_actions: Option<Arc<TableActionsFn>>,
    link_click_handler: Option<Arc<LinkClickHandlerFn>>,
    link_hook: Option<Arc<LinkFn>>,
    link_tooltip: Option<Arc<LinkTooltipFn>>,
    task_toggle_handler: Option<Arc<TaskToggleHandlerFn>>,
    image_source: Option<Arc<ImageSourceFn>>,
    markdown_extensions: Arc<MarkdownExtensions>,
    selection_order: Option<u64>,
    selection_change_handler: Option<Rc<SelectionChangeHandlerFn>>,
}

impl Styled for TextView {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl TextView {
    pub fn new(state: &Entity<TextViewState>) -> Self {
        Self {
            id: ElementId::Name(state.entity_id().to_string().into()),
            state: Some(state.clone()),
            text: None,
            text_view_style: None,
            inline_code_style: None,
            list_style: None,
            blockquote_style: None,
            style: StyleRefinement::default(),
            selectable: true,
            selection_format: SelectionFormat::default(),
            selection_order: None,
            scrollable: false,
            max_lines: None,
            code_block_actions: None,
            code_block_highlighter: None,
            table_actions: None,
            link_click_handler: None,
            link_hook: None,
            link_tooltip: None,
            task_toggle_handler: None,
            image_source: None,
            markdown_extensions: Arc::default(),
            selection_change_handler: None,
        }
    }

    pub fn markdown(id: impl Into<ElementId>, markdown: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            text: Some(markdown.into()),
            text_view_style: None,
            inline_code_style: None,
            list_style: None,
            blockquote_style: None,
            style: StyleRefinement::default(),
            state: None,
            selectable: true,
            selection_format: SelectionFormat::default(),
            selection_order: None,
            scrollable: false,
            max_lines: None,
            code_block_actions: None,
            code_block_highlighter: None,
            table_actions: None,
            link_click_handler: None,
            link_hook: None,
            link_tooltip: None,
            task_toggle_handler: None,
            image_source: None,
            markdown_extensions: Arc::default(),
            selection_change_handler: None,
        }
    }

    pub fn image_source<F>(mut self, resolver: F) -> Self
    where
        F: Fn(&gpui::SharedUri) -> gpui::ImageSource + Send + Sync + 'static,
    {
        self.image_source = Some(Arc::new(resolver));
        self
    }

    pub fn inline_code_style(mut self, style: StyleRefinement) -> Self {
        self.inline_code_style = Some(super::style::normalize_inline_code_style(style));
        self
    }

    pub fn list_style(mut self, style: StyleRefinement) -> Self {
        self.list_style = Some(style);
        self
    }

    pub fn blockquote_style(mut self, style: StyleRefinement) -> Self {
        self.blockquote_style = Some(style);
        self
    }

    pub fn style(mut self, style: TextViewStyle) -> Self {
        self.text_view_style = Some(style);
        self
    }

    pub fn selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    pub fn selection_order(mut self, order: u64) -> Self {
        self.selection_order = Some(order);
        self
    }

    pub fn selection_format(mut self, selection_format: SelectionFormat) -> Self {
        self.selection_format = selection_format;
        self
    }

    pub fn on_selection_change<F>(mut self, handler: F) -> Self
    where
        F: Fn(Option<&TextViewSelection>, &mut Window, &mut App) + 'static,
    {
        self.selection_change_handler = Some(Rc::new(handler));
        self
    }

    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
        self
    }

    pub fn max_lines(mut self, max_lines: usize) -> Self {
        self.max_lines = Some(max_lines);
        self
    }

    pub fn code_block_actions<F, E>(mut self, f: F) -> Self
    where
        F: Fn(&CodeBlock, &mut Window, &mut App) -> E + Send + Sync + 'static,
        E: IntoElement,
    {
        self.code_block_actions = Some(Arc::new(move |code_block, window, cx| {
            f(&code_block, window, cx).into_any_element()
        }));
        self
    }

    pub fn code_block_highlighter<F>(mut self, highlighter: F) -> Self
    where
        F: Fn(&CodeBlock) -> Vec<(Range<usize>, gpui::HighlightStyle)> + Send + Sync + 'static,
    {
        self.code_block_highlighter = Some(Arc::new(highlighter));
        self
    }

    #[doc(hidden)]
    pub fn shared_code_block_highlighter(
        mut self,
        highlighter: Arc<
            dyn Fn(&CodeBlock) -> Vec<(Range<usize>, gpui::HighlightStyle)> + Send + Sync,
        >,
    ) -> Self {
        self.code_block_highlighter = Some(highlighter);
        self
    }

    pub fn table_actions<F, E>(mut self, f: F) -> Self
    where
        F: Fn(&TableData, &mut Window, &mut App) -> E + Send + Sync + 'static,
        E: IntoElement,
    {
        self.table_actions = Some(Arc::new(move |table, window, cx| {
            f(table, window, cx).into_any_element()
        }));
        self
    }

    pub fn on_link_click<F>(mut self, handler: F) -> Self
    where
        F: Fn(&SharedString, &ClickEvent, &mut Window, &mut App) -> bool + Send + Sync + 'static,
    {
        self.link_click_handler = Some(Arc::new(handler));
        self
    }

    pub fn link<F>(mut self, f: F) -> Self
    where
        F: Fn(&Link, &App) -> Option<Link> + Send + Sync + 'static,
    {
        self.link_hook = Some(Arc::new(f));
        self
    }

    pub fn link_tooltip<F>(mut self, builder: F) -> Self
    where
        F: Fn(&SharedString, &mut Window, &mut App) -> AnyView + Send + Sync + 'static,
    {
        self.link_tooltip = Some(Arc::new(builder));
        self
    }

    pub fn on_task_toggle<F>(mut self, handler: F) -> Self
    where
        F: Fn(&TaskToggleEvent, &mut Window, &mut App) + Send + Sync + 'static,
    {
        self.task_toggle_handler = Some(Arc::new(handler));
        self
    }

    pub fn markdown_extensions(mut self, extensions: MarkdownExtensions) -> Self {
        self.markdown_extensions = Arc::new(extensions);
        self
    }

    pub fn markdown_mdx(mut self) -> Self {
        let extensions = Arc::make_mut(&mut self.markdown_extensions);
        *extensions = extensions.clone().mdx();
        self
    }

    pub fn markdown_breaks(mut self) -> Self {
        let extensions = Arc::make_mut(&mut self.markdown_extensions);
        *extensions = extensions.clone().breaks();
        self
    }

    pub fn markdown_parser_revision(mut self, revision: u64) -> Self {
        let extensions = Arc::make_mut(&mut self.markdown_extensions);
        *extensions = extensions.clone().parser_revision(revision);
        self
    }

    pub fn markdown_raw_html(mut self, enabled: bool) -> Self {
        let extensions = Arc::make_mut(&mut self.markdown_extensions);
        *extensions = extensions.clone().raw_html(enabled);
        self
    }

    pub fn markdown_block_parser<F>(mut self, parser: F) -> Self
    where
        F: for<'a> Fn(
                &markdown::mdast::Node,
                &crate::base::text::MarkdownParseContext<'a>,
            ) -> Option<MarkdownNode>
            + Send
            + Sync
            + 'static,
    {
        Arc::make_mut(&mut self.markdown_extensions).push_block_parser(parser);
        self
    }

    pub fn markdown_block_renderer<F, E>(
        mut self,
        name: impl Into<SharedString>,
        renderer: F,
    ) -> Self
    where
        F: Fn(&MarkdownNode, &mut Window, &mut App) -> E + Send + Sync + 'static,
        E: IntoElement,
    {
        Arc::make_mut(&mut self.markdown_extensions).push_block_renderer(name, renderer);
        self
    }
}

pub struct TextViewLayoutState {
    state: Entity<TextViewState>,
    element: AnyElement,
}

pub struct TextViewPrepaintState {
    hitbox: Hitbox,
    clip_bottom: Option<Pixels>,
    a11y_text_runs: Option<Rc<A11yTextRuns>>,
}

const CLIP_EPSILON: Pixels = px(1.);

fn last_line_bottom_above(spans: &[LineSpan], y: Pixels) -> Option<(Pixels, Pixels)> {
    let mut last: Option<(Pixels, Pixels)> = None;
    let mut keep = |bottom: Pixels, line_height: Pixels| {
        if bottom <= y + CLIP_EPSILON && last.is_none_or(|(last, _)| bottom > last) {
            last = Some((bottom, line_height));
        }
    };

    for span in spans {
        if span.line_height <= px(0.) {
            continue;
        }
        let mut bottom = span.top + span.line_height;
        while bottom <= span.bottom + CLIP_EPSILON {
            keep(bottom, span.line_height);
            bottom += span.line_height;
        }
        keep(span.bottom, span.line_height);
    }

    last
}

fn line_safe_clip_bottom(
    spans: &[LineSpan],
    box_bottom: Pixels,
    content_bottom: Pixels,
) -> Option<Pixels> {
    let mut clip = box_bottom;

    for span in spans {
        if span.line_height <= px(0.)
            || span.top >= box_bottom
            || span.bottom <= box_bottom + CLIP_EPSILON
        {
            continue;
        }
        let whole_lines = ((box_bottom - span.top) / span.line_height).floor();
        let line_top = span.top + span.line_height * whole_lines;
        if line_top < box_bottom - CLIP_EPSILON {
            clip = clip.min(line_top);
        }
    }

    let Some((last_line_bottom, line_height)) = last_line_bottom_above(spans, clip) else {
        return None;
    };

    if content_bottom > box_bottom + CLIP_EPSILON {
        let strip = clip - last_line_bottom;
        if strip > CLIP_EPSILON && strip < line_height {
            clip = last_line_bottom;
        }
    }

    (clip < box_bottom - CLIP_EPSILON).then_some(clip)
}

impl Element for TextView {
    type RequestLayoutState = TextViewLayoutState;
    type PrepaintState = TextViewPrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<gpui::Role> {
        Some(gpui::Role::Document)
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        if let Some(runs) = &prepaint.a11y_text_runs {
            runs.push(builder);
        }
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let state = if let Some(state) = self.state.clone() {
            state
        } else {
            let default_text = self.text.clone().unwrap_or_default();
            let extensions = self.markdown_extensions.clone();

            let state = window.use_keyed_state(
                SharedString::from(format!("{}/state", self.id)),
                cx,
                move |_, cx| {
                    TextViewState::markdown_with_extensions(default_text.as_str(), extensions, cx)
                },
            );
            self.state = Some(state.clone());
            state
        };

        let max_lines = self.max_lines.filter(|_| !self.scrollable);

        let defaults = cx.try_global::<TextViewDefaults>();
        let theme_style;
        let mut text_view_style = match (
            &self.text_view_style,
            defaults.and_then(|d| d.style.as_ref()),
        ) {
            (Some(style), _) | (None, Some(style)) => style,
            (None, None) => {
                theme_style = TextViewStyle::from_theme(&crate::base::Theme::global(cx));
                &theme_style
            }
        };
        let surface_style;
        let mut on_inverted_surface = false;
        if self.text_view_style.is_none() && defaults.is_some_and(|d| d.inherit_text_color) {
            let color = self
                .style
                .text
                .color
                .unwrap_or_else(|| window.text_style().color);
            if color != text_view_style.foreground() {
                on_inverted_surface = text_view_style.is_inverted_by(color);
                surface_style = text_view_style.on_text_color(color);
                text_view_style = &surface_style;
            }
        }
        let inline_style;
        if let Some(refinement) = &self.inline_code_style {
            let mut style = text_view_style.inline_code_style().clone();
            style.refine(refinement);
            inline_style = text_view_style.clone().with_inline_code_style(style);
            text_view_style = &inline_style;
        }
        let block_style;
        if self.list_style.is_some() || self.blockquote_style.is_some() {
            let mut style = text_view_style.clone();
            if let Some(refinement) = &self.list_style {
                let mut marker = style.list_style().clone();
                marker.refine(refinement);
                style = style.with_list_style(marker);
            }
            if let Some(refinement) = &self.blockquote_style {
                let mut quote = style.blockquote_style().clone();
                quote.refine(refinement);
                style = style.with_blockquote_style(quote);
            }
            block_style = style;
            text_view_style = &block_style;
        }
        let foreground = text_view_style.foreground();
        let text_view_style = (*state.read(cx).text_view_style != *text_view_style)
            .then(|| Arc::new(text_view_style.clone()));
        let code_block_highlighter = self.code_block_highlighter.clone().or_else(|| {
            defaults
                .filter(|_| !on_inverted_surface)
                .and_then(|d| d.code_block_highlighter.clone())
        });

        state.update(cx, |state, cx| {
            if text_view_style.is_some()
                || match (&state.code_block_highlighter, &code_block_highlighter) {
                    (Some(previous), Some(next)) => !Arc::ptr_eq(previous, next),
                    (None, None) => false,
                    _ => true,
                }
            {
                state.preserve_selection_for_reflow();
            }
            state.code_block_actions = self.code_block_actions.clone();
            state.code_block_highlighter = code_block_highlighter;
            state.table_actions = self.table_actions.clone();
            state.link_click_handler = self.link_click_handler.clone();
            state.link_hook = self.link_hook.clone();
            state.link_tooltip = self.link_tooltip.clone();
            state.task_toggle_handler = self.task_toggle_handler.clone();
            state.image_source = self.image_source.clone();
            state.set_markdown_extensions(self.markdown_extensions.clone(), cx);
            state.selectable = self.selectable;
            state
                .selection_adapter
                .set_document_order(self.selection_order);
            state.set_selection_reporting(self.selection_change_handler.is_some());
            state.hover_cursor = self.style.mouse_cursor;
            state.selection_format = self.selection_format;
            state.scrollable = self.scrollable;
            state.max_lines = max_lines;
            if let Some(text_view_style) = text_view_style {
                state.text_view_style = text_view_style;
            }

            if let Some(text) = &self.text {
                state.set_element_text(text, cx);
            }
        });

        let focus_handle = state.read(cx).focus_handle.clone();
        let list_state = state.read(cx).list_state.clone();
        let max_lines_cap = max_lines.map(|max_lines| {
            let mut text_style = window.text_style();
            text_style.refine(&self.style.text);
            text_style.line_height_in_pixels(window.rem_size()) * max_lines as f32
        });

        let mut el = div()
            .id(("text-view-scroll", state.entity_id()))
            .key_context("TextView")
            .track_focus(&focus_handle)
            .when(self.scrollable, |this| this.size_full())
            .when_some(max_lines_cap, |this, cap| this.max_h(cap).overflow_hidden())
            .relative()
            .when(crate::base::LayoutDirection::global(cx).is_rtl(), |this| {
                crate::base::LogicalStyledExt::text_start(this, cx)
            })
            .text_color(foreground)
            .on_action(move |_: &crate::base::input::Copy, window, cx| {
                let text = TextSelection::selected_text(window, cx).trim().to_string();
                if text.is_empty() {
                    cx.propagate();
                    return;
                }
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            })
            .on_action(window.listener_for(&state, TextViewState::on_action_select_all))
            .child(state.clone())
            .when(self.scrollable, |this| {
                this.child(
                    div().absolute().inset_0().child(
                        crate::base::Scrollbar::vertical(&list_state)
                            .id(("text-view-scrollbar", state.entity_id()))
                            .viewport_from_layout(),
                    ),
                )
            })
            .refine_style(&self.style)
            .into_any_element();
        let layout_id = el.request_layout(window, cx);
        (layout_id, TextViewLayoutState { state, element: el })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let state = request_layout.state.clone();
        let max_lines_active = state.read(cx).max_lines.is_some();
        if max_lines_active {
            if let Ok(mut line_spans) = state.read(cx).line_spans.lock() {
                line_spans.clear();
            }
        }
        GlobalState::global(cx).push_text_view_state(state.clone());
        request_layout.element.prepaint(window, cx);
        GlobalState::global(cx).pop_text_view_state();

        let mut clip_bottom = None;
        if max_lines_active {
            let (line_spans, content_bottom) = {
                let state = state.read(cx);
                (
                    state
                        .line_spans
                        .lock()
                        .map(|spans| spans.clone())
                        .unwrap_or_default(),
                    state.bounds().bottom(),
                )
            };
            let clipped = content_bottom > bounds.bottom() + px(1.);
            if state.read(cx).clamped != clipped {
                state.update(cx, |state, cx| {
                    state.clamped = clipped;
                    cx.notify();
                });
            }
            if clipped {
                clip_bottom = line_safe_clip_bottom(&line_spans, bounds.bottom(), content_bottom);
            }
        }

        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let a11y_text_runs = window
            .is_a11y_active()
            .then(|| {
                let scale = window.scale_factor();
                state.update(cx, |state, _| state.accessibility_text_runs(scale))
            })
            .flatten();
        TextViewPrepaintState {
            hitbox,
            clip_bottom,
            a11y_text_runs,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let state = &request_layout.state;
        if self.selectable {
            state.read(cx).selection_adapter.begin_frame();
        }

        GlobalState::global(cx).push_text_view_state(state.clone());
        if let Some(clip_bottom) = prepaint.clip_bottom {
            let mask = ContentMask {
                bounds: Bounds::from_corners(bounds.origin, point(bounds.right(), clip_bottom)),
            };
            window.with_content_mask(Some(mask), |window| {
                request_layout.element.paint(window, cx);
            });
        } else {
            request_layout.element.paint(window, cx);
        }
        GlobalState::global(cx).pop_text_view_state();

        if let Some(handler) = &self.selection_change_handler
            && state.read(cx).selection_report_pending
            && let Some(selection) = state.update(cx, |state, cx| state.take_selection_report(cx))
        {
            let handler = handler.clone();
            window.defer(cx, move |window, cx| {
                handler(selection.as_ref(), window, cx)
            });
        }

        if self.selectable {
            let (adapter, scroll_offset, content_bounds, self_scroll) = {
                let state = state.read(cx);
                (
                    state.selection_adapter.clone(),
                    state.scroll_offset(),
                    state.bounds(),
                    state.scrollable,
                )
            };
            adapter.register(
                prepaint.hitbox.clone(),
                content_bounds,
                scroll_offset,
                self_scroll,
                window,
                cx,
            );
        }
    }
}
