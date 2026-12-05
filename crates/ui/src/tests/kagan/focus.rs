//! The focus model: where the keyboard starts, how it moves, and what it can reach.

use gpui_kit::{AppContext as _, Entity, Role, TestAppContext};
use kg_domain::ThreadId;

use crate::kagan::Kagan;
use crate::tests::kagan::{
    chord, focused_name, focused_of, label, open, role_of, run_shell, setup, visible_of,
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
fn a_window_with_no_thread_starts_on_the_threads_icon(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    assert_eq!(focused_name(cx, window).as_deref(), Some("threads-home"));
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

#[gpui_kit::test]
fn settings_takes_the_keyboard_and_keeps_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &crate::tests::kagan::chord("OpenSettings"));
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "settings-sections"), Some(true));

    for press in 1..=24 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        assert!(
            cx.update_window(window, |_, window, cx| {
                crate::kagan::screen_read::settings_focused(kagan.read(cx), window, cx)
            })
            .unwrap(),
            "Tab press {press} left Settings"
        );
    }
}

#[gpui_kit::test]
fn the_keyboard_section_opens_with_the_arrows_and_enter(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &crate::tests::kagan::chord("OpenSettings"));
    cx.run_until_parked();
    for _ in 0..2 {
        cx.simulate_keystrokes(window, "down");
        cx.run_until_parked();
    }
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| crate::kagan::screen_read::settings_section(kagan.read(cx))),
        "keyboard"
    );
}

#[gpui_kit::test]
fn the_new_thread_form_starts_on_the_title(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "start-title"), Some(true));
    assert_eq!(role_of(cx, window, "start-title"), Some(Role::TextInput));
    assert_eq!(label(cx, window, "start-title"), "Thread title");
}

#[gpui_kit::test]
fn escape_leaves_the_new_thread_screen_on_the_thread_it_covered(cx: &mut TestAppContext) {
    let (_kagan, id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    let row = format!("thread-{}", id.0);

    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();

    assert_eq!(focused_of(cx, window, &row), Some(true));
    assert_eq!(focused_of(cx, window, "terminal"), Some(false));
}

#[gpui_kit::test]
fn a_key_with_nothing_to_do_says_why(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = crate::tests::kagan::open_empty(cx);

    cx.simulate_keystrokes(window, &chord("NextThreadNeedingYou"));
    cx.run_until_parked();
    assert_eq!(label(cx, window, "toast-message"), "No thread needs you.");

    cx.simulate_keystrokes(window, &chord("ArchiveThread"));
    cx.run_until_parked();
    assert_eq!(label(cx, window, "toast-message"), "Open a thread first.");

    cx.simulate_keystrokes(window, &chord("NextThread"));
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "toast-message"),
        "There is no thread to open."
    );
}
