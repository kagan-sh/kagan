use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext, px, size};
use kg_domain::{Op, PluginId, PluginOp, RailAction};

use super::{
    PAGES, height_of, install_many, install_pages, install_pair, item, narrow, open_surface, run,
    surfaces, tab_to, wide,
};
use crate::tests::kagan::{
    bounds_of, chord, click, focused_of, hint_of, label, open_manage_plugins,
    open_with_plugins_then, present, press_key, right_click, ringed_with, run_shell, selected_of,
    shows, value_of, wait_until,
};

const ALPHA: &str = "dev.test.alpha";
const BETA: &str = "dev.test.beta";

fn open_shelf(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click(cx, window, "plugins-door");
    wait_until(cx, |cx| shows(cx, window, "plugins-shelf"));
}

fn tool() -> String {
    format!("surface-item-{ALPHA}-tool")
}

#[gpui_kit::test]
fn the_shelf_row_switches_between_its_tool_and_the_threads(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_shelf(cx, window);
    click(cx, window, &tool());
    assert!(
        item(&surfaces(cx), ALPHA, "tool").open,
        "{:?}",
        surfaces(cx)
    );
    wait_until(cx, |cx| shows(cx, window, "alpha-tool"));
    assert!(shows(cx, window, "project-prj_kagan"));
    open_shelf(cx, window);
    click(cx, window, &tool());
    wait_until(cx, |cx| shows(cx, window, "project-prj_kagan"));
    assert!(!shows(cx, window, "alpha-tool"));
}

#[gpui_kit::test]
fn a_shelf_row_names_its_plugin_and_its_kind(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_shelf(cx, window);
    let tool = tool();
    assert!((height_of(cx, window, &tool) - 28.).abs() < 0.5);
    assert_eq!(label(cx, window, &tool), "Alpha tool");
    assert_eq!(
        value_of(cx, window, &tool).as_deref(),
        Some("Tool in dev.test.alpha")
    );
    assert_eq!(
        value_of(cx, window, &format!("surface-item-{ALPHA}-page")).as_deref(),
        Some("Page in dev.test.alpha")
    );
    assert_eq!(
        hint_of(cx, window, &tool).as_deref(),
        Some("Alpha tool in Alpha"),
        "a row's tooltip does not name its plugin"
    );

    // One plugin's tools and pages sit together, in the plugin's own order.
    let alpha_page = format!("surface-item-{ALPHA}-page");
    let beta_tool = format!("surface-item-{BETA}-tool");
    let beta_page = format!("surface-item-{BETA}-page");
    let top = |cx: &mut TestAppContext, id: &str| f32::from(bounds_of(cx, window, id).origin.y);
    assert!(
        top(cx, &tool) < top(cx, &alpha_page) && top(cx, &alpha_page) < top(cx, &beta_tool),
        "the shelf lists every tool before every page"
    );
    assert!(
        top(cx, &beta_tool) < top(cx, &beta_page),
        "the second plugin's page is not under its own tool"
    );
}

#[gpui_kit::test]
fn the_shelf_lists_every_door_and_scrolls(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| install_pages(data, 15));
    wide(cx, window);
    open_shelf(cx, window);
    assert_eq!(
        value_of(cx, window, "plugins-door").as_deref(),
        Some("15 doors")
    );
    let first = format!("surface-item-{PAGES}-p0");
    let last = format!("surface-item-{PAGES}-p14");
    assert!(shows(cx, window, &first), "the first row is not drawn");
    assert!(
        !shows(cx, window, &last),
        "a row past the eight-row cap is drawn"
    );
    for _ in 0..14 {
        press_key(cx, window, "down");
    }
    assert!(
        shows(cx, window, &last),
        "the cursor did not scroll to the last row"
    );
    assert!(
        shows(cx, window, "plugins-manage"),
        "Manage plugins left the shelf"
    );
}

// Every plugin's left tool is one row, however many tools it declares, and each page its own.
#[gpui_kit::test]
fn a_plugin_with_many_tools_gets_one_door_and_one_row_per_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_many);
    wide(cx, window);
    open_shelf(cx, window);
    assert_eq!(
        value_of(cx, window, "plugins-door").as_deref(),
        Some("2 doors")
    );
    assert!(shows(cx, window, "surface-item-dev.test.many-t0"));
    assert!(!present(cx, window, "surface-item-dev.test.many-t1"));
    assert!(shows(cx, window, "surface-item-dev.test.many-page"));
}

// The foot is one room's width of door at every plugin count and every list width.
#[gpui_kit::test]
fn the_foot_keeps_one_line_at_every_count_and_width(cx: &mut TestAppContext) {
    let heights = foot_heights(cx, 0);
    for count in [3, 30, 100] {
        let measured = foot_heights(cx, count);
        assert_eq!(
            measured, heights,
            "{count} plugins changed the foot's height: {measured:?} against {heights:?}"
        );
    }
}

fn foot_heights(cx: &mut TestAppContext, count: usize) -> Vec<f32> {
    let (kagan, window, _data) = match count {
        0 => open_with_plugins_then(cx, |_| {}),
        _ => open_with_plugins_then(cx, |data| install_pages(data, count)),
    };
    wide(cx, window);
    let mut heights = Vec::new();
    for width in [200., 256., 400.] {
        cx.update_window(window, |_, window, cx| {
            kagan.update(cx, |kagan, cx| kagan.resize_left(px(width), window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        let height = height_of(cx, window, "sidebar-doors");
        assert!(
            (height - 32.).abs() < 0.5,
            "the doors line is {height} points at {width} with {count} plugins"
        );
        assert_eq!(
            bounds_of(cx, window, "kagan-door").origin.y,
            bounds_of(cx, window, "plugins-door").origin.y,
            "a door left the line at {width} with {count} plugins"
        );
        heights.push(height_of(cx, window, "sidebar-foot"));
    }
    let _ = kagan;
    heights
}

#[gpui_kit::test]
fn zero_plugins_says_so_and_keeps_manage(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |_| {});
    wide(cx, window);
    assert_eq!(value_of(cx, window, "plugins-door"), None);
    open_shelf(cx, window);
    assert_eq!(
        value_of(cx, window, "plugins-shelf-empty").as_deref(),
        Some("No plugins yet.")
    );
    assert_eq!(
        value_of(cx, window, "plugins-shelf").as_deref(),
        Some("1"),
        "the footer is a row the cursor can stand on"
    );
    assert_eq!(selected_of(cx, window, "plugins-manage"), Some(true));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "settings-page"));
    assert!(
        shows(cx, window, "installed-empty"),
        "Enter on the footer did not open Settings → Installed"
    );
}

#[gpui_kit::test]
fn a_plugin_without_an_icon_draws_its_initial(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| install_pages(data, 1));
    wide(cx, window);
    open_shelf(cx, window);
    assert_eq!(
        label(cx, window, &format!("surface-item-{PAGES}-p0-initial")),
        "P",
        "the icon-less plugin drew no initial"
    );
}

#[gpui_kit::test]
fn a_hidden_door_leaves_the_shelf_but_its_tool_still_opens(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    set_rail(cx, ALPHA, RailAction::Hide);
    open_shelf(cx, window);
    assert!(!present(cx, window, &tool()));
    open_surface(cx, ALPHA, "tool").unwrap();
    assert!(
        item(&surfaces(cx), ALPHA, "tool").open,
        "{:?}",
        surfaces(cx)
    );
    wait_until(cx, |cx| shows(cx, window, "alpha-tool"));
}

#[gpui_kit::test]
fn settings_shows_a_hidden_door_again(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    set_rail(cx, ALPHA, RailAction::Hide);
    open_manage_plugins(cx, window);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("setting-row-rail-hidden-{ALPHA}"))
    });
    click(cx, window, &format!("rail-show-{ALPHA}"));
    press_key(cx, window, "escape");
    open_shelf(cx, window);
    wait_until(cx, |cx| present(cx, window, &tool()));
}

#[gpui_kit::test]
fn right_click_on_a_shelf_row_offers_hide_from_the_shelf(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_shelf(cx, window);
    right_click(cx, window, &tool());
    wait_until(cx, |cx| shows(cx, window, "rail-hide"));
    click(cx, window, "rail-hide");
    wait_until(cx, |cx| !shows(cx, window, "plugins-shelf"));
    assert!(!present(cx, window, &tool()));
}

#[gpui_kit::test]
fn shift_f10_hides_the_cursor_row_and_moves_focus_to_the_list(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_shelf(cx, window);
    press_key(cx, window, "shift-f10");
    wait_until(cx, |cx| shows(cx, window, "rail-hide"));
    press_key(cx, window, "down");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| !present(cx, window, &tool()));
    assert_eq!(focused_of(cx, window, "sidebar-pane"), Some(true));
}

#[gpui_kit::test]
fn escape_closes_the_shelf_and_returns_to_the_door(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_shelf(cx, window);
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "plugins-shelf"));
    assert_eq!(focused_of(cx, window, "plugins-door"), Some(true));
}

#[gpui_kit::test]
fn the_menu_key_opens_the_rows_own_menu(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_shelf(cx, window);
    press_key(cx, window, "menu");
    wait_until(cx, |cx| shows(cx, window, "rail-hide"));
}

#[gpui_kit::test]
fn a_click_outside_closes_the_shelf(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_shelf(cx, window);
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| !shows(cx, window, "plugins-shelf"));
}

#[gpui_kit::test]
fn the_shelf_stays_inside_a_short_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| install_pages(data, 30));
    wide(cx, window);
    cx.simulate_window_resize(window, size(px(696.), px(360.)));
    cx.run_until_parked();
    open_shelf(cx, window);
    let shelf = bounds_of(cx, window, "plugins-shelf");
    assert!(
        shelf.origin.y >= px(0.),
        "the shelf starts above the window"
    );
    assert!(
        shelf.bottom() <= px(360.),
        "the shelf runs past the window's bottom: {shelf:?}"
    );
}

#[gpui_kit::test]
fn the_shelf_is_reachable_from_the_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    tab_to(cx, window, "add-project");
    tab_to(cx, window, "kagan-door");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "kagan-menu"));
    press_key(cx, window, "escape");
    tab_to(cx, window, "plugins-door");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "plugins-shelf"));
}

// The ring marks the door the keyboard is on, not the list that contains both doors.
#[gpui_kit::test]
fn the_doors_ring_only_for_the_keyboard(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    let ring = cx.update(|cx| cx.theme().ring);
    assert_eq!(
        focused_of(cx, window, "sidebar-pane"),
        Some(true),
        "the list does not hold the keyboard at rest"
    );
    assert!(
        !ringed_with(cx, window, "kagan-door", ring),
        "the kagan door rings while the list has the keyboard"
    );
    assert!(
        !ringed_with(cx, window, "plugins-door", ring),
        "the plugins door rings while the list has the keyboard"
    );
    for _ in 0..40 {
        if focused_of(cx, window, "plugins-door") == Some(true) {
            break;
        }
        press_key(cx, window, "tab");
    }
    assert_eq!(
        focused_of(cx, window, "plugins-door"),
        Some(true),
        "Tab never reached the plugins door"
    );
    assert!(
        ringed_with(cx, window, "plugins-door", ring),
        "the keyboard's door draws no ring"
    );
}

// Manage plugins… is the cursor's last row: Down reaches it, Enter opens Settings → Installed.
#[gpui_kit::test]
fn the_shelf_footer_opens_settings(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    open_shelf(cx, window);
    for _ in 0..8 {
        if selected_of(cx, window, "plugins-manage") == Some(true) {
            break;
        }
        press_key(cx, window, "down");
    }
    assert_eq!(
        selected_of(cx, window, "plugins-manage"),
        Some(true),
        "the footer never became the cursor row"
    );
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "setting-row-install"));
}

#[gpui_kit::test]
fn each_door_is_also_a_row_in_the_command_list(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    cx.simulate_keystrokes(window, &chord("OpenCommandList"));
    wait_until(cx, |cx| shows(cx, window, "command-list"));
    cx.simulate_input(window, "alpha tool");
    cx.run_until_parked();
    let row = format!("command-open-surface-item-{ALPHA}-tool");
    assert!(shows(cx, window, &row), "the door has no command row");
    assert_eq!(label(cx, window, &row), "Open Alpha tool");
}

#[gpui_kit::test]
fn a_tool_at_the_minimum_window_stays_in_the_list(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    wide(cx, window);
    narrow(cx, window);
    open_surface(cx, ALPHA, "tool").unwrap();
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
