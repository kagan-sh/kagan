use super::TestContext as TestAppContext;
use kg_core::Workspace;
use kg_domain::{Op, OpResult, PluginId, PluginOp, ThreadId, ThreadOp};
use serde_json::{Value, json};

use super::{installed_at, open, plugin_op, thread, write_plugin};

const PLUGIN: &str = "dev.test.toggles";

const SCRIPT: &str = r#"
import { next, reply } from "kagan/jobs";
import { setCommandState, setCommandTitle } from "kagan/host";

    __INIT__
    (async () => {
      for (;;) {
        const job = await next();
        if (job.kind !== "tool" || job.name !== "probe") { reply(job.id, null); continue; }
        const input = job.input || {};
        try {
          if (input.op === "state") {
            setCommandState(input.id, input.options);
            reply(job.id, { text: "ok" });
          } else if (input.op === "title") {
            setCommandTitle(input.id, input.text, input.options);
            reply(job.id, { text: "ok" });
          } else if (input.op === "refusals") {
            const cases = [
              ["long", () => setCommandTitle("stage", "x".repeat(41))],
              ["control", () => setCommandTitle("stage", "a\nb")],
              ["bidi", () => setCommandTitle("stage", "a\u202Eb")],
              ["empty", () => setCommandTitle("stage", "")],
              ["space", () => setCommandTitle("stage", "   ")],
              ["state_action", () => setCommandState("plain", { on: true })],
              ["state_missing", () => setCommandState("missing", { on: true })],
              ["state_option", () => setCommandState("stage", { on: true, extra: 1 })],
              ["state_on", () => setCommandState("stage", { on: "yes" })],
              ["title_option", () => setCommandTitle("stage", "Ok", { extra: 1 })],
              ["title_missing", () => setCommandTitle("missing", "Ok")],
            ];
            const errors = Object.fromEntries(cases.map(([name, run]) => {
              try { run(); return [name, "accepted"]; }
              catch (failure) { return [name, String(failure)]; }
            }));
            reply(job.id, { text: JSON.stringify(errors) });
          } else {
            reply(job.id, { text: "unknown" });
          }
        } catch (failure) {
          reply(job.id, { text: String(failure) });
        }
      }
    })();

"#;

fn toggle_plugin(initial: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let manifest = json!({
        "id": PLUGIN,
        "name": "Toggles",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "Toggle a prompt command.",
        "powers": {},
        "commands": [
            { "id": "stage", "title": "Stage", "kind": "toggle", "when": "thread", "prompt": true },
            { "id": "plain", "title": "Plain", "when": "thread", "prompt": true }
        ],
        "tools": [{
            "name": "probe",
            "description": "Change command state",
            "input": "schemas/any.json",
            "scope": "all"
        }]
    });
    write_plugin(dir.path(), &manifest);
    std::fs::write(
        dir.path().join("main.js"),
        SCRIPT.replace("__INIT__", initial),
    )
    .unwrap();
    dir
}

fn call(cx: &mut TestAppContext, input: Value) -> String {
    let op = Op::Thread(ThreadOp::CallTool {
        id: thread(),
        name: "probe".into(),
        input,
    });
    let task = cx.update(|cx| Workspace::dispatch(op, cx));
    match cx.foreground_executor().block_test(task).unwrap() {
        OpResult::ToolReply { text, .. } => text,
        other => panic!("{other:?}"),
    }
}

fn command_on(cx: &mut TestAppContext, plugin: &PluginId, thread: Option<&ThreadId>) -> bool {
    cx.read(|cx| {
        crate::PluginHost::global(cx)
            .read(cx)
            .command_on(plugin, "stage", thread)
    })
}

fn command_title(cx: &mut TestAppContext, plugin: &PluginId, thread: Option<&ThreadId>) -> String {
    cx.read(|cx| {
        let host = crate::PluginHost::global(cx);
        let host = host.read(cx);
        let command = host
            .commands()
            .into_iter()
            .find(|command| command.plugin == *plugin && command.id == "stage")
            .expect("the stage command");
        host.command_title(&command, thread).to_owned()
    })
}

fn setup(cx: &mut TestAppContext, initial: &str) -> tempfile::TempDir {
    let plugin = toggle_plugin(initial);
    open(cx, &[installed_at(plugin.path())]);
    plugin
}

#[test]
fn toggle_state_resolves_per_thread_over_global_state() {
    TestAppContext::run(|cx| {
        let _plugin = setup(cx, "");
        let id = PluginId(PLUGIN.into());
        let other = ThreadId("thr_other".into());
        assert!(!command_on(cx, &id, None));
        assert!(!command_on(cx, &id, Some(&thread())));

        assert_eq!(
            call(
                cx,
                json!({ "op": "state", "id": "stage", "options": { "on": true } })
            ),
            "ok"
        );
        assert!(command_on(cx, &id, None));
        assert!(command_on(cx, &id, Some(&thread())));
        assert!(command_on(cx, &id, Some(&other)));

        assert_eq!(
            call(
                cx,
                json!({ "op": "state", "id": "stage", "options": { "on": false, "threadId": thread().0 } })
            ),
            "ok"
        );
        assert!(!command_on(cx, &id, Some(&thread())));
        assert!(command_on(cx, &id, Some(&other)));
        assert!(command_on(cx, &id, None));

        assert_eq!(
            call(
                cx,
                json!({ "op": "state", "id": "stage", "options": { "on": true, "threadId": other.0 } })
            ),
            "ok"
        );
        assert_eq!(
            call(
                cx,
                json!({ "op": "state", "id": "stage", "options": { "on": false } })
            ),
            "ok"
        );
        assert!(!command_on(cx, &id, None));
        assert!(!command_on(cx, &id, Some(&thread())));
        assert!(command_on(cx, &id, Some(&other)));
    });
}

#[test]
fn command_titles_redact_validate_and_resolve_per_thread() {
    TestAppContext::run(|cx| {
        let _plugin = setup(cx, "");
        let id = PluginId(PLUGIN.into());
        let secrets = cx.read(|cx| crate::PluginHost::global(cx).read(cx).secrets.clone());
        secrets.set(&id, "token", "hunter2").unwrap();

        assert_eq!(
            call(
                cx,
                json!({ "op": "title", "id": "stage", "text": "hunter2" })
            ),
            "ok"
        );
        assert_eq!(command_title(cx, &id, None), "[secret]");

        assert_eq!(
            call(
                cx,
                json!({ "op": "title", "id": "stage", "text": "Global" })
            ),
            "ok"
        );
        assert_eq!(
            call(
                cx,
                json!({ "op": "title", "id": "stage", "text": "Thread", "options": { "threadId": thread().0 } })
            ),
            "ok"
        );
        let other = ThreadId("thr_other".into());
        assert_eq!(command_title(cx, &id, None), "Global");
        assert_eq!(command_title(cx, &id, Some(&thread())), "Thread");
        assert_eq!(command_title(cx, &id, Some(&other)), "Global");

        let errors: std::collections::BTreeMap<String, String> =
            serde_json::from_str(&call(cx, json!({ "op": "refusals" }))).unwrap();
        for (case, needle) in [
            ("long", "40"),
            ("control", "plain line"),
            ("bidi", "plain line"),
            ("empty", "needs a title"),
            ("space", "needs a title"),
            ("state_action", "not a toggle"),
            ("state_missing", "no command missing"),
            ("state_option", "only on and threadId"),
            ("state_on", "true or false"),
            ("title_option", "only threadId"),
            ("title_missing", "no command missing"),
        ] {
            assert!(errors[case].contains(needle), "{case}: {:?}", errors[case]);
        }
    });
}

#[test]
fn unload_and_reload_clear_command_state_and_title() {
    TestAppContext::run(|cx| {
        let _plugin = setup(cx, "");
        let id = PluginId(PLUGIN.into());
        assert_eq!(
            call(
                cx,
                json!({ "op": "state", "id": "stage", "options": { "on": true } })
            ),
            "ok"
        );
        assert_eq!(
            call(cx, json!({ "op": "title", "id": "stage", "text": "Live" })),
            "ok"
        );
        assert!(command_on(cx, &id, None));
        assert_eq!(command_title(cx, &id, None), "Live");

        cx.update(|cx| {
            crate::PluginHost::global(cx).update(cx, |host, cx| host.unload(&id, cx));
        });
        assert!(!command_on(cx, &id, None));
        assert_eq!(command_title(cx, &id, None), "Stage");

        assert_eq!(
            call(
                cx,
                json!({ "op": "state", "id": "stage", "options": { "on": true } })
            ),
            "ok"
        );
        assert!(command_on(cx, &id, None));
        let reloaded = plugin_op(
            cx,
            PluginOp::Reload {
                id: id.clone(),
                thread_id: None,
            },
        );
        cx.foreground_executor().block_test(reloaded).unwrap();
        assert!(!command_on(cx, &id, None));
        assert_eq!(command_title(cx, &id, None), "Stage");
    });
}

#[test]
fn a_load_that_fails_after_command_state_leaves_no_stale_toggle_or_title() {
    TestAppContext::run(|cx| {
        let _plugin = setup(
            cx,
            r#"setCommandState("stage", { on: true }); setCommandTitle("stage", "Broken"); throw new Error("boom");"#,
        );
        let id = PluginId(PLUGIN.into());
        let loaded =
            cx.update(|cx| crate::PluginHost::global(cx).update(cx, |host, cx| host.load(&id, cx)));
        let Err(err) = cx.foreground_executor().block_test(loaded) else {
            panic!("a top-level throw must fail the load");
        };
        assert!(err.to_string().contains("boom"), "{err}");
        assert!(!command_on(cx, &id, None));
        assert_eq!(command_title(cx, &id, None), "Stage");
    });
}
