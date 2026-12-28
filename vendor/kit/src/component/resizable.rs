use std::rc::Rc;

use crate::base::{
    ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState, Transition, transition,
};
use gpui::{
    AnyElement, App, Axis, ElementId, IntoElement, ParentElement as _, Pixels, Render, Styled as _,
    Window, deferred, div, prelude::FluentBuilder as _, px,
};

pub use crate::base::{
    HandleEdge, ResizablePanel, ResizablePanelEvent, ResizablePanelGroup, ResizableState,
    ResizeHandle, resizable_panel,
};

use crate::component::theme::ActiveTheme as _;

const INDICATOR_THICKNESS: Pixels = px(3.);

pub fn h_resizable(id: impl Into<ElementId>) -> ResizablePanelGroup {
    crate::base::h_resizable(id).with_handle_appearance(resize_handle_appearance())
}

pub fn v_resizable(id: impl Into<ElementId>) -> ResizablePanelGroup {
    crate::base::v_resizable(id).with_handle_appearance(resize_handle_appearance())
}

pub fn resize_handle<T: 'static, E: 'static + Render>(
    id: impl Into<ElementId>,
    axis: Axis,
) -> ResizeHandle<T, E> {
    crate::base::resize_handle(id, axis).with_appearance(resize_handle_appearance())
}

pub fn resize_handle_appearance() -> ResizeHandleRenderer {
    Rc::new(|handle, window, cx| Some(render_resize_handle(handle, window, cx)))
}

fn indicator(state: ResizeHandleState) -> (Pixels, f32) {
    match state {
        ResizeHandleState::Idle => (px(0.), 0.),
        ResizeHandleState::Hovered => (px(20.), 0.35),
        ResizeHandleState::Pressed => (px(28.), 0.6),
        ResizeHandleState::Dragging => (px(44.), 0.9),
    }
}

pub(crate) fn render_resize_handle(
    handle: &ResizeHandleContext,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    render_resize_handle_with(handle, true, window, cx)
}

pub(crate) fn render_resize_handle_with(
    handle: &ResizeHandleContext,
    line: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let axis = handle.axis();
    let (target_length, target_opacity) = indicator(handle.state());
    let policy = Transition::new(std::time::Duration::from_millis(120));

    let length = transition(
        "resizable-handle-indicator-length",
        target_length,
        policy.clone(),
        window,
        cx,
    );
    let opacity = transition(
        "resizable-handle-indicator-opacity",
        target_opacity,
        policy,
        window,
        cx,
    )
    .clamp(0., 1.);

    div()
        .flex_none()
        .flex()
        .when(line, |this| this.bg(cx.theme().border))
        .map(|line| match axis {
            Axis::Horizontal => line.w(px(1.)).h_full().items_center(),
            _ => line.h(px(1.)).w_full().items_start().justify_center(),
        })
        .when(length > px(0.5), |line| {
            let pill = div()
                .flex_none()
                .rounded(cx.theme().radius_full())
                .bg(cx.theme().muted_foreground)
                .opacity(opacity)
                .map(|pill| match axis {
                    Axis::Horizontal => pill
                        .w(INDICATOR_THICKNESS)
                        .h(length)
                        .ml((INDICATOR_THICKNESS - px(1.)) * -0.5),
                    _ => pill
                        .h(INDICATOR_THICKNESS)
                        .w(length)
                        .mt((INDICATOR_THICKNESS - px(1.)) * -0.5),
                });
            line.child(match handle.edge() {
                Some(_) => deferred(pill).into_any_element(),
                None => pill.into_any_element(),
            })
        })
        .into_any_element()
}
