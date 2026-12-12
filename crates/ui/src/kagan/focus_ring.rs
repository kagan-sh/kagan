use gpui_kit::{App, Bounds, FocusHandle, Pixels, ScrollHandle, Window, point, px};

use crate::theme::{SpaceStep, space};
use crate::ui_registry;

pub(super) fn step(
    stops: &[FocusHandle],
    backwards: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    let last = stops.len().checked_sub(1)?;
    let at = focused_index(stops, window, cx);
    let next = match (at, backwards) {
        (Some(at), false) => (at + 1) % stops.len(),
        (Some(at), true) => (at + last) % stops.len(),
        (None, false) => 0,
        (None, true) => last,
    };
    window.focus(&stops[next], cx);
    Some(next)
}

pub(super) fn step_if_in_ring(
    stops: &[FocusHandle],
    backwards: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<usize> {
    if stops.len() < 2 {
        return None;
    }
    let at = focused_index(stops, window, cx)?;
    let next = if backwards {
        (at + stops.len() - 1) % stops.len()
    } else {
        (at + 1) % stops.len()
    };
    window.focus(&stops[next], cx);
    Some(next)
}

fn focused_index(stops: &[FocusHandle], window: &Window, cx: &App) -> Option<usize> {
    let current = window.focused(cx)?;
    stops.iter().position(|stop| *stop == current).or_else(|| {
        stops
            .iter()
            .position(|stop| stop.contains(&current, window))
    })
}

pub(super) fn reveal_bounds(
    scroll: &ScrollHandle,
    field: Bounds<Pixels>,
    padding: SpaceStep,
    cx: &App,
) -> bool {
    let Some(y) = reveal_y(scroll, field, padding, cx) else {
        return false;
    };
    scroll.set_offset(point(scroll.offset().x, y));
    true
}

pub(super) fn reveal_y(
    scroll: &ScrollHandle,
    field: Bounds<Pixels>,
    padding: SpaceStep,
    cx: &App,
) -> Option<Pixels> {
    let viewport = scroll.bounds();
    if viewport.size.height <= px(0.) {
        return None;
    }
    let margin = px(space(padding, cx));
    let current = scroll.offset();
    if field.bottom() + margin > viewport.bottom() {
        Some(current.y - (field.bottom() + margin - viewport.bottom()))
    } else if field.top() - margin < viewport.top() {
        Some(current.y + (viewport.top() - (field.top() - margin)))
    } else {
        None
    }
}

pub(super) fn reveal_focus(
    scroll: &ScrollHandle,
    focus: &FocusHandle,
    window: &Window,
    padding: SpaceStep,
    cx: &App,
) -> bool {
    let Some(field) = ui_registry::bounds_for_focus(window, focus) else {
        return false;
    };
    reveal_bounds(scroll, field, padding, cx)
}

pub(super) fn reveal_id(
    scroll: &ScrollHandle,
    id: &str,
    window: &Window,
    padding: SpaceStep,
    cx: &App,
) -> bool {
    let Some(field) = ui_registry::bounds(window, id) else {
        return false;
    };
    reveal_bounds(scroll, field, padding, cx)
}
