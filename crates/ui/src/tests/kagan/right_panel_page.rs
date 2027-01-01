//! A center plugin page keeps the shown thread's right panel tabs beside it, whether or not the
//! manifest declares `"follows": "thread"`.

use std::path::Path;

use gpui::{AnyWindowHandle, Entity, TestAppContext, px, size};
use kg_domain::{PluginId, ThreadId, ThreadStatus};
use serde_json::json;

use super::{
    acp_thread, click, draw_frame, open_panel_menu, open_surface, open_with_plugins_then, present,
    set_preference, show_panels, shows, wait_until,
};
#[cfg(unix)]
use super::{run_shell, with_sh};
use crate::kagan::Kagan;
use crate::tests::plugin::{insert_plugin, plugin};

const PAGES: &str = "dev.test.pages";
const THREAD: &str = "thr_pages";

fn write_pages_plugin(data: &Path) {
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
}

fn install_pages(data: &Path) {
    write_pages_plugin(data);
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
fn a_centre_page_without_follows_keeps_the_threads_right_panel_tabs(cx: &mut TestAppContext) {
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
            shows(cx, window, id),
            "{id} is drawn beside a page without follows"
        );
    }
    click(cx, window, "details-header");
    wait_until(cx, |cx| shows(cx, window, "details-body"));
    click(cx, window, "changes-header");
    wait_until(cx, |cx| shows(cx, window, "changes-body"));
    click(cx, window, "right-tab-browser");
    draw_frame(cx, window);
    assert!(shows(cx, window, "browser"), "the Browser view is drawn");
    assert!(
        cx.update(|cx| kagan.read(cx).browser_shown_for_test()),
        "the Browser page is told to show"
    );

    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| !shows(cx, window, "right-sidebar"));
    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| shows(cx, window, "right-sidebar"));
    for id in ["changes-header", "details-header", "right-tab-browser"] {
        assert!(shows(cx, window, id), "{id} comes back on the open drawer");
    }
}

#[gpui::test]
fn opening_the_panels_on_a_centre_page_shows_the_threads_tabs(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pages);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    set_preference(cx, "main.right-width", json!(470.));
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{THREAD}")));
    click(cx, window, &format!("thread-{THREAD}"));
    assert!(!shows(cx, window, "right-sidebar"));

    open_surface(cx, &PluginId(PAGES.into()), "plain");
    wait_until(cx, |cx| shows(cx, window, "surface-page"));
    draw_frame(cx, window);
    assert!(!shows(cx, window, "right-sidebar"));
    assert_eq!(
        crate::tests::plugin::panels::disabled_of(cx, window, "right-sidebar-toggle"),
        Some(false),
        "the door opens the thread's panels beside a center page"
    );

    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| shows(cx, window, "right-sidebar"));
    for id in ["changes-header", "details-header", "right-tab-add"] {
        assert!(shows(cx, window, id), "{id} is drawn beside the page");
    }
    assert!(
        !shows(cx, window, "right-empty"),
        "the selected thread has tabs, not the empty state"
    );
    click(cx, window, "changes-header");
    wait_until(cx, |cx| shows(cx, window, "changes-body"));
}

#[gpui::test]
fn a_centre_page_keeps_waiting_questions_and_plugin_right_tabs(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pages);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    set_preference(cx, "main.right-width", json!(470.));
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{THREAD}")));
    click(cx, window, &format!("thread-{THREAD}"));
    show_panels(cx, window);
    add_tab(cx, window, "right-add-dev.test.pages-side");
    wait_until(cx, |cx| {
        shows(cx, window, "right-tab-panel-dev.test.pages-side")
    });
    let _asked = cx
        .update(|cx| kg_core::Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    wait_until(cx, |cx| shows(cx, window, "needs-you-header"));

    open_surface(cx, &PluginId(PAGES.into()), "plain");
    wait_until(cx, |cx| shows(cx, window, "surface-page"));
    draw_frame(cx, window);
    let tabs = [
        "needs-you-header",
        "changes-header",
        "details-header",
        "right-tab-panel-dev.test.pages-side",
    ];
    for id in tabs {
        assert!(shows(cx, window, id), "{id} is drawn beside the page");
    }

    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| !shows(cx, window, "right-sidebar"));
    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| shows(cx, window, "right-sidebar"));
    for id in tabs {
        assert!(shows(cx, window, id), "{id} comes back on the open drawer");
    }
}

#[gpui::test]
fn a_centre_page_without_a_thread_shows_a_quiet_empty_panel(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, write_pages_plugin);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    open_surface(cx, &PluginId(PAGES.into()), "plain");
    wait_until(cx, |cx| shows(cx, window, "surface-page"));
    draw_frame(cx, window);

    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| shows(cx, window, "right-sidebar"));
    for id in ["needs-you-header", "changes-header", "details-header"] {
        assert!(!shows(cx, window, id), "{id} has no thread to show");
    }
    assert!(
        shows(cx, window, "right-empty"),
        "the empty panel is an intentional state, not a blank box"
    );
    assert!(
        shows(cx, window, "right-tab-add"),
        "the declared right panel can still be added"
    );
}

#[cfg(unix)]
#[gpui::test]
fn a_terminal_tab_stays_beside_every_centre_page(cx: &mut TestAppContext) {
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
        shows(cx, window, "right-tab-terminal-1"),
        "the terminal stays beside a page without follows"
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
