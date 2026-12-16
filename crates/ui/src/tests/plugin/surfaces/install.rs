use std::path::Path;

use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{Op, OpError, OpResult, Plugin, PluginId, SurfaceItem, SurfaceOp};
use serde_json::json;

pub(in crate::tests) const ALPHA: &str = "dev.test.alpha";
pub(in crate::tests) const BETA: &str = "dev.test.beta";
pub(in crate::tests) const BLANK: &str = "dev.test.blank";
pub(in crate::tests) const PAGES: &str = "dev.test.pages";

fn web_source() -> &'static str {
    "import { View } from \"gpui-kit\";\nexport default class Plugin extends View {\n  render() { return \"\"; }\n}\n"
}

pub(in crate::tests) fn install_many(data: &Path) {
    let mut panels = Vec::new();
    for index in 0..12 {
        panels.push(json!({
            "id": format!("t{index}"),
            "title": format!("Tool {index}"),
            "web": format!("ui/t{index}.html"),
            "placement": "left"
        }));
    }
    panels.push(json!({
        "id": "page",
        "title": "Board",
        "web": "ui/page.html",
        "placement": "center"
    }));
    install_web(data, "many", "dev.test.many", "Many", json!(panels));
}

pub(in crate::tests) fn install_pages(data: &Path, count: usize) {
    let panels: Vec<_> = (0..count)
        .map(|index| {
            json!({
                "id": format!("p{index}"),
                "title": format!("Page {index}"),
                "web": format!("ui/p{index}.html"),
                "placement": "center"
            })
        })
        .collect();
    install_web(data, "pages", PAGES, "Pages", json!(panels));
}

pub(in crate::tests) fn install_pair(data: &Path) {
    install_web(
        data,
        "alpha",
        ALPHA,
        "Alpha",
        json!([
            {"id": "tool", "title": "Alpha tool", "web": "ui/tool.html", "placement": "left"},
            {"id": "page", "title": "Alpha page", "web": "ui/page.html", "placement": "center"},
            {"id": "side", "title": "Alpha side", "web": "ui/side.html", "placement": "right"}
        ]),
    );
    install_web(
        data,
        "beta",
        BETA,
        "Beta",
        json!([
            {"id": "tool", "title": "Beta tool", "web": "ui/tool.html", "placement": "left"},
            {"id": "page", "title": "Beta page", "web": "ui/page.html", "placement": "center"}
        ]),
    );
}

pub(in crate::tests) fn install_blank(data: &Path) {
    install_web(
        data,
        "blank",
        BLANK,
        "Blank",
        json!([
            {"id": "tool", "title": "Blank tool", "web": "ui/tool.html", "placement": "left"},
            {"id": "side", "title": "Blank side", "web": "ui/side.html", "placement": "right"},
            {"id": "page", "title": "Blank page", "web": "ui/page.html", "placement": "center"}
        ]),
    );
}

fn install_web(data: &Path, folder: &str, id: &str, name: &str, panels: serde_json::Value) {
    let root = data.join(folder);
    for panel in panels.as_array().into_iter().flatten() {
        if let Some(web) = panel["web"].as_str() {
            let path = root.join(web);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, format!("<p>{id}</p>")).unwrap();
        }
    }
    let manifest = manifest(id, name, panels, false);
    write_plugin(data, folder, id, &manifest, web_source());
}

pub(in crate::tests) fn manifest(
    id: &str,
    name: &str,
    panels: serde_json::Value,
    command: bool,
) -> serde_json::Value {
    let mut value = json!({
        "id": id,
        "name": name,
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "A surface fixture.",
        "powers": {},
        "ui": {}
    });
    value["ui"]["panels"] = panels;
    if command {
        value["commands"] = json!([{ "id": "open", "title": "Open", "when": "always" }]);
    }
    value
}

pub(in crate::tests) fn write_plugin(
    data: &Path,
    folder: &str,
    id: &str,
    manifest: &serde_json::Value,
    entry: &str,
) {
    let root = data.join(folder);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("kagan.json"), manifest.to_string()).unwrap();
    std::fs::write(root.join("main.js"), entry).unwrap();
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .insert_plugin(&Plugin {
            id: PluginId(id.into()),
            source: root.display().to_string(),
            root,
            commit: None,
            enabled: true,
            approved: json!({"powers": {}, "downloads": {}, "folders": {}}),
            skills: Vec::new(),
            error: None,
            state: None,
        })
        .unwrap();
}

pub(in crate::tests) fn wide(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
}

pub(in crate::tests) fn run(cx: &mut TestAppContext, op: Op) -> Result<OpResult, OpError> {
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    cx.foreground_executor().block_test(task)
}

pub(in crate::tests) fn open_surface(
    cx: &mut TestAppContext,
    plugin: &str,
    id: &str,
) -> Result<OpResult, OpError> {
    run(
        cx,
        Op::Surface(SurfaceOp::Open {
            plugin: PluginId(plugin.into()),
            id: id.into(),
        }),
    )
}

pub(in crate::tests) fn close_surface(
    cx: &mut TestAppContext,
    plugin: &str,
    id: &str,
) -> Result<OpResult, OpError> {
    run(
        cx,
        Op::Surface(SurfaceOp::Close {
            plugin: PluginId(plugin.into()),
            id: id.into(),
        }),
    )
}

pub(in crate::tests) fn surfaces(cx: &mut TestAppContext) -> Vec<SurfaceItem> {
    match run(cx, Op::Surface(SurfaceOp::List)).unwrap() {
        OpResult::Surfaces(items) => items,
        other => panic!("{other:?}"),
    }
}

pub(in crate::tests) fn item<'a>(
    items: &'a [SurfaceItem],
    plugin: &str,
    id: &str,
) -> &'a SurfaceItem {
    items
        .iter()
        .find(|item| item.plugin.0 == plugin && item.id == id)
        .unwrap_or_else(|| panic!("{plugin} {id} missing from {items:?}"))
}

pub(in crate::tests) fn body(plugin: &str, id: &str) -> String {
    format!("panel-{plugin}-{id}-body")
}

pub(in crate::tests) fn width_of(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> f32 {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .map_or(0., |element| f32::from(element.bounds.size.width))
    })
    .unwrap()
}

pub(in crate::tests) fn height_of(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> f32 {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .map_or(0., |element| f32::from(element.bounds.size.height))
    })
    .unwrap()
}
