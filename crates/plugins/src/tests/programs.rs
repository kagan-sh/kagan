use std::time::Duration;

use super::TestContext as TestAppContext;
use kg_domain::{Op, OpResult, ProgramOp};
use serde_json::json;

use super::{
    answer_standalone, forward_plugin, forward_script, installed, open, run, sample_manifest,
};

fn programs_plugin(areas: &[&str], script: &str) -> tempfile::TempDir {
    let mut powers = sample_manifest()["powers"].clone();
    powers["areas"] = json!(areas);
    forward_plugin(script, powers)
}

fn forward_script_for_programs() -> String {
    forward_script("import * as programs from \"kagan/programs\";", "programs")
}

fn save_and_find(cx: &mut TestAppContext, entry: &serde_json::Value) -> serde_json::Value {
    forward(cx, "save", &json!([entry])).unwrap();
    let listed = forward(cx, "list", &json!([])).unwrap();
    listed
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["label"] == "Agent")
        .unwrap()
        .clone()
}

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

#[test]
fn a_plugin_without_the_programs_area_cannot_import_it() {
    TestAppContext::run(|cx| {
        let plugin = programs_plugin(&["threads"], &forward_script_for_programs());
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
    });
}

#[test]
fn a_plugin_with_the_programs_area_lists_saves_and_removes() {
    TestAppContext::run(|cx| {
        let plugin = programs_plugin(&["programs"], &forward_script_for_programs());
        open(cx, &[installed(plugin.path())]);
        let listed = forward(cx, "list", &json!([])).unwrap();
        assert!(listed.is_array(), "{listed}");

        let agent = save_and_find(
            cx,
            &json!({ "name": "Agent", "line": "tool --acp", "acp": true }),
        );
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
    });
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

#[test]
fn a_saved_icon_inside_the_data_dir_lists_without_its_path() {
    TestAppContext::run(|cx| {
        let plugin = programs_plugin(&["programs"], &forward_script_for_programs());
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
        let agent = save_and_find(
            cx,
            &json!({ "name": "Agent", "line": "tool --acp", "acp": true, "icon": "icons/agent.svg" }),
        );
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
    });
}
