use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext, px, size};
use serde_json::json;

use super::{close_surface, install_pair, open_surface, origin_x, saved, tab_to, wide, width_of};
use crate::tests::kagan::{
    chord, click, focused_of, open_manage_plugins, open_with_plugins_then, press_key, run_shell,
    shows, wait_until,
};
use crate::tests::sidebar::layout::focus_row;

const ALPHA: &str = "dev.test.alpha";

#[gpui_kit::test]
fn leaving_settings_returns_to_the_row_that_opened_them(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |_| {});
    open_manage_plugins(cx, window);
    assert!(shows(cx, window, "settings-page"));
    press_key(cx, window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "settings-page"));
    assert_eq!(focused_of(cx, window, "plugins-door"), Some(true));
}

#[gpui_kit::test]
fn closing_a_tool_returns_to_its_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_surface(cx, ALPHA, "tool").unwrap();
    wait_until(cx, |cx| shows(cx, window, "alpha-tool-count"));
    tab_to(cx, window, "alpha-tool-count");
    close_surface(cx, ALPHA, "tool").unwrap();
    assert_eq!(focused_of(cx, window, "plugins-door"), Some(true));
    assert!(!shows(cx, window, "alpha-tool"));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "plugins-shelf"));
    click(cx, window, &format!("surface-item-{ALPHA}-tool"));
    wait_until(cx, |cx| shows(cx, window, "alpha-tool"));
}

/// The minimum window: the list and the page fit side by side, and the drawer has no room.
pub(in crate::tests) fn narrow(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.simulate_window_resize(window, size(px(696.), px(800.)));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn cmd_b_hides_the_list_and_the_page_fills_the_sky(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    narrow(cx, window);
    assert!(shows(cx, window, "project-prj_kagan"));
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    wait_until(cx, |cx| !shows(cx, window, "project-prj_kagan"));
    assert!(shows(cx, window, "page"));
    assert_eq!(saved(cx, "main.left-sidebar"), false);
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
    assert_eq!(saved(cx, "main.left-sidebar"), true);
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), None);
}

#[gpui_kit::test]
fn escape_closes_the_drawer_before_the_form_under_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    run_shell(cx);
    wide(cx, window);
    narrow(cx, window);
    cx.simulate_keystrokes(window, &chord("NewThread"));
    wait_until(cx, |cx| shows(cx, window, "start-prompt"));
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "right-overlay-panel"));
    assert!(shows(cx, window, "start-prompt"));
}

#[gpui_kit::test]
fn clicking_the_dimmed_page_closes_the_narrow_drawer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    run_shell(cx);
    narrow(cx, window);
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));
    let origin = origin_x(cx, window, "right-overlay-panel");
    let point = gpui_kit::point(px(origin - 60.), px(300.));
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click_at(window, point, cx);
    })
    .unwrap();
    wait_until(cx, |cx| !shows(cx, window, "right-overlay-panel"));
}

#[gpui_kit::test]
fn the_project_fold_button_ends_before_the_new_thread_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    assert_chevron_clear(cx, window, "a wide window");
}

#[gpui_kit::test]
fn the_project_fold_button_ends_before_the_plus_in_a_narrow_list(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    crate::tests::kagan::set_preference(cx, "main.left-width", json!(200.));
    wide(cx, window);
    cx.run_until_parked();
    assert_chevron_clear(cx, window, "a 200 point list");
}

pub(in crate::tests) fn assert_chevron_clear(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    when: &str,
) {
    focus_row(cx, window, "project-prj_kagan");
    let chevron_end = origin_x(cx, window, "project-disclose-prj_kagan")
        + width_of(cx, window, "project-disclose-prj_kagan");
    let plus_start = origin_x(cx, window, "project-new-prj_kagan");
    assert!(
        chevron_end <= plus_start + 0.5,
        "in {when}: chevron ends at {chevron_end}, + starts at {plus_start}"
    );
}
