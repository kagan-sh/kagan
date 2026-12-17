use std::path::Path;

use gpui::{AnyWindowHandle, AppContext as _, TestAppContext, px, size};
use kg_domain::{Plugin, PluginId, Slot};
use serde_json::json;

use crate::kagan::replace_read;
use crate::tests::kagan::{open_surface, open_with_plugins_then};

const CAP: &str = "dev.test.cap";

fn install(data: &Path) {
    let panels = [
        ("r1", "right", None, true),
        ("r2", "right", None, false),
        ("r3", "right", None, false),
        ("r4", "right", None, false),
        ("r5", "right", None, false),
        ("tool", "left", None, false),
        ("list", "left", Some("threads"), false),
        ("stage", "center", None, false),
    ];
    let declared: Vec<_> = panels
        .iter()
        .map(|(id, placement, replaces, store)| {
            let mut panel = json!({
                "id": id,
                "title": id,
                "web": format!("ui/{id}.html"),
                "placement": placement,
                "store": store,
            });
            if let Some(replaces) = replaces {
                panel["replaces"] = json!(replaces);
            }
            panel
        })
        .collect();
    let root = data.join("cap");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        root.join("kagan.json"),
        json!({
            "id": CAP,
            "name": "Cap",
            "version": "1.0.0",
            "kagan": ">=0.27.0",
            "entry": "main.js",
            "instructions": "Web pages for the live-page cap.",
            "powers": {},
            "ui": { "panels": declared },
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(root.join("main.js"), "// @ts-check\n").unwrap();
    let ui = root.join("ui");
    std::fs::create_dir(&ui).unwrap();
    for (id, ..) in panels {
        std::fs::write(ui.join(format!("{id}.html")), format!("<p>{id}</p>")).unwrap();
    }
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .insert_plugin(&Plugin {
            id: PluginId(CAP.into()),
            source: root.display().to_string(),
            root,
            commit: None,
            enabled: true,
            approved: json!({"powers": {}, "page_store": true}),
            skills: Vec::new(),
            error: None,
            note: None,
            state: None,
        })
        .unwrap();
}

fn slot(panel: &str) -> String {
    format!("panel-{CAP}-{panel}")
}

fn open(cx: &mut TestAppContext, panel: &str) {
    open_surface(cx, &PluginId(CAP.into()), panel);
    cx.run_until_parked();
}

fn seed(cx: &mut TestAppContext, panel: &str, shown: bool) {
    let plugin = PluginId(CAP.into());
    let file = format!("ui/{panel}.html");
    let slot = slot(panel);
    cx.update(|cx| crate::kagan::testing_page(&plugin, panel, &file, &slot, shown, cx));
}

fn seen(cx: &mut TestAppContext, panel: &str, value: u64) {
    let slot = slot(panel);
    assert!(
        cx.update(|cx| crate::kagan::testing_set_seen(&slot, value, cx)),
        "{panel} was not held"
    );
}

fn page(cx: &mut TestAppContext, panel: &str) -> Option<crate::kagan::TestPage> {
    let slot = slot(panel);
    cx.update(|cx| {
        crate::kagan::testing_pages(cx)
            .into_iter()
            .find(|page| page.slot == slot)
    })
}

fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn opened(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let (kagan, window, data) = open_with_plugins_then(cx, install);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let loaded = cx.update(|cx| {
        kg_plugins::PluginHost::global(cx)
            .update(cx, |host, cx| host.load_plugin(&PluginId(CAP.into()), cx))
    });
    cx.foreground_executor().block_test(loaded).unwrap();
    cx.run_until_parked();
    (kagan, window, data)
}

fn live(cx: &mut TestAppContext, panel: &str) -> crate::kagan::TestPage {
    let page = page(cx, panel).unwrap_or_else(|| panic!("{panel} is not held"));
    assert!(page.live, "{panel} is not live");
    page
}

#[gpui::test]
fn four_pages_then_a_fifth_evicts_the_oldest_hidden(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = opened(cx);
    for panel in ["r1", "r2", "r3", "r4"] {
        open(cx, panel);
    }
    for panel in ["r1", "r2", "r3", "r4"] {
        seed(cx, panel, false);
    }
    draw(cx, window);
    for (panel, value) in [
        ("r1", 1_000_000),
        ("r2", 2_000_000),
        ("r3", 3_000_000),
        ("r4", 4_000_000),
    ] {
        seen(cx, panel, value);
    }
    for panel in ["r1", "r2", "r3", "r4"] {
        live(cx, panel);
    }

    open(cx, "r5");
    seed(cx, "r5", false);
    draw(cx, window);

    assert!(page(cx, "r1").is_none(), "the oldest hidden page stayed");
    for panel in ["r2", "r3", "r4", "r5"] {
        live(cx, panel);
    }
    assert_eq!(
        cx.update(|cx| crate::kagan::testing_pages(cx))
            .iter()
            .filter(|page| page.live)
            .count(),
        4
    );
}

#[gpui::test]
fn hidden_eviction_follows_oldest_shown(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = opened(cx);
    for (panel, initial) in [
        ("r1", 4_000_000_000),
        ("r2", 3_000_000_000),
        ("r3", 2_000_000_000),
        ("r4", 1_000_000_000),
    ] {
        open(cx, panel);
        seed(cx, panel, false);
        seen(cx, panel, initial);
        draw(cx, window);
    }
    for panel in ["r1", "r2", "r3", "r4"] {
        live(cx, panel);
    }

    open(cx, "stage");
    seed(cx, "stage", false);
    draw(cx, window);

    assert!(
        page(cx, "r1").is_none(),
        "the page shown longest ago was not evicted"
    );
    for panel in ["r2", "r3", "r4", "stage"] {
        live(cx, panel);
    }
}

#[gpui::test]
fn a_visible_page_and_a_visible_replaced_slot_are_never_evicted(cx: &mut TestAppContext) {
    let (kagan, window, _data) = opened(cx);
    open(cx, "r2");
    open(cx, "r1");
    open(cx, "tool");
    open(cx, "stage");
    let plugin = PluginId(CAP.into());
    let _ = cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            replace_read::choose(kagan, Slot::Threads, plugin, window, cx);
        });
    });
    for panel in ["r1", "tool", "list", "stage"] {
        seed(cx, panel, false);
    }
    draw(cx, window);
    for panel in ["r1", "tool", "list", "stage"] {
        assert_eq!(live(cx, panel).shown, Some(true), "{panel} is not drawn");
    }

    seed(cx, "r2", false);
    for (panel, value) in [
        ("r1", 100_000),
        ("list", 200_000),
        ("tool", 300_000),
        ("stage", 400_000),
        ("r2", 1_000_000),
    ] {
        seen(cx, panel, value);
    }
    draw(cx, window);

    assert!(
        page(cx, "r2").is_none(),
        "the hidden page was not the one evicted"
    );
    for panel in ["r1", "tool", "list", "stage"] {
        assert_eq!(live(cx, panel).shown, Some(true), "{panel} was evicted");
    }
}

#[gpui::test]
fn an_evicted_page_rebuilds_from_its_html_with_the_same_store_id(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = opened(cx);
    let plugin = PluginId(CAP.into());
    let plugin_data = cx.update(|cx| {
        kg_plugins::PluginHost::global(cx)
            .read(cx)
            .plugin_data(&plugin)
    });
    let store = kg_plugins::keep_store(&plugin_data, "r1").expect("store id");
    for panel in ["r1", "r2", "r3", "r4"] {
        open(cx, panel);
        seed(cx, panel, false);
    }
    draw(cx, window);
    for (panel, value) in [
        ("r1", 1_000_000),
        ("r2", 2_000_000),
        ("r3", 3_000_000),
        ("r4", 4_000_000),
    ] {
        seen(cx, panel, value);
    }
    open(cx, "r5");
    seed(cx, "r5", false);
    draw(cx, window);
    assert!(page(cx, "r1").is_none(), "the oldest hidden page stayed");
    assert_eq!(
        kg_plugins::keep_store(&plugin_data, "r1").expect("store id"),
        store
    );

    open(cx, "r1");
    draw(cx, window);
    let rebuilt = page(cx, "r1").expect("the evicted page was not rebuilt");
    assert_eq!(rebuilt.file, "ui/r1.html");
    assert!(!rebuilt.view, "a test window cannot build a real web view");
    assert!(rebuilt.note.is_some(), "the rebuild was not attempted");
    assert_eq!(
        kg_plugins::keep_store(&plugin_data, "r1").expect("store id"),
        store,
        "the rebuilt page got a different store id"
    );
}

#[gpui::test]
fn failed_pages_do_not_take_live_slots(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = opened(cx);
    open(cx, "r2");
    open(cx, "r1");
    open(cx, "r3");
    open(cx, "tool");
    open(cx, "stage");
    for panel in ["r1", "r2", "tool", "stage"] {
        seed(cx, panel, false);
    }
    draw(cx, window);
    let failed = page(cx, "r3").expect("the failed page is held");
    assert!(!failed.view && !failed.live && failed.note.is_some());

    for (panel, value) in [
        ("r1", 100_000),
        ("r2", 200_000),
        ("tool", 300_000),
        ("stage", 400_000),
        ("r3", 1_000_000),
    ] {
        if page(cx, panel).is_some() {
            seen(cx, panel, value);
        }
    }
    draw(cx, window);
    for panel in ["r1", "r2", "tool", "stage"] {
        live(cx, panel);
    }
    assert!(page(cx, "r3").is_some(), "the failed page was dropped");

    open(cx, "r4");
    seed(cx, "r4", false);
    draw(cx, window);
    assert!(
        page(cx, "r1").is_none(),
        "the fifth live page evicted nothing"
    );
    for panel in ["r2", "tool", "stage", "r4"] {
        live(cx, panel);
    }
    let still_failed = page(cx, "r3").expect("the failed page stays");
    assert!(!still_failed.live && still_failed.note.is_some());
}

#[gpui::test]
fn a_stopped_page_is_rebuilt_only_once(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = opened(cx);
    open(cx, "r1");
    let plugin = PluginId(CAP.into());
    let slot_id = slot("r1");
    cx.update(|cx| {
        crate::kagan::testing_page_retried(&plugin, "r1", "ui/r1.html", &slot_id, true, false, cx);
    });
    draw(cx, window);
    let first = page(cx, "r1").expect("page held");
    assert!(!first.retried);
    assert!(cx.update(|cx| crate::kagan::page_failed(&plugin, "r1", cx)));
    cx.run_until_parked();
    draw(cx, window);
    let rebuilt = page(cx, "r1").expect("page still held");
    assert!(
        rebuilt.retried,
        "the first stop did not rebuild the page once"
    );
    cx.update(|cx| {
        crate::kagan::testing_page_retried(&plugin, "r1", "ui/r1.html", &slot_id, true, true, cx);
    });
    draw(cx, window);
    assert!(cx.update(|cx| crate::kagan::page_failed(&plugin, "r1", cx)));
    cx.run_until_parked();
    draw(cx, window);
    let stopped = page(cx, "r1").expect("page still held");
    assert!(stopped.retried);
    assert!(stopped.note.is_some(), "a second stop had no note to show");
}
