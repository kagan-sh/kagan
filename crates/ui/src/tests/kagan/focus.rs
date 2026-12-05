//! The focus model: where the keyboard starts, how it moves, and what it can reach.

use gpui_kit::{Entity, Role, TestAppContext};
use kg_domain::ThreadId;

use crate::kagan::Kagan;
use crate::tests::kagan::{
    focused_name, focused_of, label, open, role_of, run_shell, setup, visible_of,
};

fn open_with_a_thread(cx: &mut TestAppContext) -> (Entity<Kagan>, ThreadId) {
    setup(cx);
    let id = run_shell(cx);
    let kagan = cx.update(|cx| crate::kagan::open(cx).unwrap());
    cx.run_until_parked();
    (kagan, id)
}

#[gpui_kit::test]
fn the_window_opens_on_the_shown_thread_row(cx: &mut TestAppContext) {
    let (_kagan, id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    assert_eq!(
        focused_of(cx, window, &format!("thread-{}", id.0)),
        Some(true)
    );
}

#[gpui_kit::test]
fn the_terminal_names_itself(cx: &mut TestAppContext) {
    let (_kagan, _id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    assert_eq!(role_of(cx, window, "terminal"), Some(Role::Terminal));
    assert_eq!(label(cx, window, "terminal"), "Terminal");
}

#[gpui_kit::test]
fn a_window_with_no_thread_starts_on_the_sidebar(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    assert_eq!(focused_name(cx, window).as_deref(), Some("sidebar-pane"));
}

#[gpui_kit::test]
fn a_focused_row_shows_its_actions(cx: &mut TestAppContext) {
    let (_kagan, id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    let row = format!("thread-{}", id.0);
    assert_eq!(focused_of(cx, window, &row), Some(true));
    assert_eq!(
        visible_of(cx, window, &format!("thread-archive-{}", id.0)),
        Some(true)
    );
    assert_eq!(
        visible_of(cx, window, &format!("thread-actions-{}", id.0)),
        Some(true)
    );
}

#[gpui_kit::test]
fn tab_never_leaves_nothing_focused(cx: &mut TestAppContext) {
    let (_kagan, _id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    for press in 1..=40 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        assert!(
            focused_name(cx, window).is_some(),
            "Tab press {press} left nothing focused"
        );
    }
}

#[gpui_kit::test]
fn f6_walks_the_sections_and_shift_f6_walks_back(cx: &mut TestAppContext) {
    let (_kagan, id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    let row = format!("thread-{}", id.0);

    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "terminal"), Some(true));

    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "changes-header"), Some(true));

    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, &row), Some(true));

    cx.simulate_keystrokes(window, "shift-f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "changes-header"), Some(true));
}
