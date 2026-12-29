use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::TestContext as TestAppContext;
use kg_domain::{Op, OpResult, PluginId, PluginOp, ThreadOp};
use kg_script::ScriptErrorKind;
use serde_json::{Value, json};

use crate::runtime::host::engine::{FOREGROUND_SHARE, FOREGROUND_WINDOW};

use super::{
    ID, answer_standalone, dispatched, installed, installed_at, open, open_kept, plugin_op,
    probe_plugin, real_host, real_load, real_probe, real_script_plugin, run, thread, write_plugin,
};

const ENGINE_SCRIPT: &str = r#"
import { next, reply } from "kagan/jobs";
import { readFile } from "fs/promises";

(async () => {
  for (;;) {
    const job = await next();
    if (job.name !== "probe") { reply(job.id, null); continue; }
    const op = job.input && job.input.op;
    if (op === "arm-throw") {
      setInterval(() => { throw new Error("tick boom"); }, 0);
      reply(job.id, { text: "armed" });
    } else if (op === "arm-loop") {
      setInterval(() => { for (;;) {} }, 0);
      reply(job.id, { text: "armed" });
    } else if (op === "many") {
      setTimeout(() => {
        for (let i = 0; i < 12; i++) {
          readFile(`missing-${i}`).then(() => {}, () => {
            const end = Date.now() + 1;
            while (Date.now() < end) {}
          });
        }
      }, 100);
      reply(job.id, { text: "started" });
    } else if (op === "job-loop") {
      queueMicrotask(() => { for (;;) {} });
      reply(job.id, { text: "queued" });
    } else if (op === "timer-loop") {
      setTimeout(() => { for (;;) {} }, 0);
      reply(job.id, { text: "queued" });
    } else if (op === "ping") {
      reply(job.id, { text: "pong" });
    } else {
      reply(job.id, { text: "unknown" });
    }
  }
})();
"#;

fn tick_script(tick: &str) -> String {
    format!(
        r#"
import {{ next, reply }} from "kagan/jobs";
let ticks = 0;
setInterval(() => {{
  ticks += 1;
  console.log(`tick:${{ticks}}`);
  {tick}
}}, 20);
(async () => {{
  for (;;) {{
    const job = await next();
    if (job.name === "probe" && job.input && job.input.op === "ping") {{
      reply(job.id, {{ text: "pong" }});
    }} else {{
      reply(job.id, null);
    }}
  }}
}})();
"#
    )
}

fn probe(cx: &mut TestAppContext, input: Value) -> String {
    let result = super::probe_call(cx, input).unwrap();
    let OpResult::ToolReply { text, is_error } = result else {
        panic!("not a tool reply")
    };
    assert!(!is_error, "{text}");
    text
}

fn ping_replied(cx: &mut TestAppContext, deadline: Duration) -> bool {
    let receive = dispatched(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "probe".into(),
            input: json!({ "op": "ping" }),
        }),
    );
    let limit = Instant::now() + deadline;
    while Instant::now() < limit {
        cx.run_until_parked();
        if let Ok(result) = receive.try_recv() {
            let OpResult::ToolReply { text, is_error } = result.unwrap() else {
                panic!("not a tool reply");
            };
            assert!(!is_error, "{text}");
            assert_eq!(text, "pong");
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

fn unload(cx: &mut TestAppContext) {
    let id = PluginId(ID.into());
    cx.update(|cx| {
        let host = cx.global::<crate::PluginHostGlobal>().0.clone();
        host.update(cx, |host, cx| host.unload(&id, cx));
    });
}

fn reload(cx: &mut TestAppContext, id: &str) {
    run(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId(id.into()),
            thread_id: None,
        }),
    )
    .unwrap();
}

fn plugin_log_for(cx: &mut TestAppContext, id: &str) -> String {
    let data_dir = cx.read(|cx| {
        cx.global::<crate::PluginHostGlobal>()
            .0
            .read(cx)
            .data_dir
            .clone()
    });
    let path = kg_core::plugin_log_file(&data_dir, &PluginId(id.into()));
    std::fs::read_to_string(path).unwrap_or_default()
}

fn plugin_log(cx: &mut TestAppContext) -> String {
    plugin_log_for(cx, ID)
}

fn hog_plugin(id: &str, script: &str, status: bool) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut manifest = json!({
        "id": id,
        "name": "Hog",
        "version": "1.0.0",
        "kagan": ">=0.27.0",
        "entry": "main.js",
        "instructions": "Hog the UI thread.",
        "powers": {}
    });
    if status {
        manifest["ui"] = json!({ "status": { "title": "Hog" } });
    }
    write_plugin(dir.path(), &manifest);
    std::fs::write(dir.path().join("main.js"), script).unwrap();
    dir
}

#[test]
fn a_zero_delay_throwing_interval_does_not_freeze_the_host() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], ENGINE_SCRIPT);
        open(cx, &[installed(plugin.path())]);
        assert_eq!(probe(cx, json!({ "op": "arm-throw" })), "armed");
        let error = wait_for_fault_kind(cx, ID, Some(ScriptErrorKind::Thrown));
        assert!(error.contains("tick boom"), "{error}");
        reload(cx, ID);
        assert!(
            ping_replied(cx, Duration::from_secs(3)),
            "the host stopped serving jobs after a throwing zero-delay interval"
        );
        unload(cx);
    });
}

#[test]
fn a_zero_delay_busy_interval_does_not_freeze_the_host() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], ENGINE_SCRIPT);
        open(cx, &[installed(plugin.path())]);
        assert_eq!(probe(cx, json!({ "op": "arm-loop" })), "armed");
        let _ = wait_for_fault_kind(cx, ID, Some(ScriptErrorKind::Budget));
        reload(cx, ID);
        assert!(
            ping_replied(cx, Duration::from_secs(5)),
            "the host stopped serving jobs after a busy zero-delay interval"
        );
        unload(cx);
    });
}

#[test]
fn many_pending_deliveries_leave_the_foreground_responsive() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], ENGINE_SCRIPT);
        open(cx, &[installed(plugin.path())]);
        assert_eq!(probe(cx, json!({ "op": "many" })), "started");
        let started = Instant::now();
        let beats: Arc<Mutex<Vec<Duration>>> = Arc::new(Mutex::new(Vec::new()));
        let slot = beats.clone();
        let background = cx.background_executor.clone();
        let heartbeat = cx.foreground_executor().spawn(async move {
            while started.elapsed() < Duration::from_secs(3) {
                background.timer(Duration::ZERO).await;
                slot.lock().unwrap().push(started.elapsed());
            }
        });
        cx.executor().advance_clock(Duration::from_millis(120));
        assert!(
            ping_replied(cx, Duration::from_secs(6)),
            "the next job never ran while many deliveries were pending"
        );
        let beats = beats.lock().unwrap().clone();
        let first = beats.first().copied().expect("foreground never ran");
        assert!(
            first < Duration::from_secs(1),
            "the foreground waited {first:?} before another task ran"
        );
        let gap = beats
            .windows(2)
            .map(|pair| pair[1].saturating_sub(pair[0]))
            .max()
            .unwrap_or_default();
        assert!(
            gap < Duration::from_millis(1800),
            "the foreground stopped yielding for {gap:?}"
        );
        drop(heartbeat);
        unload(cx);
    });
}

#[test]
fn unloading_a_plugin_cancels_its_timers() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], &tick_script(""));
        open(cx, &[installed(plugin.path())]);
        assert_eq!(probe(cx, json!({ "op": "ping" })), "pong");
        let mut seen = false;
        for _ in 0..100 {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(25));
            std::thread::sleep(Duration::from_millis(5));
            if plugin_log(cx).contains("tick:") {
                seen = true;
                break;
            }
        }
        assert!(seen, "the interval never ticked: {}", plugin_log(cx));
        unload(cx);
        let stopped = plugin_log(cx);
        for _ in 0..10 {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(100));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(plugin_log(cx), stopped, "timers kept firing after unload");
    });
}

fn fault(cx: &mut TestAppContext, id: &str) -> Option<(Option<ScriptErrorKind>, String)> {
    let id = PluginId(id.into());
    cx.read(|cx| {
        cx.global::<crate::PluginHostGlobal>()
            .0
            .read(cx)
            .active
            .get(&id)
            .and_then(|active| {
                active
                    .fault
                    .as_ref()
                    .map(|message| (active.fault_kind, message.clone()))
            })
    })
}

fn wait_for_fault_kind(cx: &mut TestAppContext, id: &str, kind: Option<ScriptErrorKind>) -> String {
    wait_for_fault(cx, id, Duration::from_secs(6), |found| found == kind)
}

fn wait_for_fault(
    cx: &mut TestAppContext,
    id: &str,
    timeout: Duration,
    accept: impl Fn(Option<ScriptErrorKind>) -> bool,
) -> String {
    let deadline = Instant::now() + timeout;
    loop {
        cx.run_until_parked();
        if let Some((found, message)) = fault(cx, id)
            && accept(found)
        {
            return message;
        }
        assert!(
            Instant::now() < deadline,
            "no runtime failure reached the plugin row for {id}"
        );
        cx.executor().advance_clock(Duration::from_millis(25));
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_for_thrown_error(cx: &mut TestAppContext) -> String {
    wait_for_fault(cx, ID, Duration::from_secs(3), |found| {
        found == Some(ScriptErrorKind::Thrown)
    })
}

fn write_failure_marker(data: &std::path::Path, id: &str) -> std::path::PathBuf {
    let marker = kg_core::plugin_dir(data, &PluginId(id.into())).join("runtime-failed");
    std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
    std::fs::write(&marker, "used too much of the UI thread").unwrap();
    marker
}

fn assert_budget_reason(error: &str) {
    assert!(error.contains("ran too long"), "{error}");
    assert!(error.contains("reload it to try again"), "{error}");
}

#[test]
fn a_crashed_plugin_drops_its_timers() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], &tick_script("  throw new Error(\"tick boom\");"));
        open(cx, &[installed(plugin.path())]);
        assert_eq!(probe(cx, json!({ "op": "ping" })), "pong");
        let error = wait_for_thrown_error(cx);
        assert!(error.contains("tick boom"), "{error}");
        for _ in 0..200 {
            cx.run_until_parked();
            if plugin_log(cx).contains("tick:1") {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let stopped = plugin_log(cx);
        assert!(stopped.contains("tick:1"), "{stopped}");
        for _ in 0..10 {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(100));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            plugin_log(cx),
            stopped,
            "timers kept firing after the crash"
        );
        unload(cx);
    });
}

#[test]
fn a_job_budget_failure_reaches_the_plugin_row_and_clears_on_reload() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], ENGINE_SCRIPT);
        open(cx, &[installed(plugin.path())]);
        assert_eq!(probe(cx, json!({ "op": "job-loop" })), "queued");
        let error = wait_for_fault_kind(cx, ID, Some(ScriptErrorKind::Budget));
        assert_budget_reason(&error);
        let warnings = super::status_warnings(cx);
        assert!(
            warnings.iter().any(|line| line.contains(ID)),
            "{warnings:?}"
        );
        reload(cx, ID);
        assert_eq!(
            super::status_error(cx, ID),
            None,
            "reload kept the old failure"
        );
    });
}

#[test]
fn a_timer_budget_failure_reaches_the_plugin_row() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], ENGINE_SCRIPT);
        open(cx, &[installed(plugin.path())]);
        assert_eq!(probe(cx, json!({ "op": "timer-loop" })), "queued");
        let error = wait_for_fault_kind(cx, ID, Some(ScriptErrorKind::Budget));
        assert_budget_reason(&error);
        unload(cx);
    });
}

#[test]
fn a_450ms_interval_plugin_fails_within_the_window_while_a_job_is_served() {
    TestAppContext::run(|cx| {
        let healthy = probe_plugin(&[], ENGINE_SCRIPT);
        let hog = hog_plugin(
            "dev.test.hog",
            "setInterval(() => { const t = Date.now(); while (Date.now() - t < 450) {} }, 0);",
            true,
        );
        open(cx, &[installed(healthy.path()), installed_at(hog.path())]);
        let started = Instant::now();
        assert!(
            ping_replied(cx, Duration::from_secs(1)),
            "the host did not serve a job while the 450 ms interval plugin ran"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "a job took {:?} while the 450 ms interval plugin ran",
            started.elapsed()
        );
        let error = wait_for_fault_kind(cx, "dev.test.hog", Some(ScriptErrorKind::Budget));
        assert_budget_reason(&error);
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the 450 ms interval plugin failed after the 5 s window: {:?}",
            started.elapsed()
        );
    });
}

#[test]
fn a_plugin_over_the_foreground_share_is_stopped_with_a_plain_reason() {
    TestAppContext::run(|cx| {
        let hog = hog_plugin(
            "dev.test.hog",
            "setInterval(() => { let total = 0; for (let i = 0; i < 2000000; i++) total = (total + i * 3) | 0; if (total === -1) throw new Error(); }, 0);",
            true,
        );
        open(cx, &[installed_at(hog.path())]);
        let error = wait_for_fault(cx, "dev.test.hog", Duration::from_secs(6), |found| {
            found.is_none() || found == Some(ScriptErrorKind::Budget)
        });
        let kind = fault(cx, "dev.test.hog").and_then(|(kind, _)| kind);
        match kind {
            Some(ScriptErrorKind::Budget) => assert_budget_reason(&error),
            None => {
                let share = FOREGROUND_SHARE * 100.0;
                assert!(error.contains("plugin engine thread"), "{error}");
                assert!(error.contains(&format!("{share:.0}%")), "{error}");
                assert!(error.contains("it was stopped"), "{error}");
                assert!(error.contains("reload it to try again"), "{error}");
                assert!(
                    error.contains(&format!(
                        "over the last {} seconds",
                        FOREGROUND_WINDOW.as_secs()
                    )),
                    "{error}"
                );
            }
            other => panic!("unexpected failure kind {other:?}: {error}"),
        }
    });
}

#[test]
fn a_runtime_failed_plugin_stays_failed_until_the_person_reloads_it() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], ENGINE_SCRIPT);
        open(cx, &[installed(plugin.path())]);
        assert_eq!(probe(cx, json!({ "op": "arm-throw" })), "armed");
        let _ = wait_for_fault_kind(cx, ID, Some(ScriptErrorKind::Thrown));
        let refused = run(
            cx,
            Op::Thread(ThreadOp::CallTool {
                id: thread(),
                name: "probe".into(),
                input: json!({ "op": "ping" }),
            }),
        )
        .unwrap_err();
        assert!(refused.to_string().contains("failed earlier"), "{refused}");
        assert!(!plugin_log(cx).contains("tick:2"));
        reload(cx, ID);
        assert!(ping_replied(cx, Duration::from_secs(3)));
    });
}

#[test]
fn a_restart_keeps_a_failed_status_plugin_unloaded_until_reload() {
    TestAppContext::run(|cx| {
        let id = "dev.test.hog";
        let plugin = hog_plugin(id, "console.log(\"started\");", true);
        let data = tempfile::tempdir().unwrap();
        write_failure_marker(data.path(), id);
        let path = data.path().to_path_buf();
        open_kept(cx, &path, data, &[installed_at(plugin.path())]);
        let loaded = cx.read(|cx| {
            cx.global::<crate::PluginHostGlobal>()
                .0
                .read(cx)
                .is_loaded(&PluginId(id.into()))
        });
        assert!(!loaded, "a persisted failure auto-loaded on restart");
        let error = super::status_error(cx, id);
        assert!(
            error
                .as_deref()
                .is_some_and(|error| error.contains("failed earlier")),
            "{error:?}"
        );
        reload(cx, id);
        assert!(plugin_log_for(cx, id).contains("started"));
    });
}

#[test]
fn removing_a_failed_plugin_clears_its_marker() {
    TestAppContext::run(|cx| {
        let id = "dev.test.hog";
        let plugin = hog_plugin(id, "console.log(\"started\");", false);
        let data = tempfile::tempdir().unwrap();
        let marker = write_failure_marker(data.path(), id);
        let path = data.path().to_path_buf();
        open_kept(cx, &path, data, &[installed_at(plugin.path())]);
        let removed = plugin_op(
            cx,
            PluginOp::Remove {
                id: PluginId(id.into()),
                thread_id: None,
            },
        );
        answer_standalone(cx, "approve");
        cx.run_until_parked();
        cx.foreground_executor().block_test(removed).unwrap();
        assert!(!marker.exists(), "remove kept the failure marker");
    });
}

#[test]
fn a_disabled_plugin_ignores_an_old_failure_marker() {
    TestAppContext::run(|cx| {
        let id = "dev.test.hog";
        let plugin = hog_plugin(id, "console.log(\"started\");", false);
        let mut record = installed_at(plugin.path());
        record.enabled = false;
        let data = tempfile::tempdir().unwrap();
        write_failure_marker(data.path(), id);
        let path = data.path().to_path_buf();
        open_kept(cx, &path, data, &[record]);
        let error = super::status_error(cx, id);
        assert!(error.is_none(), "{error:?}");
    });
}

const LONG_TIMER: &str = r#"
import { next, reply } from "kagan/jobs";
setTimeout(() => {}, 3600000);
(async () => { for (;;) { const job = await next(); reply(job.id, { text: "ok" }); } })();
"#;

#[test]
fn a_long_timer_does_not_leak_a_task_for_each_job() {
    let dir = real_script_plugin("dev.test.timer", &json!({}), LONG_TIMER);
    let live = real_host(&[installed_at(dir.path())]);
    real_load(&live.host, "dev.test.timer");
    let kg_core::Runtime::Tokio(handle) = live.host.runtime() else {
        panic!("the real host runs on tokio");
    };
    std::thread::sleep(Duration::from_millis(300));
    let before = handle.metrics().num_alive_tasks();
    for _ in 0..500 {
        assert_eq!(real_probe(&live.host, "dev.test.timer"), "ok");
    }
    std::thread::sleep(Duration::from_millis(300));
    let after = handle.metrics().num_alive_tasks();
    futures::executor::block_on(crate::host::dispatch(
        &live.host,
        kg_core::PluginRequest::Plugin(
            PluginOp::Disable {
                id: PluginId("dev.test.timer".into()),
            },
            None,
        ),
    ))
    .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let disabled = handle.metrics().num_alive_tasks();
    assert!(
        after < before + 50,
        "tasks grew from {before} to {after} over 500 jobs"
    );
    assert!(
        disabled < before + 50,
        "tasks stayed at {disabled} after disable (before {before})"
    );
}
