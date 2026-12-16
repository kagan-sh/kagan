use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui_kit::TestAppContext;
use kg_domain::{Op, OpResult, PluginId, PluginOp, ThreadOp};
use serde_json::{Value, json};

use super::{ID, answered, dispatched, installed, open, probe_plugin, run, thread};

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
            const end = Date.now() + 200;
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

const TICK_SCRIPT: &str = r#"
import { next, reply } from "kagan/jobs";
let ticks = 0;
setInterval(() => {
  ticks += 1;
  console.log(`tick:${ticks}`);
}, 20);
(async () => {
  for (;;) {
    const job = await next();
    if (job.name === "probe" && job.input && job.input.op === "ping") {
      reply(job.id, { text: "pong" });
    } else {
      reply(job.id, null);
    }
  }
})();
"#;

const THROWING_TICK_SCRIPT: &str = r#"
import { next, reply } from "kagan/jobs";
let ticks = 0;
setInterval(() => {
  ticks += 1;
  console.log(`tick:${ticks}`);
  throw new Error("tick boom");
}, 20);
(async () => {
  for (;;) {
    const job = await next();
    if (job.name === "probe" && job.input && job.input.op === "ping") {
      reply(job.id, { text: "pong" });
    } else {
      reply(job.id, null);
    }
  }
})();
"#;

fn probe(cx: &mut TestAppContext, input: Value) -> String {
    let result = answered(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "probe".into(),
            input,
        }),
    )
    .unwrap();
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

fn plugin_log(cx: &mut TestAppContext) -> String {
    let data_dir = cx.read(|cx| {
        cx.global::<crate::PluginHostGlobal>()
            .0
            .read(cx)
            .data_dir
            .clone()
    });
    let path = kg_core::plugin_log_file(&data_dir, &PluginId(ID.into()));
    std::fs::read_to_string(path).unwrap_or_default()
}

#[gpui_kit::test]
fn a_zero_delay_throwing_interval_does_not_freeze_the_host(cx: &mut TestAppContext) {
    let plugin = probe_plugin(&[], ENGINE_SCRIPT);
    open(cx, &[installed(plugin.path())]);
    assert_eq!(probe(cx, json!({ "op": "arm-throw" })), "armed");
    assert!(
        ping_replied(cx, Duration::from_secs(3)),
        "the host stopped serving jobs after a throwing zero-delay interval"
    );
    unload(cx);
}

#[gpui_kit::test]
fn a_zero_delay_busy_interval_does_not_freeze_the_host(cx: &mut TestAppContext) {
    let plugin = probe_plugin(&[], ENGINE_SCRIPT);
    open(cx, &[installed(plugin.path())]);
    assert_eq!(probe(cx, json!({ "op": "arm-loop" })), "armed");
    assert!(
        ping_replied(cx, Duration::from_secs(5)),
        "the host stopped serving jobs after a busy zero-delay interval"
    );
    unload(cx);
}

#[gpui_kit::test]
fn many_pending_deliveries_leave_the_foreground_responsive(cx: &mut TestAppContext) {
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
}

#[gpui_kit::test]
fn unloading_a_plugin_cancels_its_timers(cx: &mut TestAppContext) {
    let plugin = probe_plugin(&[], TICK_SCRIPT);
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
}

fn status_error(cx: &mut TestAppContext) -> Option<String> {
    cx.read(|cx| {
        cx.global::<crate::PluginHostGlobal>()
            .0
            .read(cx)
            .status()
            .into_iter()
            .find(|status| status.id == PluginId(ID.into()))
            .and_then(|status| status.error)
    })
}

fn wait_for_status_error(cx: &mut TestAppContext) -> String {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        cx.run_until_parked();
        if let Some(error) = status_error(cx)
            && error.contains("time budget")
        {
            return error;
        }
        assert!(
            Instant::now() < deadline,
            "no runtime failure reached the plugin row"
        );
        cx.executor().advance_clock(Duration::from_millis(25));
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_for_thrown_error(cx: &mut TestAppContext) -> String {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        cx.run_until_parked();
        if let Some(error) = status_error(cx)
            && error.contains("tick boom")
        {
            return error;
        }
        assert!(
            Instant::now() < deadline,
            "no thrown timer error reached the plugin row"
        );
        cx.executor().advance_clock(Duration::from_millis(25));
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[gpui_kit::test]
fn a_crashed_plugin_drops_its_timers(cx: &mut TestAppContext) {
    let plugin = probe_plugin(&[], THROWING_TICK_SCRIPT);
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
}

#[gpui_kit::test]
fn a_job_budget_failure_reaches_the_plugin_row_and_clears_on_reload(cx: &mut TestAppContext) {
    let plugin = probe_plugin(&[], ENGINE_SCRIPT);
    open(cx, &[installed(plugin.path())]);
    assert_eq!(probe(cx, json!({ "op": "job-loop" })), "queued");
    let error = wait_for_status_error(cx);
    assert!(error.contains("time budget"), "{error}");
    let status = run(
        cx,
        Op::Status {
            thread_id: None,
            project_id: None,
            environment_id: None,
        },
    )
    .unwrap();
    let OpResult::Status { warnings, .. } = status else {
        panic!("status")
    };
    assert!(
        warnings
            .iter()
            .any(|line| line.contains(ID) && line.contains("time budget")),
        "{warnings:?}"
    );
    run(
        cx,
        Op::Plugin(PluginOp::Reload {
            id: PluginId(ID.into()),
            thread_id: None,
        }),
    )
    .unwrap();
    assert_eq!(status_error(cx), None, "reload kept the old failure");
}

#[gpui_kit::test]
fn a_timer_budget_failure_reaches_the_plugin_row(cx: &mut TestAppContext) {
    let plugin = probe_plugin(&[], ENGINE_SCRIPT);
    open(cx, &[installed(plugin.path())]);
    assert_eq!(probe(cx, json!({ "op": "timer-loop" })), "queued");
    let error = wait_for_status_error(cx);
    assert!(error.contains("time budget"), "{error}");
    unload(cx);
}
