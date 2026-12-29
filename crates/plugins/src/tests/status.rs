use std::path::Path;
use std::time::Duration;

use super::TestContext as TestAppContext;
use kg_core::{PluginRequest, Workspace};
use kg_domain::{Op, OpResult, PluginId, PluginOp, ThreadOp};
use serde_json::{Value, json};

use super::{
    answer_standalone, installed_at, open, plugin_op, real_host, real_script_plugin, thread,
    write_plugin,
};

const STATUS: &str = "dev.test.status";
const UNDECLARED: &str = "dev.test.undeclared";

const SCRIPT: &str = r#"
import { next, reply } from "kagan/jobs";
import { setStatus } from "kagan/host";

    __INIT__
    (async () => {
      for (;;) {
        const job = await next();
        if (job.kind !== "tool" || job.name !== "status") { reply(job.id, null); continue; }
        const input = job.input || {};
        try {
          if (input.op === "hide") { setStatus(null); reply(job.id, { text: "ok" }); }
          else if (input.op === "same") { setStatus("42%", { tone: "busy" }); reply(job.id, { text: "ok" }); }
          else if (input.op === "value") {
            try { setStatus(input.text, input.options); reply(job.id, { text: "ok" }); }
            catch (error) { reply(job.id, { text: String(error) }); }
          } else if (input.op === "refusals") {
            const cases = [
              ["empty", () => setStatus("", {})],
              ["space", () => setStatus("   ", {})],
              ["long", () => setStatus("x".repeat(121), {})],
              ["control", () => setStatus("a\nb", {})],
              ["bidi", () => setStatus("a\u202Eb", {})],
              ["tone", () => setStatus("ok", { tone: "loud" })],
              ["option", () => setStatus("ok", { top: "x" })],
              ["missing", () => setStatus()],
            ];
            const errors = {};
            for (const [name, run] of cases) {
              try { run(); errors[name] = "accepted"; } catch (error) { errors[name] = String(error); }
            }
            reply(job.id, { text: JSON.stringify(errors) });
          } else { reply(job.id, { text: "unknown" }); }
        } catch (error) { reply(job.id, { text: String(error) }); }
      }
    })();

"#;

fn status_plugin(root: &Path, id: &str, title: Option<&str>, initial: &str) {
    let mut manifest = json!({
        "id": id,
        "name": "Status",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "Show a line in the activity strip.",
        "powers": {},
        "tools": [{
            "name": "status",
            "description": "Change the status line",
            "input": "schemas/any.json",
            "scope": "all"
        }]
    });
    if let Some(title) = title {
        manifest["ui"] = json!({ "status": { "title": title } });
    }
    write_plugin(root, &manifest);
    std::fs::write(root.join("main.js"), SCRIPT.replace("__INIT__", initial)).unwrap();
}

fn items(cx: &mut TestAppContext) -> Vec<crate::StatusItem> {
    cx.read(|cx| {
        crate::PluginStrip::global(cx)
            .map_or_default(|strip| strip.read(cx).items().cloned().collect())
    })
}

fn open_busy(cx: &mut TestAppContext) -> tempfile::TempDir {
    let plugin = tempfile::tempdir().unwrap();
    status_plugin(
        plugin.path(),
        STATUS,
        Some("Usage"),
        r#"setStatus("42%", { tone: "busy" });"#,
    );
    open(cx, &[installed_at(plugin.path())]);
    plugin
}

fn call(cx: &mut TestAppContext, input: Value) -> String {
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::CallTool {
                id: thread(),
                name: "status".into(),
                input,
            }),
            cx,
        )
    });
    match cx.foreground_executor().block_test(task).unwrap() {
        OpResult::ToolReply { text, .. } => text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_declared_status_line_appears_after_boot_without_a_panel() {
    TestAppContext::run(|cx| {
        let _plugin = open_busy(cx);

        let [item] = items(cx).try_into().unwrap();
        assert_eq!(item.id.0, STATUS);
        assert_eq!(item.title, "Usage");
        assert_eq!(item.text, "42%");
        assert_eq!(item.tone, crate::StatusTone::Busy);
    });
}

#[test]
fn set_status_null_clears_the_item() {
    TestAppContext::run(|cx| {
        let _plugin = open_busy(cx);
        assert_eq!(items(cx).len(), 1);

        assert_eq!(call(cx, json!({ "op": "hide" })), "ok");
        assert!(items(cx).is_empty());
    });
}

#[test]
fn unloading_disabling_and_removing_clear_the_item() {
    TestAppContext::run(|cx| {
        let _plugin = open_busy(cx);
        let id = PluginId(STATUS.into());

        cx.update(|cx| {
            crate::PluginHost::global(cx).update(cx, |host, cx| host.unload(&id, cx));
        });
        assert!(items(cx).is_empty(), "unload left the line");

        let disabled = plugin_op(cx, PluginOp::Disable { id: id.clone() });
        cx.foreground_executor().block_test(disabled).unwrap();
        assert!(items(cx).is_empty());

        let enabled = plugin_op(cx, PluginOp::Enable { id: id.clone() });
        cx.foreground_executor().block_test(enabled).unwrap();
        assert_eq!(items(cx).len(), 1, "enable did not start the status line");

        let removed = plugin_op(
            cx,
            PluginOp::Remove {
                id,
                thread_id: None,
            },
        );
        answer_standalone(cx, "approve");
        cx.foreground_executor().block_test(removed).unwrap();
        assert!(items(cx).is_empty(), "remove left the line");
    });
}

#[test]
fn a_reload_replaces_the_item() {
    TestAppContext::run(|cx| {
        let plugin = open_busy(cx);
        assert_eq!(items(cx)[0].text, "42%");

        std::fs::write(
            plugin.path().join("main.js"),
            SCRIPT.replace("__INIT__", r#"setStatus("7%", { tone: "needs" });"#),
        )
        .unwrap();
        let reloaded = plugin_op(
            cx,
            PluginOp::Reload {
                id: PluginId(STATUS.into()),
                thread_id: None,
            },
        );
        cx.foreground_executor().block_test(reloaded).unwrap();

        let [item] = items(cx).try_into().unwrap();
        assert_eq!(item.text, "7%");
        assert_eq!(item.tone, crate::StatusTone::Needs);
    });
}

#[test]
fn a_plugin_without_the_manifest_key_is_refused_by_name() {
    TestAppContext::run(|cx| {
        let plugin = tempfile::tempdir().unwrap();
        status_plugin(plugin.path(), UNDECLARED, None, "");
        open(cx, &[installed_at(plugin.path())]);

        let error = call(cx, json!({ "op": "value", "text": "x" }));
        assert!(
            error.contains("plugin dev.test.undeclared has no status item; declare ui.status"),
            "{error}"
        );
        assert!(items(cx).is_empty());
    });
}

#[test]
fn a_refused_value_names_its_limit() {
    TestAppContext::run(|cx| {
        let _plugin = open_busy(cx);

        let errors: std::collections::BTreeMap<String, String> =
            serde_json::from_str(&call(cx, json!({ "op": "refusals" }))).unwrap();
        assert!(
            errors["empty"].contains("use null"),
            "{:?}",
            errors["empty"]
        );
        assert!(
            errors["space"].contains("use null"),
            "{:?}",
            errors["space"]
        );
        assert!(errors["long"].contains("120"), "{:?}", errors["long"]);
        assert!(
            errors["control"].contains("plain line"),
            "{:?}",
            errors["control"]
        );
        assert!(
            errors["bidi"].contains("plain line"),
            "{:?}",
            errors["bidi"]
        );
        assert!(
            errors["tone"].contains("quiet, busy, needs or failed"),
            "{:?}",
            errors["tone"]
        );
        assert!(
            errors["option"].contains("only tone"),
            "{:?}",
            errors["option"]
        );
        assert!(
            errors["missing"].contains("argument 1 is missing"),
            "{:?}",
            errors["missing"]
        );
    });
}

#[test]
fn the_same_value_does_not_notify() {
    TestAppContext::run(|cx| {
        let _plugin = open_busy(cx);

        let changes = crate::subscribe_strip_changes();
        assert_eq!(call(cx, json!({ "op": "same" })), "ok");
        cx.run_until_parked();
        let mut count = 0;
        while changes.try_recv().is_ok() {
            count += 1;
        }
        assert_eq!(count, 0, "the same status notified");
    });
}

#[test]
fn a_load_that_fails_after_set_status_leaves_no_stale_line() {
    TestAppContext::run(|cx| {
        let plugin = tempfile::tempdir().unwrap();
        status_plugin(
            plugin.path(),
            STATUS,
            Some("Usage"),
            r#"setStatus("stale"); throw new Error("boom");"#,
        );
        open(cx, &[installed_at(plugin.path())]);
        assert!(items(cx).is_empty(), "a failed load kept its line");
    });
}

#[test]
fn a_crashed_load_clears_the_line() {
    TestAppContext::run(|cx| {
        let plugin = tempfile::tempdir().unwrap();
        status_plugin(
            plugin.path(),
            STATUS,
            Some("Usage"),
            r#"setStatus("42%", { tone: "busy" }); setTimeout(() => { throw new Error("boom"); }, 100);"#,
        );
        open(cx, &[installed_at(plugin.path())]);
        assert_eq!(items(cx).len(), 1);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while !items(cx).is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "a crashed load kept its line"
            );
            cx.run_until_parked();
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(25));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let error = cx.read(|cx| {
            crate::PluginHost::global(cx)
                .read(cx)
                .status()
                .into_iter()
                .find(|status| status.id == PluginId(STATUS.into()))
                .and_then(|status| status.error)
        });
        assert!(
            error.as_deref().is_some_and(|text| text.contains("boom")),
            "{error:?}"
        );
    });
}

#[test]
fn the_secret_redaction_runs_before_the_line_is_shown() {
    TestAppContext::run(|cx| {
        let _plugin = open_busy(cx);
        let id = PluginId(STATUS.into());
        let secrets = cx.read(|cx| crate::PluginHost::global(cx).read(cx).secrets.clone());
        secrets.set(&id, "token", "hunter2").unwrap();

        assert_eq!(call(cx, json!({ "op": "value", "text": "hunter2" })), "ok");
        assert_eq!(items(cx)[0].text, "[secret]");
    });
}

#[test]
fn five_plugins_keep_their_id_order() {
    TestAppContext::run(|cx| {
        let plugins: Vec<tempfile::TempDir> = (1..=5)
            .map(|number| {
                let plugin = tempfile::tempdir().unwrap();
                status_plugin(
                    plugin.path(),
                    &format!("dev.test.status{number}"),
                    Some("Usage"),
                    r#"setStatus("42%", { tone: "busy" });"#,
                );
                plugin
            })
            .collect();
        let installed: Vec<_> = plugins
            .iter()
            .map(|plugin| installed_at(plugin.path()))
            .collect();
        open(cx, &installed);

        let ids: Vec<String> = items(cx).into_iter().map(|item| item.id.0).collect();
        assert_eq!(
            ids,
            [
                "dev.test.status1",
                "dev.test.status2",
                "dev.test.status3",
                "dev.test.status4",
                "dev.test.status5",
            ]
        );
    });
}

#[test]
fn a_declared_item_that_is_never_set_draws_nothing() {
    TestAppContext::run(|cx| {
        let plugin = tempfile::tempdir().unwrap();
        status_plugin(plugin.path(), STATUS, Some("Usage"), "");
        open(cx, &[installed_at(plugin.path())]);
        assert!(items(cx).is_empty());
    });
}

#[test]
fn every_tone_name_parses() {
    use crate::StatusTone::{Busy, Failed, Needs, Quiet};
    let parse = crate::strip::StatusTone::parse;
    assert_eq!(parse("quiet"), Some(Quiet));
    assert_eq!(parse("busy"), Some(Busy));
    assert_eq!(parse("needs"), Some(Needs));
    assert_eq!(parse("failed"), Some(Failed));
    assert_eq!(parse("loud"), None);
}

#[test]
fn a_tooltip_reaches_the_item_and_a_bad_one_is_refused() {
    TestAppContext::run(|cx| {
        let plugin = tempfile::tempdir().unwrap();
        status_plugin(plugin.path(), STATUS, Some("Usage"), "");
        open(cx, &[installed_at(plugin.path())]);

        call(
            cx,
            json!({ "op": "value", "text": "42%", "options": { "tone": "busy", "tooltip": "Tokens used" } }),
        );
        assert_eq!(items(cx)[0].tooltip.as_deref(), Some("Tokens used"));

        let refused = call(
            cx,
            json!({ "op": "value", "text": "42%", "options": { "tooltip": "a\nb" } }),
        );
        assert!(refused.contains("plain line"), "{refused}");
        assert_eq!(items(cx)[0].tooltip.as_deref(), Some("Tokens used"));
    });
}

#[test]
fn a_declared_status_command_reaches_the_item() {
    TestAppContext::run(|cx| {
        let plugin = tempfile::tempdir().unwrap();
        status_plugin(plugin.path(), STATUS, None, "");
        write_plugin(
            plugin.path(),
            &json!({
                "id": STATUS,
                "name": "Status",
                "version": "1.0.0",
                "kagan": ">=0.27.0",
                "entry": "main.js",
                "instructions": "Show a line in the activity strip.",
                "powers": {},
                "commands": [{ "id": "usage.refresh", "title": "Refresh usage" }],
                "ui": { "status": { "title": "Usage", "command": "usage.refresh" } },
                "tools": [{
                    "name": "status",
                    "description": "Change the status line",
                    "input": "schemas/any.json",
                    "scope": "all"
                }]
            }),
        );
        std::fs::write(
            plugin.path().join("main.js"),
            SCRIPT.replace("__INIT__", ""),
        )
        .unwrap();
        open(cx, &[installed_at(plugin.path())]);

        call(cx, json!({ "op": "value", "text": "42%", "options": {} }));
        assert_eq!(items(cx)[0].command.as_deref(), Some("usage.refresh"));
    });
}

const GHOST_SCRIPT: &str = r#"
import { setStatus } from "kagan/host";
let n = 0;
setInterval(() => { const end = Date.now() + 8; while (Date.now() < end) {} setStatus("n" + n++); }, 10);
"#;

#[test]
fn disabling_a_busy_status_plugin_leaves_no_ghost_line() {
    let dir = real_script_plugin(
        "dev.test.ghost",
        &json!({ "ui": { "status": { "title": "Ghost" } } }),
        GHOST_SCRIPT,
    );
    let live = real_host(&[installed_at(dir.path())]);
    let id = PluginId("dev.test.ghost".into());
    let mut ghosts = 0;
    for round in 0..8 {
        std::thread::sleep(Duration::from_millis(15 + round));
        futures::executor::block_on(crate::host::dispatch(
            &live.host,
            PluginRequest::Plugin(PluginOp::Disable { id: id.clone() }, None),
        ))
        .unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let left = crate::PluginStrip::global(&())
            .unwrap()
            .read(&())
            .items()
            .count();
        let active = live.host.read(&()).active.contains_key(&id);
        if left > 0 && !active {
            ghosts += 1;
        }
        futures::executor::block_on(crate::host::dispatch(
            &live.host,
            PluginRequest::Plugin(PluginOp::Enable { id: id.clone() }, None),
        ))
        .unwrap();
    }
    assert_eq!(ghosts, 0, "a disabled plugin left a status line behind");
}
