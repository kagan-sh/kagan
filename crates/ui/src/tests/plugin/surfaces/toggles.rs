use std::path::Path;

use gpui::{Bounds, Pixels, Role, TestAppContext};
use kg_domain::{
    Op, OpResult, PluginId, PluginOp, Thread, ThreadId, ThreadNotify, ThreadOp, ThreadStatus, UiOp,
};
use serde_json::json;

use super::{height_of, narrow, origin_x, run, wide};
use crate::tests::kagan::{
    add_project, bounds_of, chord, click, clipped_of, label, open_with_plugins_then, role_of,
    selected_of, show_panels, shows, value_of, wait_until,
};
use crate::tests::plugin::{insert_plugin, plugin, write_plugin_files};

const PLUGIN: &str = "dev.test.toggles";
const ICONS: &str = "dev.test.toggles.icons";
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
    let icon_root = data.join("toggles-icons");
    let icon_manifest = json!({
        "id": ICONS,
        "name": "Icon toggles",
        "version": "0.2.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "Exercises header buttons with icons.",
        "powers": {},
        "commands": [
            { "id": "first", "title": "Canvas", "header": true, "when": "thread", "icon": "icons/icon.svg" },
            { "id": "second", "title": "Kanban", "header": true, "when": "thread", "icon": "icons/icon.svg" },
            { "id": "third", "title": "VSCodium", "header": true, "when": "thread", "icon": "icons/icon.svg" }
        ]
    });
    std::fs::create_dir_all(icon_root.join("icons")).unwrap();
    std::fs::write(
        icon_root.join("icons/icon.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M4 12h16" stroke="currentColor"/></svg>"#,
    )
    .unwrap();
    write_plugin_files(&icon_root, &icon_manifest, SCRIPT);
    insert_plugin(
        data,
        &plugin(
            ICONS,
            icon_root,
            json!({ "powers": {}, "downloads": {}, "folders": {} }),
        ),
    );
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    for (id, title, notify) in [
        ("thr_stage_a", "Stage A", ThreadNotify::Default),
        ("thr_stage_b", "Stage B", ThreadNotify::Default),
        ("thr_muted", "Muted", ThreadNotify::Muted),
    ] {
        let thread =
            crate::tests::kagan::acp_thread(ThreadId(id.into()), title, ThreadStatus::Idle);
        store.put_thread(&Thread { notify, ..thread }).unwrap();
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

fn rename_thread(cx: &mut TestAppContext, id: &ThreadId, title: &str) {
    run(
        cx,
        Op::Thread(ThreadOp::Rename {
            id: id.clone(),
            title: title.into(),
        }),
    )
    .unwrap();
}

fn move_thread(cx: &mut TestAppContext, id: &ThreadId, project: &kg_domain::Project) {
    run(
        cx,
        Op::Thread(ThreadOp::Move {
            id: id.clone(),
            project_id: project.id.clone(),
        }),
    )
    .unwrap();
}

fn header_widths(cx: &mut TestAppContext, window: gpui::AnyWindowHandle, plugin: &str) -> Vec<f32> {
    ["first", "second", "third", "actions"]
        .iter()
        .map(|id| {
            let id = if *id == "actions" {
                "thread-actions-trigger".to_owned()
            } else {
                format!("header/{plugin}/{id}")
            };
            f32::from(bounds_of(cx, window, &id).size.width)
        })
        .collect()
}

fn assert_header_fits(
    cx: &mut TestAppContext,
    window: gpui::AnyWindowHandle,
    case: &str,
    ids: &[String],
    natural: &[f32],
    whole: f32,
) {
    let header = bounds_of(cx, window, "page-header");
    let mut before = f32::from(header.origin.x);
    for (index, id) in ids.iter().enumerate() {
        let bounds = bounds_of(cx, window, id);
        assert_eq!(
            clipped_of(cx, window, id),
            bounds,
            "{case}: {id} is clipped"
        );
        assert!(
            f32::from(bounds.origin.x) >= before - 0.5,
            "{case}: {id} starts at {} before the previous ends at {before}",
            f32::from(bounds.origin.x)
        );
        assert!(
            bounds.size.height.as_f32() <= crate::design::fixed::HEADER_HEIGHT + 0.5,
            "{case}: {id} is taller than the header"
        );
        if index >= 2 {
            assert!(
                bounds.size.width.as_f32() >= natural[index - 2] - 0.5,
                "{case}: {id} shrank from {} to {}",
                natural[index - 2],
                bounds.size.width.as_f32()
            );
        } else if index == 0 {
            assert!(
                bounds.size.width.as_f32()
                    >= crate::design::geometry::shell::HEADER_TITLE_MIN_W - 0.5,
                "{case}: the title is {} points, below its minimum",
                bounds.size.width.as_f32()
            );
        }
        before = right(bounds);
    }
    assert!(
        before <= right(header) + 0.5,
        "{case}: the header ends at {} past its edge at {}",
        before,
        right(header)
    );
    assert!(
        f32::from(bounds_of(cx, window, "thread-title").size.width) < whole,
        "{case}: the long title did not shorten"
    );
}

#[gpui::test]
fn three_header_commands_fit_a_narrow_header_with_the_panels_open(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_with_plugins_then(cx, install_toggles);
    let thread = ThreadId("thr_muted".into());
    let shortens = "A thread title long enough to shorten";
    rename_thread(cx, &thread, shortens);
    wide(cx, window);
    open_thread(cx, window, "thr_muted");
    wait_until(cx, |cx| shows(cx, window, HEADER_FIRST));
    let whole = f32::from(bounds_of(cx, window, "thread-title").size.width);

    let short_dir = data.path().join("p");
    let long_dir = data.path().join("p".repeat(120));
    std::fs::create_dir_all(&short_dir).unwrap();
    std::fs::create_dir_all(&long_dir).unwrap();
    let short = add_project(cx, &short_dir);
    let long = add_project(cx, &long_dir);
    move_thread(cx, &thread, &long);
    wait_until(cx, |cx| {
        value_of(cx, window, "thread-place").is_some_and(|place| place.starts_with("ppp"))
    });
    let place = f32::from(bounds_of(cx, window, "thread-place").size.width);
    assert!(
        (place - crate::design::fixed::HEADER_PROJECT).abs() < 1.,
        "the long place paints {place} points at a wide window, not its cap"
    );
    let word_widths = header_widths(cx, window, PLUGIN);
    run(
        cx,
        Op::Plugin(PluginOp::Disable {
            id: PluginId(PLUGIN.into()),
        }),
    )
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, &format!("header/{ICONS}/first")));
    let icon_widths = header_widths(cx, window, ICONS);
    run(
        cx,
        Op::Plugin(PluginOp::Enable {
            id: PluginId(PLUGIN.into()),
        }),
    )
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, HEADER_FIRST));

    move_thread(cx, &thread, &short);
    narrow(cx, window);
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, HEADER_FIRST));
    assert!(
        shows(cx, window, "sidebar-pane") && shows(cx, window, "right-overlay-panel"),
        "the side panels are not open"
    );
    let mut at = short.id.clone();
    for (case, title, project, plugin, natural) in [
        ("long place", shortens, &long, PLUGIN, &word_widths),
        ("short title", "Fix login", &long, PLUGIN, &word_widths),
        ("short place", shortens, &short, PLUGIN, &word_widths),
        ("icons", shortens, &long, ICONS, &icon_widths),
    ] {
        if plugin == ICONS {
            run(
                cx,
                Op::Plugin(PluginOp::Disable {
                    id: PluginId(PLUGIN.into()),
                }),
            )
            .unwrap();
        }
        rename_thread(cx, &thread, title);
        if at != project.id {
            move_thread(cx, &thread, project);
            at = project.id.clone();
        }
        let expected = project.name.clone();
        let ids = [
            "thread-title".to_owned(),
            "thread-place".to_owned(),
            format!("header/{plugin}/first"),
            format!("header/{plugin}/second"),
            format!("header/{plugin}/third"),
            "thread-actions-trigger".to_owned(),
        ];
        wait_until(cx, |cx| {
            [&ids[2], &ids[3], &ids[4], &ids[5]]
                .iter()
                .all(|id| shows(cx, window, id))
                && value_of(cx, window, "thread-place")
                    .is_some_and(|place| place.starts_with(&expected))
        });
        cx.run_until_parked();
        assert_header_fits(cx, window, case, &ids, natural, whole);
    }

    cx.simulate_keystrokes(window, &chord("RenameThread"));
    wait_until(cx, |cx| shows(cx, window, "thread-title-input"));
    let field = f32::from(bounds_of(cx, window, "thread-title-input").size.width);
    assert!(
        field >= crate::design::geometry::shell::HEADER_TITLE_MIN_W - 0.5,
        "the rename field is {field} points"
    );
}
