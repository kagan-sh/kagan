use std::path::Path;

use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext, px, size};
use kg_core::Workspace;
#[cfg(target_os = "macos")]
use kg_domain::PluginOp;
use kg_domain::{
    InteractionOption, KeymapOp, Op, OpError, OpResult, PluginId, SurfaceOp, UI_PERSON_ONLY, UiOp,
};
use serde_json::json;

#[cfg(target_os = "macos")]
use super::close_surface;
use super::{
    body, box_of, install_pair, item, manifest, open_surface, run, surfaces, wide, write_plugin,
};
use crate::tests::kagan::{
    approvals_waiting, bounds_of, chord, click, focused_of, label, open_panel_menu,
    open_with_plugins_then, present, pressed, selected_of, shows, shows_within, wait_until,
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
        crate::web::REFUSED_HOST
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
    assert_eq!(label(cx, window, &right), "Board");

    open_surface(cx, WEB_PANEL, "stage").unwrap();
    let center = web_panel_id(WEB_PANEL, "stage");
    wait_until(cx, |cx| shows(cx, window, &center));
    assert_eq!(label(cx, window, &center), "Stage");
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

fn draw_page(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn open_stage_page(
    cx: &mut TestAppContext,
) -> (
    crate::kagan::web_panel::FakePage,
    gpui_kit::Entity<crate::kagan::Kagan>,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_web_panel);
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "stage").unwrap();
    let center = web_panel_id(WEB_PANEL, "stage");
    wait_until(cx, |cx| shows(cx, window, &center));
    let page = crate::kagan::web_panel::fake_page(WEB_PANEL, "stage");
    let plugin = PluginId(WEB_PANEL.into());
    let slot = format!("panel-{WEB_PANEL}-stage");
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "stage", "ui/index.html", &slot, true, cx);
    });
    draw_page(cx, window);
    (page, kagan, window, data)
}

#[gpui_kit::test]
fn a_host_chord_reaches_its_action_while_a_page_is_focused(cx: &mut TestAppContext) {
    let (page, kagan, window, _data) = open_stage_page(cx);
    let before = kagan.read_with(cx, |kagan, _| kagan.left_open());
    let shortcut = chord("ToggleSidebar");
    let handled = cx
        .update_window(window, |_, window, cx| page.press(&shortcut, window, cx))
        .unwrap();
    cx.run_until_parked();
    assert!(handled, "{shortcut} was left to the page");
    assert_ne!(
        kagan.read_with(cx, |kagan, _| kagan.left_open()),
        before,
        "the host chord did not run its action"
    );
    for key in ["n".to_owned(), pressed("primary-g"), pressed("secondary-c")] {
        let ignored = cx
            .update_window(window, |_, window, cx| page.press(&key, window, cx))
            .unwrap();
        assert!(!ignored, "{key} was taken from the page");
    }
}

#[gpui_kit::test]
fn a_multi_key_host_chord_follows_the_page_to_the_window(cx: &mut TestAppContext) {
    let (page, kagan, window, _data) = open_stage_page(cx);
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Keymap(KeymapOp::Set {
                action: "ToggleSidebar".into(),
                key: "secondary-alt-x z".into(),
                reset: false,
                replace: false,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    cx.run_until_parked();
    let before = kagan.read_with(cx, |kagan, _| kagan.left_open());
    let keys: Vec<_> = pressed("secondary-alt-x z")
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    for key in &keys {
        let handled = cx
            .update_window(window, |_, window, cx| page.press(key, window, cx))
            .unwrap();
        assert!(handled, "{key} was left to the page");
        cx.run_until_parked();
    }
    assert_ne!(
        kagan.read_with(cx, |kagan, _| kagan.left_open()),
        before,
        "the saved two-key host chord did not run"
    );
}

#[gpui_kit::test]
fn an_interrupted_multi_key_host_chord_does_not_fire_later(cx: &mut TestAppContext) {
    let (page, kagan, window, _data) = open_stage_page(cx);
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Keymap(KeymapOp::Set {
                action: "ToggleSidebar".into(),
                key: "secondary-alt-x z".into(),
                reset: false,
                replace: false,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    cx.run_until_parked();
    let before = kagan.read_with(cx, |kagan, _| kagan.left_open());
    let keys: Vec<_> = pressed("secondary-alt-x z")
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let prefix = cx
        .update_window(window, |_, window, cx| page.press(&keys[0], window, cx))
        .unwrap();
    assert!(prefix, "the chord prefix was left to the page");
    let middle = "a".to_owned();
    let middle = cx
        .update_window(window, |_, window, cx| page.press(&middle, window, cx))
        .unwrap();
    assert!(!middle, "the page key after the prefix was taken");
    let completing = cx
        .update_window(window, |_, window, cx| page.press(&keys[1], window, cx))
        .unwrap();
    let lingering = cx
        .update_window(window, |_, window, _| {
            window.pending_input_keystrokes().is_some()
        })
        .unwrap();
    assert!(
        !completing,
        "the completing key was taken after the interruption"
    );
    assert!(
        !lingering,
        "an interrupted host chord stayed pending in the window"
    );
    assert_eq!(
        kagan.read_with(cx, |kagan, _| kagan.left_open()),
        before,
        "the interrupted chord ran its action later"
    );
}

#[gpui_kit::test]
fn escape_closes_a_center_page_only_when_the_page_did_not_prevent_it(cx: &mut TestAppContext) {
    let (page, _kagan, window, _data) = open_stage_page(cx);
    let center = web_panel_id(WEB_PANEL, "stage");
    assert!(
        !cx.update(|cx| page.escape(true, cx)),
        "a page that prevented Escape posted the escape message"
    );
    draw_page(cx, window);
    assert!(shows(cx, window, &center));

    assert!(
        cx.update(|cx| page.escape(false, cx)),
        "the bridge's escape message did not reach the host"
    );
    wait_until(cx, |cx| {
        draw_page(cx, window);
        !shows(cx, window, &center)
    });
}

#[gpui_kit::test]
fn escape_from_another_panel_does_not_close_the_center_page(cx: &mut TestAppContext) {
    let (_page, _kagan, window, _data) = open_stage_page(cx);
    let center = web_panel_id(WEB_PANEL, "stage");
    let plugin = PluginId(WEB_PANEL.into());
    let slot = format!("panel-{WEB_PANEL}-board");
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &slot, true, cx);
    });
    let other = crate::kagan::web_panel::fake_page(WEB_PANEL, "board");
    assert!(
        cx.update(|cx| other.escape(false, cx)),
        "the other panel's escape did not reach the host"
    );
    draw_page(cx, window);
    cx.run_until_parked();
    assert!(
        shows(cx, window, &center),
        "another panel's escape closed the center page"
    );
}

fn ui(cx: &mut TestAppContext, op: UiOp) -> Result<OpResult, OpError> {
    let task = cx.update(|cx| Workspace::dispatch(Op::Ui(op), cx));
    cx.foreground_executor().block_test(task)
}

fn panel_node_id(plugin: &str, panel: &str) -> String {
    crate::kagan::web_panel::node_id(&format!("panel-{plugin}-{panel}"))
}

fn open_board(
    cx: &mut TestAppContext,
    controls: Vec<crate::kagan::web_panel::FakeControl>,
) -> (
    crate::kagan::web_panel::FakePage,
    AnyWindowHandle,
    tempfile::TempDir,
) {
    let (kagan, window, data) = open_with_plugins_then(cx, install_web_panel);
    let _ = kagan;
    wide(cx, window);
    open_surface(cx, WEB_PANEL, "board").unwrap();
    let right = web_panel_id(WEB_PANEL, "board");
    wait_until(cx, |cx| shows(cx, window, &right));
    let page = crate::kagan::web_panel::fake_page(WEB_PANEL, "board");
    page.controls(controls);
    let plugin = PluginId(WEB_PANEL.into());
    let slot = format!("panel-{WEB_PANEL}-board");
    cx.update(|cx| {
        crate::kagan::testing_page(&plugin, "board", "ui/index.html", &slot, true, cx);
    });
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    (page, window, data)
}

#[gpui_kit::test]
fn a_kg_ui_snapshot_lists_a_web_panels_controls_with_refs(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (_page, _window, _data) = open_board(
        cx,
        vec![
            FakeControl::new("textbox", "Name").value("Ada"),
            FakeControl::new("button", "Send").focused(),
            FakeControl::new("checkbox", "Mute")
                .checked(true)
                .disabled(),
        ],
    );
    let node_id = panel_node_id(WEB_PANEL, "board");
    let Ok(OpResult::Ui(snapshot)) = ui(cx, UiOp::Snapshot { window: 0 }) else {
        panic!("a snapshot");
    };
    let node = snapshot
        .elements
        .iter()
        .find(|element| element.role.as_deref() == Some("Document"))
        .expect("the web panel node");
    assert_eq!(node.id, node_id);
    assert_eq!(node.label.as_deref(), Some("Board"));
    assert_eq!(node.value, None);
    assert_eq!(node.hint, None);
    let controls: Vec<_> = snapshot
        .elements
        .iter()
        .filter(|element| element.id.starts_with(&format!("{node_id}/")))
        .collect();
    assert_eq!(controls.len(), 3, "{controls:?}");
    assert_eq!(controls[0].id, format!("{node_id}/1"));
    assert_eq!(controls[0].role.as_deref(), Some("textbox"));
    assert_eq!(controls[0].label.as_deref(), Some("Name"));
    assert_eq!(controls[0].value.as_deref(), Some("Ada"));
    assert_eq!(controls[0].focused, Some(false));
    assert_eq!(controls[0].disabled, Some(false));
    assert_eq!(controls[1].id, format!("{node_id}/2"));
    assert_eq!(controls[1].role.as_deref(), Some("button"));
    assert_eq!(controls[1].label.as_deref(), Some("Send"));
    assert_eq!(controls[1].focused, Some(true));
    assert_eq!(controls[2].id, format!("{node_id}/3"));
    assert_eq!(controls[2].selected, Some(true));
    assert_eq!(controls[2].disabled, Some(true));
    assert!(
        !snapshot
            .elements
            .iter()
            .any(|element| element.hint.as_deref() == Some("kg ui cannot drive this page"))
    );
    let OpResult::SurfaceSnapshot(surface) = run(
        cx,
        Op::Surface(SurfaceOp::Snapshot {
            plugin: PluginId(WEB_PANEL.into()),
            id: "board".into(),
        }),
    )
    .unwrap() else {
        panic!("a surface snapshot");
    };
    assert_eq!(surface.controls.len(), 3);
    assert_eq!(surface.controls[1].name, "Send");
}

#[gpui_kit::test]
fn a_kg_ui_click_on_a_page_ref_reaches_the_page(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (page, _window, _data) = open_board(cx, vec![FakeControl::new("button", "Send")]);
    let node_id = panel_node_id(WEB_PANEL, "board");
    assert_eq!(
        ui(
            cx,
            UiOp::Click {
                element_id: format!("{node_id}/1"),
                within: None,
                window: 0,
            },
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(page.clicked(), vec![1]);
    assert!(
        page.scripts()
            .iter()
            .any(|script| script.contains("pointerdown"))
    );
    let dead = ui(
        cx,
        UiOp::Click {
            element_id: format!("{node_id}/9"),
            within: None,
            window: 0,
        },
    );
    assert!(
        matches!(dead, Err(OpError::NotFound(ref message)) if message.contains("ref 9 is not on the page")),
        "{dead:?}"
    );
    assert_eq!(
        run(
            cx,
            Op::Surface(SurfaceOp::Click {
                plugin: PluginId(WEB_PANEL.into()),
                id: "board".into(),
                ref_id: 1,
            }),
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(page.clicked(), vec![1, 1]);
}

#[gpui_kit::test]
fn a_kg_ui_fill_and_select_on_page_refs_reach_the_page(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (page, _window, _data) = open_board(
        cx,
        vec![
            FakeControl::new("textbox", "Name"),
            FakeControl::new("combobox", "Colour"),
        ],
    );
    let node_id = panel_node_id(WEB_PANEL, "board");
    assert_eq!(
        ui(
            cx,
            UiOp::Fill {
                element_id: format!("{node_id}/1"),
                text: "hello".into(),
                window: 0,
            },
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(
        ui(
            cx,
            UiOp::Select {
                element_id: format!("{node_id}/2"),
                option: "Red".into(),
                window: 0,
            },
        ),
        Ok(OpResult::Done)
    );
    let scripts = page.scripts();
    assert!(
        scripts
            .iter()
            .any(|script| script.contains("put(element, \"hello\")")),
        "{scripts:?}"
    );
    assert!(
        scripts.iter().any(|script| script.contains("options.find")),
        "{scripts:?}"
    );
    let native = ui(
        cx,
        UiOp::Fill {
            element_id: "thread-title".into(),
            text: "x".into(),
            window: 0,
        },
    );
    assert!(
        matches!(native, Err(OpError::Invalid(ref message)) if message.contains("web page ref")),
        "{native:?}"
    );
}

#[gpui_kit::test]
fn a_page_loaded_from_a_web_address_is_snapshot_only(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (page, _window, _data) = open_board(cx, vec![FakeControl::new("button", "Send")]);
    page.set_url("http://127.0.0.1:9/");
    let node_id = panel_node_id(WEB_PANEL, "board");
    let Ok(OpResult::Ui(snapshot)) = ui(cx, UiOp::Snapshot { window: 0 }) else {
        panic!("a snapshot");
    };
    assert!(
        snapshot
            .elements
            .iter()
            .any(|element| element.id == format!("{node_id}/1"))
    );
    let refused = ui(
        cx,
        UiOp::Click {
            element_id: format!("{node_id}/1"),
            within: None,
            window: 0,
        },
    );
    assert!(
        matches!(refused, Err(OpError::Invalid(ref message)) if message.contains("snapshot-only")),
        "{refused:?}"
    );
    let surface = run(
        cx,
        Op::Surface(SurfaceOp::Click {
            plugin: PluginId(WEB_PANEL.into()),
            id: "board".into(),
            ref_id: 1,
        }),
    );
    assert!(
        matches!(surface, Err(OpError::Invalid(ref message)) if message.contains("snapshot-only")),
        "{surface:?}"
    );
    assert!(page.clicked().is_empty());
}

#[gpui_kit::test]
fn a_page_served_through_the_webview2_origin_is_drivable(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (page, _window, _data) = open_board(cx, vec![FakeControl::new("button", "Send")]);
    let node_id = panel_node_id(WEB_PANEL, "board");
    page.set_url(&format!("http://kagan-plugin.{WEB_PANEL}/board.html"));
    assert_eq!(
        ui(
            cx,
            UiOp::Click {
                element_id: format!("{node_id}/1"),
                within: None,
                window: 0,
            },
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(
        run(
            cx,
            Op::Surface(SurfaceOp::Click {
                plugin: PluginId(WEB_PANEL.into()),
                id: "board".into(),
                ref_id: 1,
            }),
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(page.clicked(), vec![1, 1]);

    for url in ["https://files.example/draw", "http://127.0.0.1:9/"] {
        page.set_url(url);
        let clicked = ui(
            cx,
            UiOp::Click {
                element_id: format!("{node_id}/1"),
                within: None,
                window: 0,
            },
        );
        assert!(
            matches!(clicked, Err(OpError::Invalid(ref message)) if message.contains("snapshot-only")),
            "{url}: {clicked:?}"
        );
        let surface = run(
            cx,
            Op::Surface(SurfaceOp::Click {
                plugin: PluginId(WEB_PANEL.into()),
                id: "board".into(),
                ref_id: 1,
            }),
        );
        assert!(
            matches!(surface, Err(OpError::Invalid(ref message)) if message.contains("snapshot-only")),
            "{url}: {surface:?}"
        );
    }
    assert_eq!(page.clicked(), vec![1, 1]);
}

#[gpui_kit::test]
fn a_surface_cannot_reach_another_plugins_panel(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (_page, _window, _data) = open_board(cx, vec![FakeControl::new("button", "Send")]);
    let other = PluginId("dev.test.other".into());
    let snapshot = run(
        cx,
        Op::Surface(SurfaceOp::Snapshot {
            plugin: other.clone(),
            id: "board".into(),
        }),
    );
    assert!(
        matches!(snapshot, Err(OpError::NotFound(_))),
        "{snapshot:?}"
    );
    let clicked = run(
        cx,
        Op::Surface(SurfaceOp::Click {
            plugin: other,
            id: "board".into(),
            ref_id: 1,
        }),
    );
    assert!(matches!(clicked, Err(OpError::NotFound(_))), "{clicked:?}");
}

#[gpui_kit::test]
fn a_person_answers_an_approval_while_a_page_action_is_pending(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (page, window, _data) = open_board(cx, vec![FakeControl::new("button", "Send")]);
    let options = vec![InteractionOption {
        id: "yes".into(),
        label: "Yes".into(),
        description: None,
        role: None,
    }];
    let asked = cx.update(|cx| {
        Workspace::ask_for_person(None, None, "Delete the plugin?".into(), options, cx)
    });
    let (answered_tx, answered_rx) = async_channel::bounded(1);
    cx.foreground_executor()
        .spawn(async move {
            let _ = answered_tx.send(asked.await).await;
        })
        .detach();
    cx.run_until_parked();

    let (entered, release) = page.hold();
    let node_id = panel_node_id(WEB_PANEL, "board");
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Ui(UiOp::Click {
                element_id: format!("{node_id}/1"),
                within: None,
                window: 0,
            }),
            cx,
        )
    });
    let (done_tx, done_rx) = async_channel::bounded(1);
    cx.foreground_executor()
        .spawn(async move {
            let _ = done_tx.send(task.await).await;
        })
        .detach();
    wait_until(cx, |_| entered.try_recv().is_ok());

    let approval = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("approval waiting")
            .id
            .0
            .clone()
    });
    let name = format!("answer-{approval}-yes");
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "needs-you-header"));
    click(cx, window, "needs-you-header");
    wait_until(cx, |cx| shows(cx, window, &name));

    click(cx, window, &name);
    assert_eq!(approvals_waiting(cx), 0, "the approval is still waiting");
    let mut answered = None;
    wait_until(cx, |_| {
        answered = answered_rx.try_recv().ok();
        answered.is_some()
    });
    assert_eq!(answered.unwrap().unwrap(), "yes");

    release.try_send(()).unwrap();
    let mut done = None;
    wait_until(cx, |_| {
        done = done_rx.try_recv().ok();
        done.is_some()
    });
    assert_eq!(done.unwrap(), Ok(OpResult::Done));
    assert_eq!(page.clicked(), vec![1]);
}

#[gpui_kit::test]
fn synthetic_input_cannot_answer_an_approval_beside_a_web_panel(cx: &mut TestAppContext) {
    use crate::kagan::web_panel::FakeControl;

    let (page, window, _data) = open_board(cx, vec![FakeControl::new("button", "Send")]);
    let options = vec![InteractionOption {
        id: "yes".into(),
        label: "Yes".into(),
        description: None,
        role: None,
    }];
    let asked = cx.update(|cx| {
        Workspace::ask_for_person(None, None, "Delete the plugin?".into(), options, cx)
    });
    cx.run_until_parked();
    let node_id = panel_node_id(WEB_PANEL, "board");
    assert_eq!(
        ui(
            cx,
            UiOp::Click {
                element_id: format!("{node_id}/1"),
                within: None,
                window: 0,
            },
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(page.clicked(), vec![1]);
    let approval = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("approval waiting")
            .id
            .0
            .clone()
    });
    let name = format!("answer-{approval}-yes");
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "needs-you-header"));
    click(cx, window, "needs-you-header");
    wait_until(cx, |cx| shows(cx, window, &name));
    let refused = ui(
        cx,
        UiOp::Click {
            element_id: name.clone(),
            within: None,
            window: 0,
        },
    );
    assert!(
        matches!(refused, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY),
        "{refused:?}"
    );
    assert_eq!(approvals_waiting(cx), 1);
    click(cx, window, &name);
    assert_eq!(cx.foreground_executor().block_test(asked).unwrap(), "yes");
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
