use std::path::Path;

use gpui_kit::{AppContext as _, Role, TestAppContext};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, PluginId, UiOp};
use serde_json::json;

use crate::tests::kagan::{
    click, disabled, focused_of, hint_of, label, open_settings, open_with_plugins_then, plugin_log,
    present, press_key, role_of, wait_until,
};
use crate::tests::settings::page::{aria_label, write_plugin};

const ACTION: &str = "dev.test.action";
const BUTTON: &str = "plugin-action-dev.test.action/run";
const ROW: &str = "setting-row-plugin-action-dev.test.action/run";
const NOTE: &str = "setting-row-plugin-action-dev.test.action/run-note";
const TITLE: &str = "Run now";
const DESCRIPTION: &str = "Runs the action now.";

const SOURCE: &str = r#"import { View } from "gpui-kit";
import { fail, next, reply } from "kagan/jobs";
import { log } from "kagan/host";

let release = null;

export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        handle(job).then(
          (value) => reply(job.id, value),
          (error) => fail(job.id, String(error)),
        );
      }
    });
  }
  render() { return ""; }
}

async function handle(job) {
  if (job.kind !== "command") throw new Error(`Unknown job ${job.kind}`);
  if (job.command === "run") {
    log("info", "run started");
    await new Promise((resolve) => { release = resolve; });
    log("info", "run finished");
    return null;
  }
  if (job.command === "release") {
    if (release) release();
    return null;
  }
  throw new Error(`Unknown command ${job.command}`);
}
"#;

fn install(data: &Path) {
    write_plugin(
        data,
        "action-plugin",
        &json!({
            "id": ACTION,
            "name": "Action",
            "version": "1.0.0",
            "kagan": ">=0.27.0",
            "entry": "main.js",
            "instructions": "A plugin with a settings action.",
            "powers": {},
            "commands": [
                {
                    "id": "run",
                    "title": TITLE,
                    "description": DESCRIPTION,
                    "when": "always",
                    "settings": true
                },
                { "id": "release", "title": "Release", "when": "always" }
            ]
        }),
        SOURCE,
    );
}

fn snapshot(cx: &mut TestAppContext) -> kg_domain::UiSnapshot {
    let task = cx.update(|cx| Workspace::dispatch(Op::Ui(UiOp::Snapshot { window: 0 }), cx));
    cx.run_until_parked();
    match cx.foreground_executor().block_test(task).unwrap() {
        OpResult::Ui(snapshot) => snapshot,
        other => panic!("{other:?}"),
    }
}

fn release(cx: &mut TestAppContext) {
    let host = cx.update(|cx| kg_plugins::PluginHost::global(cx));
    let plugin = PluginId(ACTION.into());
    let task = cx.update(|cx| {
        kg_plugins::PluginHost::dispatch_command(&host, &plugin, "release", None, None, cx)
    });
    cx.foreground_executor().block_test(task).unwrap();
}

#[gpui_kit::test]
fn a_settings_command_draws_a_row_with_its_title_and_description(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install);
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, &format!("settings-section-plugin-{ACTION}"));
    wait_until(cx, |cx| present(cx, window, ROW));
    wait_until(cx, |cx| present(cx, window, BUTTON));
    assert_eq!(label(cx, window, ROW), TITLE);
    assert_eq!(aria_label(cx, window, NOTE).as_deref(), Some(DESCRIPTION));
    assert_eq!(label(cx, window, BUTTON), TITLE);
    assert_eq!(role_of(cx, window, BUTTON), Some(Role::Button));
    assert_eq!(hint_of(cx, window, BUTTON).as_deref(), Some(DESCRIPTION));
    assert_eq!(
        disabled(cx, window, BUTTON),
        Some(false),
        "idle button is enabled"
    );

    let snapshot = snapshot(cx);
    assert!(
        snapshot.elements.iter().any(|element| {
            element.role.as_deref() == Some("Button")
                && element.label.as_deref() == Some(TITLE)
                && element.hint.as_deref() == Some(DESCRIPTION)
        }),
        "kg ui sees the button by its title: {:?}",
        snapshot.elements
    );
}

#[gpui_kit::test]
fn a_settings_command_is_found_by_settings_search(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install);
    cx.run_until_parked();
    open_settings(cx, window);
    let prefix = format!("settings-result-plugin-{ACTION}-");
    let found = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            crate::ui_registry::snapshots(window).iter().any(|element| {
                matches!(
                    element.path.last(),
                    Some(gpui_kit::ElementId::Name(name)) if name.starts_with(&prefix)
                )
            })
        })
        .unwrap()
    };
    for query in [TITLE, DESCRIPTION] {
        click(cx, window, "settings-search");
        cx.simulate_input(window, query);
        cx.run_until_parked();
        assert!(found(cx), "{query:?} did not find the settings action");
        press_key(cx, window, "escape");
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_settings_command_is_busy_while_its_job_is_open_and_runs_on_click(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install);
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, &format!("settings-section-plugin-{ACTION}"));
    wait_until(cx, |cx| present(cx, window, BUTTON));

    click(cx, window, BUTTON);
    wait_until(cx, |cx| disabled(cx, window, BUTTON) == Some(true));
    wait_until(cx, |cx| plugin_log(cx, ACTION).contains("run started"));
    assert_eq!(hint_of(cx, window, BUTTON).as_deref(), Some("Running…"));
    assert_eq!(aria_label(cx, window, NOTE).as_deref(), Some("Running…"));

    release(cx);
    wait_until(cx, |cx| disabled(cx, window, BUTTON) == Some(false));
    assert_eq!(hint_of(cx, window, BUTTON).as_deref(), Some(DESCRIPTION));
    assert_eq!(aria_label(cx, window, NOTE).as_deref(), Some(DESCRIPTION));
    wait_until(cx, |cx| plugin_log(cx, ACTION).contains("run finished"));
}

#[gpui_kit::test]
fn a_settings_command_runs_from_the_keyboard_and_keeps_focus(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install);
    cx.run_until_parked();
    open_settings(cx, window);
    click(cx, window, &format!("settings-section-plugin-{ACTION}"));
    wait_until(cx, |cx| present(cx, window, BUTTON));

    let mut reached = false;
    for _ in 0..120 {
        if focused_of(cx, window, BUTTON) == Some(true) {
            reached = true;
            break;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert!(reached, "Tab never reached the settings action button");
    assert!(!plugin_log(cx, ACTION).contains("run started"));

    press_key(cx, window, "enter");
    wait_until(cx, |cx| disabled(cx, window, BUTTON) == Some(true));
    wait_until(cx, |cx| plugin_log(cx, ACTION).contains("run started"));
    assert_eq!(aria_label(cx, window, NOTE).as_deref(), Some("Running…"));

    release(cx);
    wait_until(cx, |cx| disabled(cx, window, BUTTON) == Some(false));
    wait_until(cx, |cx| plugin_log(cx, ACTION).contains("run finished"));
    assert_eq!(
        focused_of(cx, window, BUTTON),
        Some(true),
        "the action keeps the keyboard when busy clears"
    );
}
