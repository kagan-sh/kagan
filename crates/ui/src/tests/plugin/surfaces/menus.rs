#[cfg(unix)]
use std::path::Path;

use gpui_kit::{AnyWindowHandle, TestAppContext, px, size};
use serde_json::json;

#[cfg(unix)]
use super::use_environment;
use super::{height_of, install_pair, origin_x, origin_y, wide, width_of};
#[cfg(unix)]
use super::{plugin_agent, wait_for_plugin};
#[cfg(unix)]
use crate::tests::kagan::start_plugin;
use crate::tests::kagan::{click, open_with_plugins_then, run_shell, shows, wait_until};
#[cfg(unix)]
use crate::tests::kagan::{label, open, thread_record, value_of};
use crate::tests::sidebar::layout::focus_row;

#[cfg(unix)]
fn failed_programs(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle) -> String {
    value_of(cx, window, "programs-failed").unwrap_or_default()
}

#[cfg(unix)]
#[gpui_kit::test]
fn new_plugin_shows_the_real_discovery_error_and_can_try_again(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let empty = data.path().join("no-agents");
    std::fs::create_dir_all(&empty).unwrap();
    use_environment(cx, &empty, Path::new("/nonexistent/kagan-shell"));
    start_plugin(cx);
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    wait_until(cx, |cx| failed_programs(cx, window).contains("the shell"));
    assert!(!failed_programs(cx, window).contains("No agent"));
    assert_eq!(label(cx, window, "start"), "Build plugin");

    plugin_agent(cx, data.path(), "printf 'Ready> '; read line; sleep 30");
    click(cx, window, "programs-retry");
    wait_until(cx, |cx| !shows(cx, window, "programs-failed"));
    cx.simulate_input(window, "adds a hello button");
    click(cx, window, "start");
    wait_for_plugin(cx, &kagan);
    let id = cx.update(|cx| kagan.read(cx).shown_thread(cx)).unwrap();
    assert_eq!(thread_record(cx, &id).title, "New plugin");
}

/// Checks that a menu opened from `button` sits under it, with its right edge on the button's.
/// A menu wider than the room to the button's left slides to the window's edge instead, never
/// beside the button, so its right edge may then fall short of the button's by that overflow.
pub(in crate::tests) fn assert_under_button(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    button: &str,
    menu: &str,
) {
    let (bx, by) = (origin_x(cx, window, button), origin_y(cx, window, button));
    let (bw, bh) = (width_of(cx, window, button), height_of(cx, window, button));
    let (mx, my) = (origin_x(cx, window, menu), origin_y(cx, window, menu));
    let mw = width_of(cx, window, menu);
    assert!(
        (my - (by + bh)).abs() < 1.,
        "menu top {my}, button bottom {}",
        by + bh
    );
    assert!(mx >= 0., "menu left {mx} is outside the window");
    assert!(
        (mx + mw - (bx + bw).max(mw)).abs() < 1.,
        "menu right {}, button right {}",
        mx + mw,
        bx + bw
    );
}

#[gpui_kit::test]
fn the_thread_menu_from_a_row_opens_under_the_row_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    let id = run_shell(cx);
    wide(cx, window);
    click(cx, window, &format!("thread-{}", id.0));
    let button = format!("thread-actions-{}", id.0);
    click(cx, window, &button);
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
    assert_under_button(cx, window, &button, "popup-menu");
}

#[gpui_kit::test]
fn a_row_menu_wider_than_the_room_to_its_left_still_opens_under_the_button(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    let id = run_shell(cx);
    wide(cx, window);
    crate::tests::kagan::set_preference(cx, "main.left-width", json!(200.));
    cx.run_until_parked();
    click(cx, window, &format!("thread-{}", id.0));
    let button = format!("thread-actions-{}", id.0);
    click(cx, window, &button);
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
    assert_under_button(cx, window, &button, "popup-menu");
}

#[gpui_kit::test]
fn a_row_menu_at_the_bottom_stays_off_its_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    // A list longer than the window has a row with no room under it for the menu.
    let ids: Vec<_> = (0..14).map(|_| run_shell(cx)).collect();
    cx.simulate_window_resize(window, size(px(1400.), px(600.)));
    cx.run_until_parked();
    // The list orders threads by attention, so the lowest row is the one lowest on screen.
    let lowest = ids
        .iter()
        .map(|id| {
            (
                origin_y(cx, window, &format!("thread-actions-{}", id.0)),
                id,
            )
        })
        .max_by(|left, right| left.0.total_cmp(&right.0))
        .unwrap()
        .1;
    let button = format!("thread-actions-{}", lowest.0);
    click(cx, window, &format!("thread-{}", lowest.0));
    click(cx, window, &button);
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
    let (by, bh) = (
        origin_y(cx, window, &button),
        height_of(cx, window, &button),
    );
    let (my, mh) = (
        origin_y(cx, window, "popup-menu"),
        height_of(cx, window, "popup-menu"),
    );
    // No room under this row, so the menu opens over it: its bottom on the button's top, off the
    // button the pointer is still on.
    assert!(
        ((my + mh) - by).abs() < 1.,
        "menu {my}..{} is not over button {by}..{}",
        my + mh,
        by + bh
    );
}

#[gpui_kit::test]
fn a_row_menu_stays_inside_a_short_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    let ids: Vec<_> = (0..3).map(|_| run_shell(cx)).collect();
    // A window at the app's minimum height is shorter than the menu plus a row below the first.
    cx.simulate_window_resize(window, size(px(1400.), px(360.)));
    cx.run_until_parked();
    let lowest = ids
        .iter()
        .max_by(|left, right| {
            origin_y(cx, window, &format!("thread-actions-{}", left.0)).total_cmp(&origin_y(
                cx,
                window,
                &format!("thread-actions-{}", right.0),
            ))
        })
        .unwrap();
    let button = format!("thread-actions-{}", lowest.0);
    click(cx, window, &format!("thread-{}", lowest.0));
    click(cx, window, &button);
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
    let (by, bh) = (
        origin_y(cx, window, &button),
        height_of(cx, window, &button),
    );
    let (my, mh) = (
        origin_y(cx, window, "popup-menu"),
        height_of(cx, window, "popup-menu"),
    );
    // Neither side has room, so the menu is clamped inside the window and covers the button.
    assert!(
        by + bh + mh > 360.,
        "the row has room under it: top {by}, menu {mh}"
    );
    assert!(by < mh, "the row has room over it: top {by}, menu {mh}");
    assert!(
        my >= 0. && my + mh <= 360.,
        "menu {my}..{} is outside the window 0..360",
        my + mh
    );
}

#[gpui_kit::test]
fn the_title_bar_menu_still_opens_under_its_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    let id = run_shell(cx);
    wide(cx, window);
    click(cx, window, &format!("thread-{}", id.0));
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
    assert_under_button(cx, window, "thread-actions-trigger", "popup-menu");
}

#[gpui_kit::test]
fn the_project_menu_opens_under_its_button(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_with_plugins_then(cx, install_pair);
    let folder = data.path().join("demo");
    std::fs::create_dir_all(&folder).unwrap();
    let project = crate::tests::kagan::add_project(cx, &folder);
    wide(cx, window);
    cx.run_until_parked();
    let button = format!("project-actions-{}", project.id.0);
    focus_row(cx, window, &format!("project-{}", project.id.0));
    click(cx, window, &button);
    // The project menu is gpui-kit's dropdown, so its first item stands in for the menu.
    wait_until(cx, |cx| shows(cx, window, "project-settings"));
    let (bx, by) = (origin_x(cx, window, &button), origin_y(cx, window, &button));
    let bh = height_of(cx, window, &button);
    let (item_x, item_y) = (
        origin_x(cx, window, "project-settings"),
        origin_y(cx, window, "project-settings"),
    );
    assert!(
        (item_y - (by + bh)).abs() < 40.,
        "menu item top {item_y}, button bottom {}",
        by + bh
    );
    assert!(
        (item_x - bx).abs() < 240.,
        "menu item left {item_x}, button left {bx}"
    );
}
