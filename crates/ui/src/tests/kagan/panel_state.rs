//! The right panel belongs to the thread that opened it: its column, its tabs and its tab's
//! context never cross into another thread.

use std::path::Path;

use gpui_kit::{TestAppContext, px, size};
use kg_domain::{Plugin, PluginId};

use super::{click, label, open_surface, open_with_plugins_then, run_shell, shows, wait_until};

const SIDE: &str = "dev.test.panelstate";
const BODY: &str = "panel-dev.test.panelstate-side-body";

/// A right panel that names the thread the window told it about.
const SOURCE: &str = r#"// @ts-check
import { View, div } from "gpui-kit";
import { KgButton } from "gpui-component";
import { context, onContextChanged } from "kagan/host";
export default class Plugin extends View {
  render() { return ""; }
}
export class SidePanel extends View {
  init(_props, cx) {
    this.thread = "";
    const read = (value) => { this.thread = value && value.threadId ? String(value.threadId) : ""; };
    read(context());
    cx.spawn(async () => {
      for (;;) {
        read(await onContextChanged());
        cx.notify();
      }
    });
  }
  render() {
    return div().child(new KgButton("side-thread").label(this.thread || "none"));
  }
}
// The pattern the plugin API documents for a panel that does not wait for changes: one read.
export class OncePanel extends View {
  init(_props, _cx) {
    const value = context();
    this.thread = value && value.threadId ? String(value.threadId) : "";
  }
  render() {
    return div().child(new KgButton("once-thread").label(this.thread || "none"));
  }
}
"#;

fn install_side(data: &Path) {
    let root = data.join("panelstate");
    std::fs::create_dir(&root).unwrap();
    let manifest = serde_json::json!({
        "id": SIDE,
        "name": "Panel state",
        "version": "1.0.0",
        "kagan": ">=0.1.0",
        "entry": "main.js",
        "instructions": "A right panel that names its thread.",
        "powers": {},
        "ui": {"panels": [{"id": "side", "title": "Side", "view": "SidePanel", "placement": "right", "follows": "thread"}, {"id": "once", "title": "Once", "view": "OncePanel", "placement": "right", "follows": "thread"}]}
    });
    std::fs::write(root.join("kagan.json"), manifest.to_string()).unwrap();
    std::fs::write(root.join("main.js"), SOURCE).unwrap();
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .insert_plugin(&Plugin {
            id: PluginId(SIDE.into()),
            source: root.display().to_string(),
            root,
            commit: None,
            enabled: true,
            approved: serde_json::json!({"powers": {}, "downloads": {}, "folders": {}}),
            skills: Vec::new(),
            error: None,
        })
        .unwrap();
}

fn thread(id: &kg_domain::ThreadId) -> String {
    format!("thread-{}", id.0)
}

fn yes() -> kg_domain::InteractionOption {
    kg_domain::InteractionOption {
        id: "yes".into(),
        label: "Yes".into(),
        description: None,
        role: None,
    }
}

#[gpui_kit::test]
fn a_threads_panel_and_its_plugin_tab_belong_to_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_side);
    let first = run_shell(cx);
    let second = run_shell(cx);
    click(cx, window, &thread(&first));
    open_surface(cx, &PluginId(SIDE.into()), "side");
    wait_until(cx, |cx| shows(cx, window, BODY));

    click(cx, window, &thread(&second));
    assert!(
        !shows(cx, window, "right-sidebar"),
        "a thread that never opened its panel starts closed"
    );
    assert!(
        !shows(cx, window, BODY),
        "the first thread's plugin tab is not drawn in the second"
    );
    assert!(
        !shows(cx, window, "right-tab-panel-dev.test.panelstate-side"),
        "the first thread's tab is not in the second thread's tab row"
    );

    click(cx, window, &thread(&first));
    wait_until(cx, |cx| shows(cx, window, BODY));
    assert!(shows(cx, window, "right-sidebar"), "the panel comes back");
    assert!(
        shows(cx, window, "right-tab-panel-dev.test.panelstate-side"),
        "the plugin tab comes back"
    );
}

#[gpui_kit::test]
fn opening_the_panel_in_one_thread_leaves_the_next_closed(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_side);
    let first = run_shell(cx);
    let second = run_shell(cx);
    click(cx, window, &thread(&first));
    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| shows(cx, window, "details-header"));

    click(cx, window, &thread(&second));
    assert!(!shows(cx, window, "right-sidebar"));
    assert!(!shows(cx, window, "details-header"));

    click(cx, window, &thread(&first));
    wait_until(cx, |cx| shows(cx, window, "details-header"));
}

#[gpui_kit::test]
fn a_question_brings_the_panels_forward_and_gives_them_back_when_answered(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_side);
    let id = run_shell(cx);
    click(cx, window, &thread(&id));
    let asked = cx.update(|cx| {
        kg_core::Workspace::ask_for_person(Some(&id), None, "Ship it?".into(), vec![yes()], cx)
    });
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));
    assert!(
        !cx.update(|cx| kagan.read(cx).right_open()),
        "the question does not open the thread's own panel"
    );

    let question = super::pending(cx, &id).remove(0).id;
    let answered = cx.update(|cx| kg_core::Workspace::answer(&id, question, "yes".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    cx.foreground_executor().block_test(asked).unwrap();
    wait_until(cx, |cx| !shows(cx, window, "right-overlay-panel"));
}

#[gpui_kit::test]
fn a_plugin_tab_is_never_mounted_with_another_threads_context(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_side);
    let first = run_shell(cx);
    let second = run_shell(cx);
    click(cx, window, &thread(&first));
    open_surface(cx, &PluginId(SIDE.into()), "side");
    wait_until(cx, |cx| label(cx, window, "side-thread") == first.0);

    click(cx, window, &thread(&second));
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "side-thread"),
        "",
        "the first thread's panel is not on screen for the second"
    );
    assert_ne!(
        label(cx, window, "side-thread"),
        second.0,
        "no panel was reloaded with the second thread's id"
    );

    click(cx, window, &thread(&first));
    wait_until(cx, |cx| label(cx, window, "side-thread") == first.0);
}

#[gpui_kit::test]
fn a_returning_thread_mounts_its_plugin_tab_with_its_own_context(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_side);
    let first = run_shell(cx);
    let second = run_shell(cx);
    click(cx, window, &thread(&first));
    open_surface(cx, &PluginId(SIDE.into()), "once");
    wait_until(cx, |cx| label(cx, window, "once-thread") == first.0);

    click(cx, window, &thread(&second));
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "once-thread"),
        "",
        "the first thread's tab is not on screen for the second"
    );

    click(cx, window, &thread(&first));
    wait_until(cx, |cx| {
        shows(cx, window, "panel-dev.test.panelstate-once-body")
    });
    assert_eq!(
        label(cx, window, "once-thread"),
        first.0,
        "a tab that reads the context once is mounted with the thread it belongs to"
    );
}

#[gpui_kit::test]
fn a_narrow_panel_the_person_opened_stays_when_a_question_is_answered(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_side);
    let id = run_shell(cx);
    click(cx, window, &thread(&id));
    let asked = cx.update(|cx| {
        kg_core::Workspace::ask_for_person(Some(&id), None, "Ship it?".into(), vec![yes()], cx)
    });
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    // The question drew the overlay; the person closes that one and opens their own.
    click(cx, window, "right-sidebar-toggle");
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-overlay-panel"));

    let question = super::pending(cx, &id).remove(0).id;
    let answered = cx.update(|cx| kg_core::Workspace::answer(&id, question, "yes".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    cx.foreground_executor().block_test(asked).unwrap();
    cx.run_until_parked();
    assert!(
        shows(cx, window, "right-overlay-panel"),
        "the panel the person opened stays after the question is answered"
    );
}
