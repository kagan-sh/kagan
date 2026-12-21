//! A center plugin page declaring `"follows": "thread"` is the shown thread's page, so the right
//! panel keeps its thread tabs beside it; a center page without it leaves them hidden.

use std::path::Path;

use gpui::{AnyWindowHandle, Entity, TestAppContext, px, size};
use kg_domain::{PluginId, ThreadId, ThreadStatus};
use serde_json::json;

use super::{
    acp_thread, chord, click, draw_frame, open_panel_menu, open_surface, open_with_plugins_then,
    present, set_preference, show_panels, shows, wait_until,
};
#[cfg(unix)]
use super::{run_shell, with_sh};
use crate::kagan::Kagan;
use crate::tests::plugin::{insert_plugin, plugin};

const PAGES: &str = "dev.test.pages";
const THREAD: &str = "thr_pages";

fn install_pages(data: &Path) {
    let root = data.join("pages");
    std::fs::create_dir_all(root.join("ui")).unwrap();
    let manifest = json!({
        "id": PAGES,
        "name": "Pages",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "Two center pages and a right panel.",
        "powers": {},
        "ui": {"panels": [
            {"id": "following", "title": "Following", "web": "ui/following.html", "placement": "center", "follows": "thread"},
            {"id": "plain", "title": "Plain", "web": "ui/plain.html", "placement": "center"},
            {"id": "side", "title": "Side", "web": "ui/side.html", "placement": "right", "follows": "thread"}
        ]}
    });
    std::fs::write(root.join("kagan.json"), manifest.to_string()).unwrap();
    std::fs::write(root.join("main.js"), "// @ts-check\n").unwrap();
    std::fs::write(root.join("ui/following.html"), "<p>Following</p>").unwrap();
    std::fs::write(root.join("ui/plain.html"), "<p>Plain</p>").unwrap();
    std::fs::write(root.join("ui/side.html"), "<p>Side</p>").unwrap();
    insert_plugin(
        data,
        &plugin(
            PAGES,
            root,
            json!({"powers": {}, "downloads": {}, "folders": {}}),
        ),
    );
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .put_thread(&acp_thread(
            ThreadId(THREAD.into()),
            "Pages chat",
            ThreadStatus::Idle,
        ))
        .unwrap();
}

fn add_tab(cx: &mut TestAppContext, window: AnyWindowHandle, item: &str) {
    open_panel_menu(cx, window);
    click(cx, window, item);
}

fn thread_with_browser(
    cx: &mut TestAppContext,
) -> (Entity<Kagan>, AnyWindowHandle, tempfile::TempDir) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_pages);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    set_preference(cx, "main.right-width", json!(470.));
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{THREAD}")));
    click(cx, window, &format!("thread-{THREAD}"));
    show_panels(cx, window);
    add_tab(cx, window, "right-add-browser");
    (kagan, window, data)
}

#[gpui::test]
fn a_centre_page_that_follows_the_thread_keeps_its_right_panel_tabs(cx: &mut TestAppContext) {
    let (kagan, window, _data) = thread_with_browser(cx);
    open_surface(cx, &PluginId(PAGES.into()), "following");
    wait_until(cx, |cx| shows(cx, window, "surface-page"));
    assert!(shows(cx, window, "right-sidebar"), "the drawer stays open");

    for id in ["changes", "details", "right-tab-browser"] {
        assert!(
            shows(cx, window, id),
            "{id} is drawn beside the following page"
        );
    }

    click(cx, window, "right-tab-browser");
    draw_frame(cx, window);
    assert!(shows(cx, window, "browser"), "the Browser view is drawn");
    assert!(
        cx.update(|cx| kagan.read(cx).browser_shown_for_test()),
        "the Browser page is told to show"
    );

    click(cx, window, "right-tab-close-browser");
    wait_until(cx, |cx| !shows(cx, window, "right-tab-browser"));
    open_panel_menu(cx, window);
    assert!(present(cx, window, "right-add-browser"));
    assert!(present(cx, window, "right-add-terminal"));
    cx.dispatch_action(window, kg_kit::base::actions::Cancel);
    cx.run_until_parked();
}

#[gpui::test]
fn a_centre_page_without_follows_hides_the_threads_right_panel_tabs(cx: &mut TestAppContext) {
    let (kagan, window, _data) = thread_with_browser(cx);
    open_surface(cx, &PluginId(PAGES.into()), "plain");
    wait_until(cx, |cx| shows(cx, window, "surface-page"));
    draw_frame(cx, window);
    assert!(
        shows(cx, window, "right-sidebar"),
        "the drawer is still open"
    );

    for id in ["changes", "details", "right-tab-browser"] {
        assert!(
            !shows(cx, window, id),
            "{id} stays hidden beside a page without follows"
        );
    }
    assert!(!shows(cx, window, "browser"));
    assert!(
        !cx.update(|cx| kagan.read(cx).browser_shown_for_test()),
        "the Browser page is hidden"
    );
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "right-tab-browser"),
        "toggling the drawer still shows no thread tab"
    );
}

#[cfg(unix)]
#[gpui::test]
fn a_terminal_tab_follows_the_thread_panel_rule(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pages);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    set_preference(cx, "main.right-width", json!(470.));
    with_sh(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    add_tab(cx, window, "right-add-terminal");
    wait_until(cx, |cx| shows(cx, window, "right-tab-terminal-1"));

    open_surface(cx, &PluginId(PAGES.into()), "following");
    wait_until(cx, |cx| shows(cx, window, "surface-page"));
    assert!(
        shows(cx, window, "right-tab-terminal-1"),
        "the terminal is drawn beside the following page"
    );

    open_surface(cx, &PluginId(PAGES.into()), "plain");
    draw_frame(cx, window);
    assert!(
        !shows(cx, window, "right-tab-terminal-1"),
        "the terminal stays hidden beside a page without follows"
    );

    open_surface(cx, &PluginId(PAGES.into()), "following");
    wait_until(cx, |cx| shows(cx, window, "right-tab-terminal-1"));
    click(cx, window, "right-tab-close-terminal-1");
    wait_until(cx, |cx| !shows(cx, window, "right-tab-terminal-1"));
    open_panel_menu(cx, window);
    assert!(present(cx, window, "right-add-terminal"));
    cx.dispatch_action(window, kg_kit::base::actions::Cancel);
    cx.run_until_parked();
}
