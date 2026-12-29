use gpui::px;

use super::ScrollSteps;

#[test]
fn fractional_steps_wait_for_a_whole_cell() {
    let mut scroll = ScrollSteps::new();
    assert_eq!(scroll.lines(px(9.), px(10.)), 0);
    assert_eq!(scroll.lines(px(2.), px(10.)), 1);
    assert_eq!(scroll.lines(px(-1.), px(10.)), 0);
    assert_eq!(scroll.lines(px(-10.), px(10.)), -1);
    assert_eq!(scroll.lines(px(40.), px(10.)), 4);
}

#[test]
fn a_zero_cell_height_keeps_the_accumulator_still() {
    let mut scroll = ScrollSteps::new();
    assert_eq!(scroll.lines(px(30.), px(0.)), 0);
    assert_eq!(scroll.lines(px(0.), px(10.)), 0);
}

#[test]
fn touch_drags_share_the_cell_accumulator() {
    let mut scroll = ScrollSteps::new();
    assert_eq!(scroll.lines(px(6.), px(8.)), 0);
    assert_eq!(scroll.lines(px(6.), px(8.)), 1);
}
