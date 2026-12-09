use gpui_kit::TestAppContext;
use kg_domain::{Op, PluginId, PluginOp, RailAction, SettingsOp, SurfaceOp};

use super::{
    install_many, install_pair, item, narrow, open_surface, run, surfaces, tab_to, wide, width_of,
};
use crate::tests::kagan::{
    chord, click, focused_of, label, open_with_plugins_then, press_key, right_click, run_shell,
    selected_of, shows, wait_until,
};

const ALPHA: &str = "dev.test.alpha";

#[gpui_kit::test]
fn the_tool_icon_switches_between_its_tool_and_the_threads(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let tool = format!("surface-item-{ALPHA}-tool");
    click(cx, window, &tool);
    assert!(
        item(&surfaces(cx), ALPHA, "tool").open,
        "{:?}",
        surfaces(cx)
    );
    wait_until(cx, |cx| shows(cx, window, "alpha-tool"));
    assert!(shows(cx, window, "project-prj_kagan"));
    run(cx, Op::Surface(SurfaceOp::Threads)).unwrap();
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
    assert!(!shows(cx, window, "alpha-tool"));
    open_surface(cx, ALPHA, "tool").unwrap();
    run(cx, Op::Surface(SurfaceOp::Threads)).unwrap();
    assert!(shows(cx, window, "project-prj_kagan"));
    click(cx, window, "settings-gear");
    assert!(shows(cx, window, "settings-page"));
}

#[gpui_kit::test]
fn a_plugin_icon_is_one_24_point_button_and_the_plugins_open_settings(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    assert!((width_of(cx, window, &format!("surface-item-{ALPHA}-tool")) - 24.).abs() < 0.5);
    run(cx, Op::Settings(SettingsOp::Plugins)).unwrap();
    wait_until(cx, |cx| shows(cx, window, "setting-row-install"));
}

#[gpui_kit::test]
fn the_foot_has_one_icon_per_plugin(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_many);
    wide(cx, window);
    let tool = "surface-item-dev.test.many-t0";
    assert!(shows(cx, window, tool));
    assert!(!shows(cx, window, "surface-item-dev.test.many-t1"));
    assert_eq!(label(cx, window, "plugins-manage"), "Manage plugins");
    assert!(
        !shows(cx, window, "plugins-add"),
        "the puzzle is the one plugin door, so no bare + sits under it"
    );
    run(cx, Op::Settings(SettingsOp::Plugins)).unwrap();
    wait_until(cx, |cx| shows(cx, window, "settings-new-plugin"));
}

#[gpui_kit::test]
fn the_installed_header_opens_the_new_plugin_ask(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    run(cx, Op::Settings(SettingsOp::Plugins)).unwrap();
    wait_until(cx, |cx| shows(cx, window, "settings-new-plugin"));
    click(cx, window, "settings-new-plugin");
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
}

#[gpui_kit::test]
fn clicking_the_open_tool_returns_to_threads(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let tool = format!("surface-item-{ALPHA}-tool");
    click(cx, window, &tool);
    wait_until(cx, |cx| shows(cx, window, "alpha-tool"));
    assert_eq!(selected_of(cx, window, &tool), Some(true));
    click(cx, window, &tool);
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
    assert!(!shows(cx, window, "alpha-tool"));
    assert_eq!(selected_of(cx, window, &tool), Some(false));
}

#[gpui_kit::test]
fn cmd_b_hides_the_list_and_brings_it_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    narrow(cx, window);
    assert!(shows(cx, window, "project-prj_kagan"));
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    wait_until(cx, |cx| !shows(cx, window, "project-prj_kagan"));
    assert!(shows(cx, window, "page"));
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
}

#[gpui_kit::test]
fn the_foot_has_a_page_icon_that_opens_and_closes_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_many);
    wide(cx, window);
    let page = "surface-item-dev.test.many-page";
    assert!(shows(cx, window, page));
    assert_eq!(label(cx, window, page), "Board");

    click(cx, window, page);
    wait_until(cx, |cx| shows(cx, window, "surface-title"));
    assert_eq!(selected_of(cx, window, page), Some(true));
    click(cx, window, page);
    wait_until(cx, |cx| !shows(cx, window, "surface-title"));
    assert_eq!(selected_of(cx, window, page), Some(false));
}

#[gpui_kit::test]
fn a_tool_at_the_minimum_window_stays_in_the_list(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    narrow(cx, window);
    let tool = format!("surface-item-{ALPHA}-tool");
    click(cx, window, &tool);
    wait_until(cx, |cx| shows(cx, window, "alpha-tool"));
    assert!(item(&surfaces(cx), ALPHA, "tool").visible);
    assert!(!shows(cx, window, "surface-title"));
}

#[gpui_kit::test]
fn a_row_menu_at_the_minimum_window_opens_in_the_list(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    let id = run_shell(cx);
    wide(cx, window);
    narrow(cx, window);
    click(cx, window, &format!("thread-actions-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
}

#[gpui_kit::test]
fn a_tool_is_reachable_by_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let tool = format!("surface-item-{ALPHA}-tool");
    tab_to(cx, window, &tool);
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "alpha-tool"));
}

pub(in crate::tests) const TINT: &str = "dev.test.tint";

pub(in crate::tests) const TINT_OVERLAY: &str = r##"import { View, div } from "gpui-kit";
import { log } from "kagan/host";
export default class Plugin extends View {
  render() { return ""; }
}
export class Cover extends View {
  init() { log("info", "mounted"); }
  render() { return div().size_full().bg("#ff00ff"); }
}
"##;

#[cfg(unix)]
pub(in crate::tests) const THROWING_OVERLAY: &str = r#"import { View } from "gpui-kit";
export default class Plugin extends View {
  render() { return ""; }
}
export class Cover extends View {
  render() { throw new Error("boom in the overlay"); }
}
"#;

fn set_rail(cx: &mut TestAppContext, plugin: &str, action: RailAction) {
    run(
        cx,
        Op::Plugin(PluginOp::Rail {
            id: PluginId(plugin.into()),
            action,
        }),
    )
    .unwrap();
}

#[gpui_kit::test]
fn a_hidden_rail_icon_is_not_drawn_but_its_tool_still_opens(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let tool = format!("surface-item-{ALPHA}-tool");
    assert!(shows(cx, window, &tool));
    set_rail(cx, ALPHA, RailAction::Hide);
    wait_until(cx, |cx| !shows(cx, window, &tool));
    assert!(shows(cx, window, "skills-rail"));
    open_surface(cx, ALPHA, "tool").unwrap();
    assert!(
        item(&surfaces(cx), ALPHA, "tool").open,
        "{:?}",
        surfaces(cx)
    );
    wait_until(cx, |cx| shows(cx, window, "alpha-tool"));
}

#[gpui_kit::test]
fn settings_shows_a_hidden_icon_again(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let tool = format!("surface-item-{ALPHA}-tool");
    set_rail(cx, ALPHA, RailAction::Hide);
    wait_until(cx, |cx| !shows(cx, window, &tool));
    run(cx, Op::Settings(SettingsOp::Plugins)).unwrap();
    wait_until(cx, |cx| {
        shows(cx, window, &format!("setting-row-rail-hidden-{ALPHA}"))
    });
    click(cx, window, &format!("rail-show-{ALPHA}"));
    crate::tests::kagan::press_key(cx, window, "escape");
    wait_until(cx, |cx| shows(cx, window, &tool));
}

#[gpui_kit::test]
fn right_click_on_a_nav_icon_offers_hide_from_rail(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let tool = format!("surface-item-{ALPHA}-tool");
    right_click(cx, window, &tool);
    wait_until(cx, |cx| shows(cx, window, "rail-hide"));
    click(cx, window, "rail-hide");
    wait_until(cx, |cx| !shows(cx, window, &tool));
}

#[gpui_kit::test]
fn shift_f10_opens_the_rail_menu_and_enter_hides_the_icon(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let tool = format!("surface-item-{ALPHA}-tool");
    tab_to(cx, window, &tool);
    press_key(cx, window, "shift-f10");
    wait_until(cx, |cx| shows(cx, window, "rail-hide"));
    press_key(cx, window, "down");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| !shows(cx, window, &tool));
    assert_eq!(focused_of(cx, window, "sidebar-pane"), Some(true));
}

#[gpui_kit::test]
fn escape_closes_the_rail_menu_and_returns_to_the_icon(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let tool = format!("surface-item-{ALPHA}-tool");
    tab_to(cx, window, &tool);
    press_key(cx, window, "shift-f10");
    wait_until(cx, |cx| shows(cx, window, "rail-hide"));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "rail-hide"));
    assert!(shows(cx, window, &tool));
    assert_eq!(focused_of(cx, window, &tool), Some(true));
}

#[gpui_kit::test]
fn the_menu_key_opens_the_rail_menu_too(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let tool = format!("surface-item-{ALPHA}-tool");
    tab_to(cx, window, &tool);
    press_key(cx, window, "menu");
    wait_until(cx, |cx| shows(cx, window, "rail-hide"));
}
