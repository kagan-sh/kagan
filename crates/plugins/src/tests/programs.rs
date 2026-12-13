use std::time::Duration;

use gpui_kit::TestAppContext;
use kg_domain::{Op, OpResult, ProgramOp};
use serde_json::json;

use super::{answer_standalone, installed, open, probe_plugin, run, sample_manifest, write_plugin};

fn programs_plugin(areas: &[&str], script: &str) -> tempfile::TempDir {
    let plugin = probe_plugin(&["process"], script);
    let mut value = sample_manifest();
    value["powers"]["areas"] = json!(areas);
    value["tools"].as_array_mut().unwrap().push(json!({
        "name": "probe",
        "description": "Forward a host call",
        "input": "schemas/any.json",
        "scope": "all"
    }));
    write_plugin(plugin.path(), &value);
    std::fs::write(plugin.path().join("main.js"), script).unwrap();
    plugin
}

const FORWARD: &str = r#"
import { View } from "gpui-kit";
import { next, reply } from "kagan/jobs";
import * as programs from "kagan/programs";
const modules = { programs };
export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        try {
          const { module, call, args } = job.input;
          const value = await modules[module][call](...args);
          reply(job.id, { text: JSON.stringify(value ?? null) });
        } catch (error) { reply(job.id, { text: String(error), isError: true }); }
      }
    });
  }
  render() { return "forward"; }
}
"#;

fn forward(
    cx: &mut TestAppContext,
    call: &str,
    args: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let reply = super::answered(
        cx,
        Op::Thread(kg_domain::ThreadOp::CallTool {
            id: super::thread(),
            name: "probe".into(),
            input: json!({ "module": "programs", "call": call, "args": args }),
        }),
    );
    super::forwarded_reply(reply)
}

fn forward_remove(cx: &mut TestAppContext, name: &str) -> Result<serde_json::Value, String> {
    let receive = super::dispatched(
        cx,
        Op::Thread(kg_domain::ThreadOp::CallTool {
            id: super::thread(),
            name: "probe".into(),
            input: json!({ "module": "programs", "call": "remove", "args": [name] }),
        }),
    );
    for _ in 0..2000 {
        cx.run_until_parked();
        if cx.read(|cx| {
            kg_core::Workspace::global(cx)
                .read(cx)
                .approvals()
                .next()
                .is_some()
        }) {
            answer_standalone(cx, "approve");
        }
        if let Ok(result) = receive.try_recv() {
            return super::forwarded_reply(result);
        }
        cx.executor().advance_clock(Duration::from_millis(1));
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no answer")
}

#[gpui_kit::test]
fn a_plugin_without_the_programs_area_cannot_import_it(cx: &mut TestAppContext) {
    let plugin = programs_plugin(&["threads"], FORWARD);
    open(cx, &[installed(plugin.path())]);
    let reply = super::answered(
        cx,
        Op::Thread(kg_domain::ThreadOp::CallTool {
            id: super::thread(),
            name: "probe".into(),
            input: json!({ "module": "programs", "call": "list", "args": [] }),
        }),
    );
    let error = match reply {
        Ok(result) => super::forwarded_reply(Ok(result)).unwrap_err(),
        Err(error) => error.to_string(),
    };
    assert!(
        error.contains("kagan/programs"),
        "a plugin without programs is refused: {error}"
    );
}

#[gpui_kit::test]
fn a_plugin_with_the_programs_area_lists_saves_and_removes(cx: &mut TestAppContext) {
    let plugin = programs_plugin(&["programs"], FORWARD);
    open(cx, &[installed(plugin.path())]);
    let listed = forward(cx, "list", &json!([])).unwrap();
    assert!(listed.is_array(), "{listed}");

    forward(
        cx,
        "save",
        &json!([{ "name": "Agent", "line": "tool --acp", "acp": true }]),
    )
    .unwrap();
    let listed = forward(cx, "list", &json!([])).unwrap();
    let agent = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["label"] == "Agent")
        .unwrap();
    assert_eq!(agent["command"], "tool --acp");
    assert_eq!(agent["acp"], true);
    assert!(agent.get("path").is_none(), "raw host paths stay hidden");
    assert!(
        agent.get("icon").is_none(),
        "absolute icon paths stay hidden"
    );

    forward_remove(cx, "Agent").unwrap();
    let listed = forward(cx, "list", &json!([])).unwrap();
    assert!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["label"] != "Agent"),
        "{listed}"
    );
}

#[test]
fn an_icon_is_confined_inside_the_data_dir() {
    let data = tempfile::tempdir().unwrap();
    let icons = data.path().join("icons");
    std::fs::create_dir(&icons).unwrap();
    let icon = icons.join("agent.svg");
    std::fs::write(&icon, "<svg></svg>").unwrap();
    let confined = crate::programs::confine_icon(data.path(), "icons/agent.svg").unwrap();
    assert_eq!(confined, dunce::canonicalize(&icon).unwrap());
    for rel in [
        "",
        "../x.svg",
        "/etc/passwd",
        "a\\b.svg",
        "a/../b.svg",
        "./a.svg",
    ] {
        assert!(
            crate::programs::confine_icon(data.path(), rel).is_err(),
            "{rel} escapes"
        );
    }
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("evil.svg");
        std::fs::write(&target, "<svg></svg>").unwrap();
        std::os::unix::fs::symlink(&target, icons.join("link.svg")).unwrap();
        assert!(
            crate::programs::confine_icon(data.path(), "icons/link.svg").is_err(),
            "a symlink escaping dataDir is refused"
        );
    }
}

#[test]
fn the_programs_module_is_named_and_declared() {
    let data = tempfile::tempdir().unwrap();
    let module = crate::programs::module(data.path());
    assert_eq!(module.name(), "kagan/programs");
    let declarations = include_str!("../runtime/programs.d.ts");
    for call in ["list():", "save(input", "remove(name"] {
        assert!(
            declarations.contains(call),
            "{call} is declared: {declarations}"
        );
    }
}

#[gpui_kit::test]
fn a_saved_icon_inside_the_data_dir_lists_without_its_path(cx: &mut TestAppContext) {
    let plugin = programs_plugin(&["programs"], FORWARD);
    open(cx, &[installed(plugin.path())]);
    let data = cx.read(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .data_dir()
            .to_owned()
    });
    let plugin_data = data.join("plugins").join(super::ID).join("data");
    let icons = plugin_data.join("icons");
    std::fs::create_dir_all(&icons).unwrap();
    std::fs::write(icons.join("agent.svg"), "<svg></svg>").unwrap();
    forward(
        cx,
        "save",
        &json!([{ "name": "Agent", "line": "tool --acp", "acp": true, "icon": "icons/agent.svg" }]),
    )
    .unwrap();
    let listed = forward(cx, "list", &json!([])).unwrap();
    let agent = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["label"] == "Agent")
        .unwrap();
    assert_eq!(agent["acp"], true);
    assert!(agent.get("icon").is_none());

    let Ok(OpResult::Programs(list)) =
        run(cx, Op::Program(ProgramOp::Discover { project_id: None }))
    else {
        panic!("programs")
    };
    let saved = list
        .programs
        .iter()
        .find(|program| program.command == "tool --acp")
        .unwrap();
    assert!(saved.acp);
    assert!(saved.icon.is_some());
}
