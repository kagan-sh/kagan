use std::path::Path;

use gpui::{Bounds, Pixels, Role, TestAppContext};
use kg_domain::{Op, OpResult, PluginId, ThreadId, ThreadOp, ThreadStatus, UiOp};
use serde_json::json;

use super::{height_of, narrow, origin_x, run, wide};
use crate::tests::kagan::{
    bounds_of, click, clipped_of, label, open_with_plugins_then, role_of, selected_of, show_panels,
    shows, value_of, wait_until,
};
use crate::tests::plugin::{insert_plugin, plugin, write_plugin_files};

const PLUGIN: &str = "dev.test.toggles";
const STAGE: &str = "prompt/dev.test.toggles/stage";
const HEADER_FIRST: &str = "header/dev.test.toggles/first";
const HEADER_SECOND: &str = "header/dev.test.toggles/second";
const HEADER_THIRD: &str = "header/dev.test.toggles/third";
const HEADER_FOURTH: &str = "header/dev.test.toggles/fourth";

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
        { "id": "first", "title": "Canvas", "header": true, "when": "thread" },
        { "id": "second", "title": "Kanban", "header": true, "when": "thread" },
        { "id": "third", "title": "VSCodium", "header": true, "when": "thread" },
        { "id": "fourth", "title": "Fourth", "header": true, "when": "thread" }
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
fn three_header_commands_pin_beside_the_actions_trigger_and_the_rest_stay_in_the_menu(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_toggles);
    wide(cx, window);
    open_thread(cx, window, "thr_stage_a");
    wait_until(cx, |cx| shows(cx, window, HEADER_FIRST));
    assert!(shows(cx, window, HEADER_SECOND));
    assert!(shows(cx, window, HEADER_THIRD));
    assert!(!shows(cx, window, HEADER_FOURTH));
    assert!(
        origin_x(cx, window, HEADER_FIRST) < origin_x(cx, window, HEADER_SECOND)
            && origin_x(cx, window, HEADER_SECOND) < origin_x(cx, window, HEADER_THIRD)
            && origin_x(cx, window, HEADER_THIRD) < origin_x(cx, window, "thread-actions-trigger"),
        "header commands sit before the actions trigger"
    );
    for id in [HEADER_FIRST, HEADER_SECOND, HEADER_THIRD] {
        assert!(
            height_of(cx, window, id) <= crate::design::fixed::HEADER_HEIGHT,
            "{id} does not fit the header"
        );
    }

    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| {
        shows(cx, window, "thread-menu/dev.test.toggles/fourth")
    });
}

fn right(bounds: Bounds<Pixels>) -> f32 {
    f32::from(bounds.origin.x + bounds.size.width)
}

fn assert_visible(name: &str, bounds: Bounds<Pixels>, clipped: Bounds<Pixels>) {
    assert_eq!(
        clipped, bounds,
        "{name} is clipped: drawn {bounds:?}, clipped {clipped:?}"
    );
}

#[gpui::test]
fn three_header_commands_fit_a_narrow_header_with_the_panels_open(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_toggles);
    let long = "A thread title long enough that the header has to shorten it to fit beside three plugin commands";
    run(
        cx,
        Op::Thread(ThreadOp::Rename {
            id: ThreadId("thr_stage_a".into()),
            title: long.into(),
        }),
    )
    .unwrap();
    wide(cx, window);
    open_thread(cx, window, "thr_stage_a");
    wait_until(cx, |cx| shows(cx, window, "thread-title"));
    let whole = f32::from(bounds_of(cx, window, "thread-title").size.width);

    narrow(cx, window);
    show_panels(cx, window);
    wait_until(cx, |cx| {
        shows(cx, window, HEADER_FIRST)
            && shows(cx, window, HEADER_SECOND)
            && shows(cx, window, "thread-actions-trigger")
    });
    assert!(
        shows(cx, window, HEADER_THIRD),
        "the third header command is not drawn"
    );
    assert!(
        shows(cx, window, "sidebar-pane") && shows(cx, window, "right-overlay-panel"),
        "the side panels are not open"
    );

    let header = bounds_of(cx, window, "page-header");
    let title = bounds_of(cx, window, "thread-title");
    let place = bounds_of(cx, window, "thread-place");
    for id in [
        "thread-title",
        "thread-place",
        HEADER_FIRST,
        HEADER_SECOND,
        HEADER_THIRD,
        "thread-actions-trigger",
    ] {
        assert_visible(id, bounds_of(cx, window, id), clipped_of(cx, window, id));
        assert!(
            bounds_of(cx, window, id).size.height.as_f32()
                <= crate::design::fixed::HEADER_HEIGHT + 0.5,
            "{id} is taller than the header"
        );
    }
    let first = bounds_of(cx, window, HEADER_FIRST);
    let second = bounds_of(cx, window, HEADER_SECOND);
    let third = bounds_of(cx, window, HEADER_THIRD);
    let actions = bounds_of(cx, window, "thread-actions-trigger");
    assert!(
        f32::from(title.size.width) > 0. && f32::from(title.size.width) < whole,
        "the long title did not shorten from {whole} points to {}",
        f32::from(title.size.width)
    );
    assert!(
        right(title) <= f32::from(place.origin.x) && right(place) <= f32::from(actions.origin.x),
        "the heading overlaps the actions: title ends {}, place ends {}, actions start {}",
        right(title),
        right(place),
        f32::from(actions.origin.x)
    );
    assert!(
        right(title) <= f32::from(first.origin.x),
        "the title ends at {} past the first header command at {}",
        right(title),
        f32::from(first.origin.x)
    );
    assert!(
        right(first) <= f32::from(second.origin.x)
            && right(second) <= f32::from(third.origin.x)
            && right(third) <= f32::from(actions.origin.x),
        "header commands overlap: first {}, second {}, third {}, actions {}",
        right(first),
        right(second),
        right(third),
        f32::from(actions.origin.x)
    );
    assert!(
        right(actions) <= right(header) + 0.5
            && f32::from(actions.origin.x) >= f32::from(header.origin.x)
            && f32::from(actions.size.height) <= f32::from(header.size.height) + 0.5,
        "the actions sit outside the header: actions {actions:?}, header {header:?}"
    );
}
