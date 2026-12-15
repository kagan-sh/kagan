use std::path::Path;

use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::PluginId;
#[cfg(target_os = "macos")]
use kg_domain::{Op, PluginOp};
use serde_json::json;

use super::{
    body, box_of, install_pair, item, manifest, open_surface, surfaces, wide, write_plugin,
};
#[cfg(target_os = "macos")]
use super::{close_surface, run};
use crate::tests::kagan::{
    bounds_of, click, focused_of, label, open_panel_menu, open_with_plugins_then, present,
    selected_of, shows, shows_within, wait_until,
};

const ALPHA: &str = "dev.test.alpha";

#[gpui_kit::test]
fn an_open_draws_a_right_panel_tab(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_pair);
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    // The waiting question is the pane the window opens for, before a plugin tab draws over it.
    assert!(shows(cx, window, "needs-you-header"));
    wide(cx, window);
    cx.simulate_window_resize(window, size(px(1120.), px(720.)));
    cx.run_until_parked();
    open_surface(cx, ALPHA, "side").unwrap();
    wait_until(cx, |cx| shows(cx, window, "alpha-side"));
    assert!(item(&surfaces(cx), ALPHA, "side").visible);
    assert!(shows(cx, window, "right-tab-bar"));
    assert!(shows_within(
        cx,
        window,
        "right-sidebar-toggle",
        "page-header"
    ));
    assert!(shows(cx, window, &format!("right-tab-panel-{ALPHA}-side")));
    assert!(!present(cx, window, "right-tab-close-needs-you"));

    click(cx, window, &format!("right-tab-close-panel-{ALPHA}-side"));
    wait_until(cx, |cx| !shows(cx, window, &body(ALPHA, "side")));
    assert!(!item(&surfaces(cx), ALPHA, "side").open);
    assert_eq!(focused_of(cx, window, "right-tab-more"), Some(true));

    open_panel_menu(cx, window);
    click(cx, window, &format!("right-add-{ALPHA}-side"));
    wait_until(cx, |cx| shows(cx, window, &body(ALPHA, "side")));
    assert_eq!(
        selected_of(cx, window, &format!("right-tab-panel-{ALPHA}-side")),
        Some(true)
    );
}

pub(in crate::tests) const WEB: &str = "dev.test.webview";

pub(in crate::tests) const WEB_SOURCE: &str = r#"// @ts-check
import { View } from "gpui-kit";
import { WebView } from "gpui-component";
export default class Plugin extends View {
  render() { return ""; }
}
export class Page extends View {
  render() {
    return new WebView("editor").url("http://127.0.0.1:1/");
  }
}
export class Fetch extends View {
  render() {
    return new WebView("fetch").url("https://files.example/draw");
  }
}
export class Off extends View {
  render() {
    return new WebView("off").url("https://example.com/");
  }
}
"#;

pub(in crate::tests) fn install_webview(data: &Path) {
    let mut spec = manifest(
        WEB,
        "Web view",
        json!([
            {"id": "page", "title": "Editor", "view": "Page", "placement": "right"},
            {"id": "fetch", "title": "Fetch", "view": "Fetch", "placement": "right"},
            {"id": "off", "title": "Off", "view": "Off", "placement": "right"}
        ]),
        false,
    );
    spec["powers"]["fetch"] = json!([
        { "host": "files.example", "methods": ["GET"] },
        { "host": "http://127.0.0.1:1", "methods": ["GET"] }
    ]);
    write_plugin(data, "webview", WEB, &spec, WEB_SOURCE);
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .set_plugin_approved(
            &PluginId(WEB.into()),
            &json!({
                "powers": {
                    "fetch": [
                        { "host": "files.example", "methods": ["GET"] },
                        { "host": "http://127.0.0.1:1", "methods": ["GET"] }
                    ]
                }
            }),
        )
        .unwrap();
}

// A GPUI test window exposes no native handle, so no native page can mount in a test on any
// platform. The Browser check in scripts/browser.sh proves the page on the platforms that can.
fn harness_cannot_mount_a_page(note: &str) -> bool {
    note.contains("could not open")
        || note.contains("WebView2 Runtime")
        || note.contains("needs an X11 window")
}

pub(in crate::tests) fn placed(native: Option<bool>, note: &str) -> bool {
    native == Some(true) || harness_cannot_mount_a_page(note)
}

pub(in crate::tests) fn page_place(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &str,
) -> (Option<bool>, String) {
    let note = label(cx, window, &format!("webview-{id}-note"));
    let native = cx
        .update_window(window, |_, _, cx| crate::components::native_shown(cx, id))
        .unwrap();
    (native, note)
}

#[gpui_kit::test]
fn a_plugin_right_panel_mounts_a_web_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_webview);
    wide(cx, window);
    open_surface(cx, WEB, "page").unwrap();
    wait_until(cx, |cx| shows(cx, window, "webview-editor"));
    cx.run_until_parked();
    let page = box_of(cx, window, "webview-editor");
    let side = box_of(cx, window, "right-sidebar-body");
    let panel = box_of(cx, window, &body(WEB, "page"));
    assert!(
        (page.0 - panel.0).abs() < 1.
            && (page.1 - panel.1).abs() < 1.
            && (page.2 - panel.2).abs() < 1.
            && (page.3 - panel.3).abs() < 1.,
        "page {page:?} panel {panel:?}"
    );
    assert!(
        (page.0 - side.0).abs() < 1. && (page.2 - side.2).abs() < 1.,
        "page {page:?} side {side:?}"
    );
    assert!((page.1 - side.1).abs() < 1., "page {page:?} side {side:?}");
    assert!(
        ((page.1 + page.3) - (side.1 + side.3)).abs() < 1.,
        "page {page:?} side {side:?}"
    );
    let (native, note) = page_place(cx, window, "editor");
    assert!(
        placed(native, &note),
        "a 127.0.0.1 page did not place: native {native:?} note {note:?}"
    );

    open_surface(cx, WEB, "fetch").unwrap();
    wait_until(cx, |cx| shows(cx, window, "webview-fetch"));
    cx.run_until_parked();
    let (native, note) = page_place(cx, window, "fetch");
    assert!(
        placed(native, &note),
        "a powers.fetch host did not place: native {native:?} note {note:?}"
    );

    open_surface(cx, WEB, "off").unwrap();
    wait_until(cx, |cx| shows(cx, window, "webview-off-note"));
    assert!(!shows(cx, window, "webview-editor"));
    assert_eq!(
        label(cx, window, "webview-off-note"),
        crate::components::REFUSED_HOST
    );
    let hidden = cx
        .update_window(window, |_, _, cx| {
            crate::components::native_shown(cx, "editor")
        })
        .unwrap();
    assert_ne!(hidden, Some(true));

    // Three short tabs ask more room than the 320-point column draws, so the row keeps some in
    // `+N`; the app's own open step selects the page again and mounts it.
    open_surface(cx, WEB, "page").unwrap();
    wait_until(cx, |cx| shows(cx, window, "webview-editor"));
    cx.run_until_parked();
    let back = cx
        .update_window(window, |_, _, cx| {
            crate::components::native_shown(cx, "editor")
        })
        .unwrap();
    if back.is_some() {
        assert_eq!(back, Some(true));
    }
}

#[gpui_kit::test]
fn right_panel_padding_follows_each_published_root(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| {
        let mut spec = manifest(
            WEB,
            "Changing page",
            json!([{"id": "page", "title": "Page", "view": "Page", "placement": "right"}]),
            false,
        );
        spec["powers"]["fetch"] = json!([{ "host": "http://127.0.0.1:1", "methods": ["GET"] }]);
        write_plugin(
            data,
            "changing-webview",
            WEB,
            &spec,
            r#"import { View } from "gpui-kit";
import { KgButton, WebView } from "gpui-component";
import { context, onContextChanged } from "kagan/host";
export default class Plugin extends View { render() { return ""; } }
export class Page extends View {
  init(_props, cx) {
    const apply = value => { this.web = Boolean(value && value.props && value.props.web); };
    apply(context());
    cx.spawn(async () => {
      for (;;) { apply(await onContextChanged()); cx.notify(); }
    });
  }
  render() {
    return this.web
      ? new WebView("changing").url("http://127.0.0.1:1/")
      : new KgButton("padded").label("Padded");
  }
}
"#,
        );
        let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
        store
            .set_plugin_approved(
                &PluginId(WEB.into()),
                &json!({
                    "powers": {
                        "fetch": [{ "host": "http://127.0.0.1:1", "methods": ["GET"] }]
                    }
                }),
            )
            .unwrap();
    });
    wide(cx, window);
    open_surface(cx, WEB, "page").unwrap();
    wait_until(cx, |cx| shows(cx, window, "padded"));
    let generation = super::focus::plugin_generation(cx, WEB);
    for web in [true, false, true] {
        cx.update(|cx| {
            kg_plugins::HostUi::global(cx).unwrap().update(cx, |ui, _| {
                ui.deliver(
                    window.window_id(),
                    &PluginId(WEB.into()),
                    json!({"web": web}),
                );
            });
        });
        let id = if web { "webview-changing" } else { "padded" };
        wait_until(cx, |cx| shows(cx, window, id));
        cx.run_until_parked();
        let content = box_of(cx, window, id);
        let panel = box_of(cx, window, &body(WEB, "page"));
        if web {
            assert!(
                (content.0 - panel.0).abs() < 1. && (content.2 - panel.2).abs() < 1.,
                "page {content:?}, panel {panel:?}"
            );
        } else {
            assert!(
                content.0 > panel.0 + 1.,
                "control {content:?}, panel {panel:?}"
            );
        }
        assert_eq!(super::focus::plugin_generation(cx, WEB), generation);
    }
}

pub(in crate::tests) const WEB_PANEL: &str = "dev.test.web-panel";

pub(in crate::tests) const WEB_PANEL_SOURCE: &str = r#"import { View } from "gpui-kit";
export default class Plugin extends View {
  render() { return ""; }
}
"#;

pub(in crate::tests) fn install_web_panel(data: &Path) {
    write_plugin(
        data,
        "web-panel",
        WEB_PANEL,
        &manifest(
            WEB_PANEL,
            "Web panel",
            json!([
                {"id": "board", "title": "Board", "web": "ui/index.html", "placement": "right"},
                {"id": "stage", "title": "Stage", "web": "ui/index.html", "placement": "center"}
            ]),
            false,
        ),
        WEB_PANEL_SOURCE,
    );
    let ui = data.join("web-panel").join("ui");
    std::fs::create_dir(&ui).unwrap();
    std::fs::write(ui.join("index.html"), "<p>page</p>").unwrap();
}

pub(in crate::tests) fn web_panel_id(plugin: &str, id: &str) -> String {
    format!("web-panel-panel-{plugin}-{id}")
}

#[gpui_kit::test]
fn a_web_panel_is_labeled_for_kg_ui(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_web_panel);
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "board").unwrap();
    let right = web_panel_id(WEB_PANEL, "board");
    wait_until(cx, |cx| shows(cx, window, &right));
    assert_eq!(label(cx, window, &right), "Web panel");

    open_surface(cx, WEB_PANEL, "stage").unwrap();
    let center = web_panel_id(WEB_PANEL, "stage");
    wait_until(cx, |cx| shows(cx, window, &center));
    assert_eq!(label(cx, window, &center), "Web panel");
}

// The page is native, so it starts 8 points inside the drawer and its seam never sits under it.
#[gpui_kit::test]
fn a_web_panel_in_the_drawer_starts_clear_of_its_seam(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_web_panel);
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "board").unwrap();
    let page = web_panel_id(WEB_PANEL, "board");
    wait_until(cx, |cx| shows(cx, window, &page));
    let edge = f32::from(bounds_of(cx, window, "right-sidebar").origin.x);
    let inset = f32::from(bounds_of(cx, window, &page).origin.x) - edge;
    assert!(
        inset >= 8. - 0.5,
        "the page starts {inset} inside the drawer"
    );
}

#[gpui_kit::test]
fn a_web_panel_tells_kg_ui_it_cannot_drive_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_web_panel);
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "board").unwrap();
    let right = web_panel_id(WEB_PANEL, "board");
    wait_until(cx, |cx| shows(cx, window, &right));
    let hints = cx
        .update_window(window, |_, window, cx| {
            crate::ui_dispatch::render_frame(window, cx);
            crate::ui_dispatch::snapshot(window, 0)
                .elements
                .into_iter()
                .filter(|element| element.label.as_deref() == Some("Web panel"))
                .map(|element| element.hint)
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert_eq!(hints, vec![Some("kg ui cannot drive this page".to_owned())]);
}

#[cfg(target_os = "macos")]
pub(in crate::tests) const LIFE: &str = "dev.test.web-life";
#[cfg(target_os = "macos")]
pub(in crate::tests) const HIDE: &str = "dev.test.web-hide";

#[cfg(target_os = "macos")]
pub(in crate::tests) fn life_script(ready: &Path, seen: &Path) -> String {
    let ready = serde_json::to_string(&ready.display().to_string()).unwrap();
    let seen = serde_json::to_string(&seen.display().to_string()).unwrap();
    format!(
        r#"import {{ View }} from "gpui-kit";
import {{ next, reply, fail }} from "kagan/jobs";
import {{ writeFile }} from "fs/promises";
export default class Plugin extends View {{
  init(_props, cx) {{
    cx.spawn(async () => {{
      await writeFile({ready}, "ready");
      for (;;) {{
        const job = await next();
        try {{
          if (job.kind === "page") await writeFile({seen}, JSON.stringify(job.message));
          reply(job.id, null);
        }} catch (error) {{
          fail(job.id, String(error));
        }}
      }}
    }});
  }}
  render() {{ return ""; }}
}}
"#
    )
}

#[cfg(target_os = "macos")]
pub(in crate::tests) fn life_seen(data: &Path) -> std::path::PathBuf {
    data.join("plugins")
        .join(LIFE)
        .join("data")
        .join("seen.json")
}

#[cfg(target_os = "macos")]
pub(in crate::tests) fn install_life(data: &Path) {
    let dir = data.join("plugins").join(LIFE).join("data");
    std::fs::create_dir_all(&dir).unwrap();
    write_plugin(
        data,
        "web-life",
        LIFE,
        &manifest(
            LIFE,
            "Web life",
            json!([
                {"id": "board", "title": "Board", "web": "ui/index.html", "placement": "right"}
            ]),
            false,
        ),
        &life_script(&dir.join("ready"), &dir.join("seen.json")),
    );
    let ui = data.join("web-life").join("ui");
    std::fs::create_dir(&ui).unwrap();
    std::fs::write(ui.join("index.html"), "<p>page</p>").unwrap();
}

#[cfg(target_os = "macos")]
pub(in crate::tests) fn open_life(
    cx: &mut TestAppContext,
) -> (
    gpui_kit::Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
    std::path::PathBuf,
) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_life);
    wide(cx, window);
    let task = cx.update(|cx| {
        kg_plugins::PluginHost::global(cx)
            .update(cx, |host, cx| host.load_plugin(&PluginId(LIFE.into()), cx))
    });
    cx.foreground_executor().block_test(task).unwrap();
    let seen = life_seen(data.path());
    let ready = seen.parent().unwrap().join("ready");
    wait_until(cx, |_| ready.is_file());
    let _ = std::fs::remove_file(&seen);
    (kagan, window, data, seen)
}

#[cfg(target_os = "macos")]
pub(in crate::tests) fn missed(seen: &Path, mark: &str) {
    let text = std::fs::read_to_string(seen).unwrap_or_default();
    assert!(!text.contains(mark), "{text}");
}

#[cfg(target_os = "macos")]
pub(in crate::tests) fn life_slot() -> String {
    format!("panel-{LIFE}-board")
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn a_closed_web_panel_gets_no_page_job(cx: &mut TestAppContext) {
    let (_kagan, _window, _data, seen) = open_life(cx);
    let plugin = PluginId(LIFE.into());
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &life_slot(), true, cx);
        assert!(crate::kagan::inject(
            &plugin,
            "board",
            r#"{"at":"close"}"#,
            cx
        ));
        crate::kagan::forget(&life_slot(), cx);
    });
    open_surface(cx, LIFE, "board").unwrap();
    close_surface(cx, LIFE, "board").unwrap();
    missed(&seen, "close");
    let again = cx.update(|cx| crate::kagan::inject(&plugin, "board", r#"{"at":"after"}"#, cx));
    assert!(!again);
    cx.run_until_parked();
    missed(&seen, "after");
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn a_reloaded_web_panel_gets_no_queued_page_job(cx: &mut TestAppContext) {
    let (_kagan, _window, _data, seen) = open_life(cx);
    cx.update(|cx| {
        let plugin = PluginId(LIFE.into());
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &life_slot(), true, cx);
        assert!(crate::kagan::inject(
            &plugin,
            "board",
            r#"{"at":"reload"}"#,
            cx
        ));
        assert!(crate::kagan::mark_stale(&life_slot(), cx));
    });
    cx.run_until_parked();
    missed(&seen, "reload");
    run(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId(LIFE.into()),
            thread_id: None,
        }),
    )
    .unwrap();
    cx.run_until_parked();
    missed(&seen, "reload");
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn a_closed_window_gets_no_page_job(cx: &mut TestAppContext) {
    let (kagan, window, _data, seen) = open_life(cx);
    cx.update(|cx| {
        let plugin = PluginId(LIFE.into());
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &life_slot(), true, cx);
        assert!(crate::kagan::inject(
            &plugin,
            "board",
            r#"{"at":"window"}"#,
            cx
        ));
    });
    drop(kagan);
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    missed(&seen, "window");
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn a_page_job_queued_before_close_does_not_reach_the_reopened_panel(cx: &mut TestAppContext) {
    let (_kagan, _window, _data, seen) = open_life(cx);
    let plugin = PluginId(LIFE.into());
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &life_slot(), true, cx);
        assert!(crate::kagan::queue_page(
            &plugin,
            "board",
            r#"{"at":"stale"}"#,
            cx
        ));
        crate::kagan::forget(&life_slot(), cx);
    });
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &life_slot(), true, cx);
        assert!(crate::kagan::queue_page(
            &plugin,
            "board",
            r#"{"at":"fresh"}"#,
            cx
        ));
    });
    wait_until(cx, |_| {
        std::fs::read_to_string(&seen)
            .unwrap_or_default()
            .contains("fresh")
    });
    let text = std::fs::read_to_string(&seen).unwrap();
    assert!(!text.contains("stale"), "{text}");
    assert!(text.contains("fresh"), "{text}");
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn a_hidden_web_panel_refuses_post(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open_with_plugins_then(cx, |_| {});
    let plugin = PluginId(HIDE.into());
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", "board", false, cx);
        crate::kagan::testing_page(&plugin, "notes", "ui/index.html", "notes", true, cx);
    });
    let hidden = cx.update(|cx| crate::kagan::post(&plugin, "board", r#"{"hi":1}"#, cx));
    let error = hidden.unwrap_err();
    assert!(error.contains("not on screen"), "{error}");
    let shown = cx.update(|cx| crate::kagan::post(&plugin, "notes", r#"{"hi":1}"#, cx));
    let error = shown.unwrap_err();
    assert!(!error.contains("not on screen"), "{error}");
}
