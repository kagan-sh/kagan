use std::path::Path;

use gpui::{Role, TestAppContext};
use kg_domain::{Op, OpResult, PluginId, ThreadId, ThreadStatus, UiOp};
use serde_json::json;

use super::{height_of, origin_x, run, wide};
use crate::tests::kagan::{
    click, label, open_with_plugins_then, role_of, selected_of, shows, value_of, wait_until,
};
use crate::tests::plugin::{insert_plugin, plugin, write_plugin_files};

const PLUGIN: &str = "dev.test.toggles";
const STAGE: &str = "prompt/dev.test.toggles/stage";
const HEADER_FIRST: &str = "header/dev.test.toggles/first";
const HEADER_SECOND: &str = "header/dev.test.toggles/second";
const HEADER_THIRD: &str = "header/dev.test.toggles/third";

const SCRIPT: &str = r#"import { next, reply } from "kagan/jobs";
import { setCommandState, setCommandTitle } from "kagan/host";
const states = {};
(async () => {
  for (;;) {
    const job = await next();
    if (job.kind === "command" && job.command === "stage") {
      const id = job.threadId;
      const on = !states[id];
      states[id] = on;
      setCommandState("stage", { on, threadId: id });
      setCommandTitle("stage", on ? "Stage on" : "Stage off", { threadId: id });
      reply(job.id, null);
    } else {
      reply(job.id, null);
    }
  }
})();
"#;

fn install_toggles(data: &Path) {
    let root = data.join("toggles");
    let mut manifest = json!({
        "id": PLUGIN,
        "name": "Toggle surfaces",
        "version": "0.2.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "Exercises toggle and header buttons.",
        "powers": {}
    });
    manifest["commands"] = json!([
        { "id": "stage", "title": "Stage", "kind": "toggle", "prompt": true, "when": "thread" },
        { "id": "first", "title": "First", "header": true, "when": "thread" },
        { "id": "second", "title": "Second", "header": true, "when": "thread" },
        { "id": "third", "title": "Third", "header": true, "when": "thread" }
    ]);
    write_plugin_files(&root, &manifest, SCRIPT);
    insert_plugin(
        data,
        &plugin(
            PLUGIN,
            root,
            json!({ "powers": {}, "downloads": {}, "folders": {} }),
        ),
    );
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    for (id, title) in [("thr_stage_a", "Stage A"), ("thr_stage_b", "Stage B")] {
        store
            .put_thread(&crate::tests::kagan::acp_thread(
                ThreadId(id.into()),
                title,
                ThreadStatus::Idle,
            ))
            .unwrap();
    }
}

fn open_thread(cx: &mut TestAppContext, window: gpui::AnyWindowHandle, id: &str) {
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{id}")));
    click(cx, window, &format!("thread-{id}"));
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    click(cx, window, "chat-prompt");
}

#[gpui::test]
fn a_prompt_toggle_keeps_independent_state_and_title_per_thread(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_toggles);
    wide(cx, window);
    open_thread(cx, window, "thr_stage_a");
    wait_until(cx, |cx| shows(cx, window, STAGE));
    assert_eq!(role_of(cx, window, STAGE), Some(Role::Button));
    assert_eq!(label(cx, window, STAGE), "Stage");
    assert_eq!(value_of(cx, window, STAGE).as_deref(), Some("off"));
    assert_ne!(selected_of(cx, window, STAGE), Some(true));

    click(cx, window, STAGE);
    wait_until(cx, |cx| {
        value_of(cx, window, STAGE).as_deref() == Some("on")
    });
    assert_eq!(label(cx, window, STAGE), "Stage on");
    assert_eq!(selected_of(cx, window, STAGE), Some(true));

    let prompt_id = crate::kagan::header::prompt_id_for(&PluginId(PLUGIN.into()), "stage");
    let Ok(OpResult::Ui(snapshot)) = run(cx, Op::Ui(UiOp::Snapshot { window: 0 })) else {
        panic!("a snapshot");
    };
    let element = snapshot
        .elements
        .iter()
        .find(|element| element.id == format!("{prompt_id:?}"))
        .expect("the prompt toggle is in the snapshot");
    assert_eq!(element.label.as_deref(), Some("Stage on"));
    assert_eq!(element.value.as_deref(), Some("on"));
    assert_eq!(element.selected, Some(true));

    open_thread(cx, window, "thr_stage_b");
    wait_until(cx, |cx| {
        value_of(cx, window, STAGE).as_deref() == Some("off") && label(cx, window, STAGE) == "Stage"
    });
    assert_ne!(selected_of(cx, window, STAGE), Some(true));
    click(cx, window, STAGE);
    wait_until(cx, |cx| {
        value_of(cx, window, STAGE).as_deref() == Some("on")
    });
    assert_eq!(label(cx, window, STAGE), "Stage on");

    open_thread(cx, window, "thr_stage_a");
    wait_until(cx, |cx| {
        value_of(cx, window, STAGE).as_deref() == Some("on")
            && label(cx, window, STAGE) == "Stage on"
    });
    click(cx, window, STAGE);
    wait_until(cx, |cx| {
        value_of(cx, window, STAGE).as_deref() == Some("off")
    });
    assert_eq!(label(cx, window, STAGE), "Stage off");
    assert_ne!(selected_of(cx, window, STAGE), Some(true));

    open_thread(cx, window, "thr_stage_b");
    wait_until(cx, |cx| {
        value_of(cx, window, STAGE).as_deref() == Some("on")
            && label(cx, window, STAGE) == "Stage on"
    });
}

#[gpui::test]
fn two_header_commands_pin_beside_the_actions_trigger_and_the_rest_stay_in_the_menu(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_toggles);
    wide(cx, window);
    open_thread(cx, window, "thr_stage_a");
    wait_until(cx, |cx| shows(cx, window, HEADER_FIRST));
    assert!(shows(cx, window, HEADER_SECOND));
    assert!(!shows(cx, window, HEADER_THIRD));
    assert!(
        origin_x(cx, window, HEADER_FIRST) < origin_x(cx, window, HEADER_SECOND)
            && origin_x(cx, window, HEADER_SECOND) < origin_x(cx, window, "thread-actions-trigger"),
        "header commands sit before the actions trigger"
    );
    for id in [HEADER_FIRST, HEADER_SECOND] {
        assert!(
            height_of(cx, window, id) <= crate::design::fixed::HEADER_HEIGHT,
            "{id} does not fit the header"
        );
    }

    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| {
        shows(cx, window, "thread-menu/dev.test.toggles/third")
    });
}
