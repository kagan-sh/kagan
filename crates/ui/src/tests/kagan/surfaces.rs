use gpui::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, PluginId};

use kg_plugins::PluginHost;

use super::{PAGE, PAGE_FRAME, open_with_plugins, shows, wait_until};

#[gpui::test]
fn reloading_a_plugin_mounts_its_panel_again(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins(cx, true);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let id = PluginId(PAGE.into());
    let opened = cx.update(|cx| {
        Workspace::dispatch(
            Op::Surface(kg_domain::SurfaceOp::Open {
                plugin: id.clone(),
                id: "page".into(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(opened).unwrap();
    wait_until(cx, |cx| shows(cx, window, "panel-dev.test.page-page-body"));
    let before = cx
        .update(|cx| PluginHost::global(cx).read(cx).generation(&id))
        .expect("the page plugin has loaded");

    super::plugins::reload_plugin(cx, &id);

    let after = cx
        .update(|cx| PluginHost::global(cx).read(cx).generation(&id))
        .expect("the page plugin is still loaded");
    assert!(after > before, "the reload did not load the plugin again");
    wait_until(cx, |cx| shows(cx, window, "panel-dev.test.page-page-body"));
    assert!(!shows(cx, window, PAGE_FRAME));
}

pub(in crate::tests) fn observed_label(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> Option<String> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .and_then(|element| element.label.as_deref().map(str::to_owned))
    })
    .unwrap()
}

/// A click through the driver, as `kg ui click` sends it.
pub(in crate::tests) fn click_through_driver(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
    within: Option<&str>,
) -> Result<(), OpError> {
    let within = within.map(|within| ElementId::Name(within.to_owned().into()));
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click_within(
            window,
            &ElementId::Name(name.to_owned().into()),
            within.as_ref(),
            cx,
        )
    })
    .unwrap()
}

pub(in crate::tests) fn run_op(cx: &mut TestAppContext, op: Op) -> OpResult {
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    cx.foreground_executor().block_test(task).unwrap()
}

pub(in crate::tests) fn open_surface(cx: &mut TestAppContext, plugin: &PluginId, id: &str) {
    let opened = cx.update(|cx| {
        Workspace::dispatch(
            Op::Surface(kg_domain::SurfaceOp::Open {
                plugin: plugin.clone(),
                id: id.into(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(opened).unwrap();
}

#[gpui::test]
fn replacement_panels_are_excluded_from_declared_surfaces(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = super::plugins::open_with_plugins_then(cx, |data| {
        let root = data.join("kanban");
        std::fs::create_dir_all(root.join("ui")).unwrap();
        std::fs::write(root.join("ui/board.html"), "<p>board</p>").unwrap();
        std::fs::write(root.join("ui/list.html"), "<p>list</p>").unwrap();
        let manifest = serde_json::json!({
            "id": "dev.test.kanban",
            "name": "Kanban",
            "version": "0.1.0",
            "kagan": ">=0.27.0",
            "entry": "main.js",
            "ui": {
                "panels": [
                    {
                        "id": "board",
                        "title": "Board",
                        "web": "ui/board.html",
                        "placement": "center"
                    },
                    {
                        "id": "list",
                        "title": "Ticket list",
                        "web": "ui/list.html",
                        "placement": "left",
                        "replaces": "threads"
                    }
                ]
            }
        });
        crate::tests::plugin::write_plugin(data, "kanban", &manifest, "");
    });
    let OpResult::Surfaces(surfaces) = run_op(cx, Op::Surface(kg_domain::SurfaceOp::List)) else {
        panic!("expected surface list");
    };
    let ids: Vec<&str> = surfaces
        .iter()
        .filter(|surface| surface.plugin.0 == "dev.test.kanban")
        .map(|surface| surface.id.as_str())
        .collect();
    assert_eq!(ids, ["board"]);
}

#[gpui::test]
fn closing_a_footer_surface_keeps_its_web_page_warm(cx: &mut TestAppContext) {
    let (kagan, window, _data) = super::plugins::open_with_plugins_then(cx, |data| {
        let root = data.join("usage");
        std::fs::create_dir_all(root.join("ui")).unwrap();
        std::fs::write(root.join("ui/index.html"), "<p>usage</p>").unwrap();
        let manifest = serde_json::json!({
            "id": "dev.test.usage",
            "name": "Usage",
            "version": "0.1.0",
            "kagan": ">=0.27.0",
            "entry": "main.js",
            "ui": {
                "panels": [
                    {
                        "id": "usage",
                        "title": "Usage",
                        "web": "ui/index.html",
                        "placement": "footer"
                    }
                ]
            }
        });
        crate::tests::plugin::write_plugin(data, "usage", &manifest, "");
    });
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let plugin = PluginId("dev.test.usage".into());
    let slot_id = format!("panel-{}-usage", plugin.0);
    open_surface(cx, &plugin, "usage");
    wait_until(cx, |cx| shows(cx, window, "surface-footer-close"));
    cx.update(|cx| {
        crate::kagan::web_panel::testing_page(
            &plugin,
            "usage",
            "ui/index.html",
            &slot_id,
            true,
            cx,
        );
    });
    assert!(cx.update(|cx| crate::kagan::web_panel::page_held(&slot_id, cx)));

    click_through_driver(cx, window, "surface-footer-close", None).unwrap();
    wait_until(cx, |cx| !shows(cx, window, "surface-footer-close"));
    cx.update(|cx| {
        kagan.update(cx, |kagan, cx| {
            crate::kagan::web_panel::sync(kagan, cx);
        });
    });
    assert!(
        cx.update(|cx| crate::kagan::web_panel::page_held(&slot_id, cx)),
        "closing a footer popover should hide rather than evict its web page"
    );
}
