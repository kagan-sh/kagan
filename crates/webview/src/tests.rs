use gpui::{ScrollDelta, point, px};

use super::pointer::{
    layer_pointer_down, layer_pointer_move, layer_pointer_up, page_owns_pointer_cursor, page_point,
    style_for, wheel_deltas,
};

#[test]
fn page_cursor_yields_when_an_overlay_owns_the_pointer() {
    assert!(page_owns_pointer_cursor(true, true));
    assert!(!page_owns_pointer_cursor(true, false));
    assert!(!page_owns_pointer_cursor(false, true));
    assert!(!page_owns_pointer_cursor(false, false));
}

#[test]
fn layer_sends_leave_when_hover_ends_without_a_capture() {
    assert_eq!(layer_pointer_move(false, true, false), (false, true));
    assert_eq!(layer_pointer_move(false, true, true), (true, false));
    assert_eq!(layer_pointer_move(true, false, false), (true, false));
}

#[test]
fn layer_keeps_a_drag_until_release_even_off_the_page() {
    assert!(layer_pointer_down(true));
    assert!(!layer_pointer_down(false));
    assert_eq!(layer_pointer_up(false, true, false), (true, true));
    assert_eq!(layer_pointer_up(false, true, true), (true, false));
    assert_eq!(layer_pointer_up(true, false, false), (true, false));
    assert_eq!(layer_pointer_up(false, false, false), (false, false));
}

#[test]
fn clearing_the_page_cursor_drops_the_style() {
    assert!(style_for(None).is_none());
}

#[test]
fn a_line_away_keeps_the_win32_sign() {
    assert_eq!(
        wheel_deltas(ScrollDelta::Lines(point(0.0, 3.0)), 3.0, 3.0),
        (0, 120)
    );
    assert_eq!(
        wheel_deltas(ScrollDelta::Pixels(point(px(0.0), px(120.0))), 3.0, 3.0),
        (0, 120)
    );
}

#[test]
fn horizontal_wheel_undoes_gpui_sign() {
    assert_eq!(
        wheel_deltas(ScrollDelta::Lines(point(-3.0, 0.0)), 3.0, 3.0),
        (120, 0)
    );
}

#[test]
fn page_points_scale_with_the_monitor() {
    let origin = point(px(10.0), px(20.0));
    assert_eq!(page_point(origin, point(px(10.0), px(20.0)), 1.0), (0, 0));
    assert_eq!(page_point(origin, point(px(60.0), px(70.0)), 1.5), (75, 75));
    assert_eq!(
        page_point(origin, point(px(60.0), px(70.0)), 2.0),
        (100, 100)
    );
}
