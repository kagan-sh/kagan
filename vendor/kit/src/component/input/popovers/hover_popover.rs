use std::{ops::Range, rc::Rc};

use gpui::{
    AnyElement, App, AppContext as _, AvailableSpace, Bounds, Element, ElementId, Entity,
    InteractiveElement, IntoElement, MouseExitEvent, MouseMoveEvent, ParentElement as _, Pixels,
    Point, Render, Style, StyleRefinement, Styled, Window, deferred, div, point, px,
};

use crate::base::TestSupportExt as _;

use crate::component::beyond_window::{ExtendBeyondWindow as _, beyond_window_area};
use crate::component::{
    ActiveTheme as _, StyledExt, ThemeStyled as _,
    input::{EditorState, popovers::render_markdown},
    scroll::ScrollableElement as _,
};

pub struct HoverPopover {
    editor: Entity<EditorState>,
    /// The symbol range byte of the hover trigger.
    pub(crate) symbol_range: Range<usize>,
    pub(crate) hover: Rc<lsp_types::Hover>,
}

impl HoverPopover {
    pub fn new(
        editor: Entity<EditorState>,
        symbol_range: Range<usize>,
        hover: &lsp_types::Hover,
        cx: &mut App,
    ) -> Entity<Self> {
        let hover = Rc::new(hover.clone());

        cx.new(|_| Self {
            editor,
            symbol_range,
            hover,
        })
    }
}

impl Render for HoverPopover {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let contents = match self.hover.contents.clone() {
            lsp_types::HoverContents::Scalar(scalar) => match scalar {
                lsp_types::MarkedString::String(s) => s,
                lsp_types::MarkedString::LanguageString(ls) => ls.value,
            },
            lsp_types::HoverContents::Array(arr) => arr
                .into_iter()
                .map(|item| match item {
                    lsp_types::MarkedString::String(s) => s,
                    lsp_types::MarkedString::LanguageString(ls) => ls.value,
                })
                .collect::<Vec<_>>()
                .join("\n\n"),
            lsp_types::HoverContents::Markup(markup) => markup.value,
        };

        Popover::new(
            "hover-popover",
            self.editor.clone(),
            self.symbol_range.clone(),
            move |window, cx| render_markdown("message", contents.clone(), window, cx),
        )
        .into_any_element()
    }
}

pub(crate) struct Popover {
    id: ElementId,
    style: StyleRefinement,
    editor: Entity<EditorState>,
    range: Range<usize>,
    content_builder: Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>,
}

impl Styled for Popover {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Popover {
    pub fn new<F, E>(
        id: impl Into<ElementId>,
        editor: Entity<EditorState>,
        range: Range<usize>,
        f: F,
    ) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        Self {
            id: id.into(),
            editor,
            range,
            style: StyleRefinement::default(),
            content_builder: Rc::new(move |window, cx| (f)(window, cx).into_any_element()),
        }
    }

    /// Get the bounds of the range in the editor, if it is visible.
    fn trigger_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        let editor = self.editor.read(cx);
        editor.range_to_bounds(&self.range)
    }
}

/// The popover's layer, positioned while it prepaints: shown beyond the
/// window, it fits the area around the window instead of the window.
impl Element for Popover {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        let Some(trigger_bounds) = self.trigger_bounds(cx) else {
            return (div().into_any_element().request_layout(window, cx), None);
        };
        let mut layer = deferred(PopoverSurface {
            editor: self.editor.clone(),
            trigger_bounds,
            style: self.style.clone(),
            content_builder: self.content_builder.clone(),
            content: None,
        })
        .with_priority(crate::base::POPUP_PRIORITY)
        .extend_beyond_window(cx)
        .into_any_element();
        (layer.request_layout(window, cx), Some(layer))
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        layer: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(layer) = layer {
            layer.prepaint(window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        layer: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(layer) = layer {
            layer.paint(window, cx);
        }
    }
}

/// The popover itself, inside its deferred layer, so that it is placed and
/// closed from within the layer: placed against the area it may take, and
/// closed by a press outside it, including one the window cannot see when the
/// layer is shown beyond the window.
struct PopoverSurface {
    editor: Entity<EditorState>,
    trigger_bounds: Bounds<Pixels>,
    style: StyleRefinement,
    content_builder: Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>,
    content: Option<(AnyElement, Bounds<Pixels>)>,
}

impl Element for PopoverSurface {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        // The real layout happens in prepaint, once the room is known.
        (window.request_layout(Style::default(), [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let trigger_bounds = self.trigger_bounds;
        let room = beyond_window_area(window)
            .unwrap_or_else(|| Bounds::new(Point::default(), window.bounds().size));

        // Resolve both constraints against the room before measuring Markdown.
        // A fixed readable width makes prose wrap, while the single scroll owner
        // bounds long signatures and documentation without shrinking their rows.
        let inset = window.rem_size() * 0.5;
        let max_width = (window.rem_size() * 32.).min((room.size.width - inset * 2).max(px(0.)));
        let top_space = (trigger_bounds.top() - room.top() - inset).max(px(0.));
        let bottom_space = (room.bottom() - trigger_bounds.bottom() - inset).max(px(0.));
        let max_height = (window.rem_size() * 20.).min(top_space.max(bottom_space));

        let editor = self.editor.clone();
        let mut content = div()
            .id("hover-popover-content")
            .test_support()
            .flex_none()
            .occlude()
            .font_family(cx.theme().font_family.clone())
            .text_sm()
            .popover_style(cx)
            .w(max_width)
            .max_h(max_height)
            .refine_style(&self.style)
            .on_scroll(|_, _, cx| cx.stop_propagation())
            // The popover's layer sees the press before the editor. A
            // secondary press closes only the popover, so the editor can
            // still follow the armed definition under it (#4491); any other
            // press also cancels a pending hover request.
            .on_mouse_down_out(move |event, _, cx| {
                let follows_definition = event.modifiers.secondary(cx) && !event.modifiers.alt;
                editor.update(cx, |editor, cx| {
                    if follows_definition {
                        editor.dismiss_hover_popover(cx);
                    } else {
                        editor.clear_hover_state(cx);
                    }
                });
            })
            .child(
                div()
                    .max_h(max_height)
                    .child(
                        div()
                            .id("hover-popover-body")
                            .test_support()
                            .p_2()
                            .child((self.content_builder)(window, cx)),
                    )
                    .overflow_y_scrollbar(),
            )
            .into_any_element();

        let size = content.layout_as_root(AvailableSpace::min_size(), window, cx);
        let y = if size.height <= top_space {
            trigger_bounds.top() - size.height
        } else {
            trigger_bounds.bottom()
        };
        let origin = point(
            trigger_bounds
                .left()
                .min(room.right() - inset - size.width)
                .max(room.left() + inset),
            y.min(room.bottom() - inset - size.height)
                .max(room.top() + inset),
        );
        content.prepaint_at(origin, window, cx);
        self.content = Some((content, Bounds::new(origin, size)));
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some((content, bounds)) = self.content.as_mut() else {
            return;
        };
        content.paint(window, cx);

        // The pointer leaving the trigger and the popover, and the gap between
        // them, closes it.
        let keep_open_region = self.trigger_bounds.union(bounds);
        window.on_mouse_event({
            let editor = self.editor.clone();
            move |event: &MouseMoveEvent, _, _, cx| {
                if !keep_open_region.contains(&event.position) {
                    editor.update(cx, |editor, cx| editor.clear_hover_state(cx));
                }
            }
        });
        // So does it leaving the window, also from the popover's part beyond
        // it, which no move in the window follows.
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseExitEvent, _, window, cx| {
            let viewport = Bounds::new(Point::default(), window.viewport_size());
            if !viewport.contains(&event.position) || !keep_open_region.contains(&event.position) {
                editor.update(cx, |editor, cx| editor.clear_hover_state(cx));
            }
        })
    }
}
