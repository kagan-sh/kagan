use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext, px};
use kg_domain::{Op, PluginId, PluginOp, RailAction, SettingsOp, SurfaceOp};

use super::{
    PAGES, install_many, install_pages, install_pair, item, narrow, open_surface, run, surfaces,
    tab_to, wide, width_of,
};
use crate::tests::kagan::{
    bounds_of, chord, click, focused_of, label, open_with_plugins_then, present, press_key,
    right_click, run_shell, selected_of, shows, wait_until,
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
    if !shows(cx, window, "plugins-manage") {
        // Past the room the foot has, the puzzle waits in More like every other icon.
        click(cx, window, "rail-more");
        assert!(present(cx, window, "rail-more-plugins-manage"));
    }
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
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| install_pages(data, 1));
    wide(cx, window);
    let page = format!("surface-item-{PAGES}-p0").leak();
    assert!(shows(cx, window, page));
    assert_eq!(label(cx, window, page), "Page 0");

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
    cx.simulate_keystrokes(window, "enter");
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

// C55: a plugin that ships no icon draws its initial, so two plugins never share one glyph.
#[gpui_kit::test]
fn a_plugin_without_an_icon_draws_its_initial(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| install_pages(data, 1));
    wide(cx, window);
    assert_eq!(
        label(cx, window, &format!("surface-item-{PAGES}-p0-initial")),
        "P",
        "the icon-less plugin drew no initial"
    );
    assert!(shows(cx, window, &format!("surface-item-{PAGES}-p0")));
}

// Every icon the foot draws shares one row's top, so a wrap shows as a second y.
fn one_row(cx: &mut TestAppContext, window: AnyWindowHandle, pages: usize) -> bool {
    let top = bounds_of(cx, window, "settings-gear").origin.y;
    let mut ids = vec![
        "add-project".to_owned(),
        "sidebar-list-options".to_owned(),
        "skills-rail".to_owned(),
        "automations-rail".to_owned(),
        "plugins-manage".to_owned(),
    ];
    for index in 0..pages {
        ids.push(format!("surface-item-{PAGES}-p{index}"));
    }
    ids.push("rail-more".to_owned());
    let mut tops = Vec::new();
    for id in ids {
        if shows(cx, window, &id) {
            tops.push(bounds_of(cx, window, &id).origin.y);
        }
    }
    tops.into_iter().all(|y| (y - top).abs() < px(0.5))
}

// U4: the foot is one row at every width and icon count; what does not fit sits behind More.
#[gpui_kit::test]
fn the_foot_keeps_one_row_and_hides_the_rest_behind_more(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| install_pages(data, 15));
    wide(cx, window);
    assert!(one_row(cx, window, 15), "the foot wrapped");
    assert!(shows(cx, window, "settings-gear"), "Settings left the row");
    assert_eq!(
        bounds_of(cx, window, "rail-more").origin.y,
        bounds_of(cx, window, "settings-gear").origin.y,
        "More left the row"
    );
    let hidden = format!("surface-item-{PAGES}-p14");
    assert!(
        !shows(cx, window, &hidden),
        "an icon past the room was drawn"
    );
    click(cx, window, "rail-more");
    assert!(
        present(cx, window, &format!("rail-more-{hidden}")),
        "More does not list the icon it hides"
    );
    click(cx, window, &format!("rail-more-{hidden}"));
    wait_until(cx, |cx| item(&surfaces(cx), PAGES, "p14").open);
}

#[gpui_kit::test]
fn more_opens_from_the_keyboard_and_its_arrows_pick_an_icon(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| install_pages(data, 15));
    wide(cx, window);
    tab_to(cx, window, "rail-more");
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| {
        present(cx, window, &format!("rail-more-surface-item-{PAGES}-p3"))
    });
    cx.simulate_keystrokes(window, "down enter");
    wait_until(cx, |cx| shows(cx, window, "surface-title"));
}

#[gpui_kit::test]
fn the_foot_keeps_one_row_at_the_narrowest_list(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| install_pages(data, 15));
    wide(cx, window);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.resize_left(px(200.), window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        one_row(cx, window, 15),
        "the foot wrapped at the narrowest width"
    );
    assert!(shows(cx, window, "settings-gear"), "Settings left the row");
    assert!(shows(cx, window, "rail-more"), "More left the row");
}

#[gpui_kit::test]
fn thirty_icons_still_leave_one_row_and_a_more_menu(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, |data| install_pages(data, 30));
    wide(cx, window);
    assert!(one_row(cx, window, 30), "the foot wrapped");
    assert!(shows(cx, window, "settings-gear"), "Settings left the row");
    assert!(shows(cx, window, "rail-more"));
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.resize_left(px(200.), window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert!(one_row(cx, window, 30), "the foot wrapped at 200 points");
    assert!(shows(cx, window, "settings-gear"));
    assert!(shows(cx, window, "rail-more"));
}

#[gpui_kit::test]
fn three_icons_stay_reachable_in_one_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| install_pages(data, 3));
    wide(cx, window);
    assert!(one_row(cx, window, 3), "the foot wrapped");
    assert!(shows(cx, window, "settings-gear"), "Settings left the row");
    let icons: Vec<String> = (0..3)
        .map(|index| format!("surface-item-{PAGES}-p{index}"))
        .collect();
    if icons.iter().any(|icon| !shows(cx, window, icon)) {
        click(cx, window, "rail-more");
        for icon in &icons {
            assert!(
                shows(cx, window, icon) || present(cx, window, &format!("rail-more-{icon}")),
                "{icon} is neither in the row nor in More"
            );
        }
    }
}

#[gpui_kit::test]
fn no_plugins_leaves_no_more_icon(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |_| {});
    wide(cx, window);
    assert!(one_row(cx, window, 0), "the foot wrapped");
    assert!(
        !present(cx, window, "rail-more"),
        "More drew with nothing hidden"
    );
}
