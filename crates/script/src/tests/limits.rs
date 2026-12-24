use std::time::{Duration, Instant};

use crate::{HostModule, Limits, ScriptError, Value, thread_cpu_time};

use super::support::{Probe, limits, load, short_load, short_slice};

fn sleeper(millis: u64) -> HostModule {
    HostModule::new("sleeper").function("sleep", move |_| {
        std::thread::sleep(Duration::from_millis(millis));
        Ok(Value::Null)
    })
}

#[test]
fn a_slice_that_waits_off_cpu_is_not_stopped() {
    let (probe, records) = Probe::new();
    let source = r#"
import { sleep } from "sleeper";
import { record } from "probe";
Promise.resolve().then(() => {
  sleep();
  let total = 0;
  for (let i = 0; i < 50000; i++) total += i;
  record(String(total));
});
"#;
    let (_root, mut script) = load(
        &[("main.js", source)],
        probe.modules().module(sleeper(80)),
        short_slice(),
    )
    .expect("load");
    script
        .run_pending()
        .expect("off-CPU waiting is not script work");
    assert_eq!(records.borrow().len(), 1);
}

#[test]
fn a_load_that_waits_off_cpu_is_not_stopped() {
    let (probe, records) = Probe::new();
    let source = r#"
import { sleep } from "sleeper";
import { record } from "probe";
sleep();
let total = 0;
for (let i = 0; i < 50000; i++) total += i;
record(String(total));
"#;
    let (_root, _script) = load(
        &[("main.js", source)],
        probe.modules().module(sleeper(80)),
        short_load(),
    )
    .expect("off-CPU waiting is not load work");
    assert_eq!(&*records.borrow(), &["1249975000"]);
}

#[test]
fn a_slice_that_blocks_past_the_wall_backstop_is_stopped() {
    let (probe, records) = Probe::new();
    let source = r#"
import { sleep } from "sleeper";
import { record } from "probe";
Promise.resolve().then(() => {
  sleep();
  for (let i = 0; i < 50000; i++) {}
  record("after");
});
"#;
    let limits = Limits {
        slice: Duration::from_millis(20),
        wall: Duration::from_millis(50),
        ..Limits::default()
    };
    let (_root, mut script) = load(
        &[("main.js", source)],
        probe.modules().module(sleeper(100)),
        limits,
    )
    .expect("load");
    let result = script.run_pending();
    assert!(matches!(result, Err(ScriptError::Budget)), "{result:?}");
    assert!(records.borrow().is_empty());
}

#[test]
fn the_load_budget_cuts_a_runaway_loop() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
record("before");
try { for (;;) {} } catch (error) { record("caught"); }
"#;
    let result = load(&[("main.js", source)], probe.modules(), short_load());
    match result {
        Err(ScriptError::Budget) => {}
        Err(other) => panic!("expected Budget, got {other:?}"),
        Ok(_) => panic!("the runaway loop was not stopped"),
    }
    assert_eq!(&*records.borrow(), &["before"]);
}

#[test]
fn a_job_slice_budget_fails_and_the_host_serves_the_next_job() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
Promise.resolve().then(() => { for (;;) {} });
Promise.resolve().then(() => { record("alive"); });
"#;
    let (_root, mut script) = load(&[("main.js", source)], probe.modules(), short_slice())
        .expect("load returns at the first suspension");
    let started = thread_cpu_time().expect("thread CPU clock");
    match script.run_pending() {
        Err(ScriptError::Budget) => {}
        Err(other) => panic!("expected Budget, got {other:?}"),
        Ok(()) => panic!("the job loop was not cut"),
    }
    let spent = thread_cpu_time()
        .expect("thread CPU clock")
        .saturating_sub(started);
    assert!(
        spent >= Duration::from_millis(25) && spent <= Duration::from_millis(500),
        "the slice spent {spent:?} of CPU time"
    );
    script
        .run_pending()
        .expect("the next job still runs after a budget stop");
    assert_eq!(&*records.borrow(), &["alive"]);
}

#[test]
fn a_timer_burst_shares_one_budget_and_the_next_call_continues() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
setTimeout(() => { for (;;) {} }, 0);
setTimeout(() => { record("timer-alive"); }, 0);
"#;
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), short_slice()).expect("load");
    let error = script
        .fire_timers(Instant::now() + Duration::from_secs(1))
        .expect_err("the runaway timer is cut");
    assert!(matches!(error, ScriptError::Budget), "{error:?}");
    assert!(
        records.borrow().is_empty(),
        "the burst stopped at the budget"
    );
    assert!(
        script.next_timer().is_some(),
        "the remaining timer waits for the next call"
    );
    script
        .fire_timers(Instant::now() + Duration::from_secs(1))
        .expect("the next timer runs on the next call");
    assert_eq!(&*records.borrow(), &["timer-alive"]);
    assert!(script.next_timer().is_none());
}

#[test]
fn the_memory_limit_refuses_a_huge_string() {
    let limits = Limits {
        memory: 8 * 1024 * 1024,
        ..Limits::default()
    };
    let result = load(
        &[(
            "main.js",
            "export const value = \"x\".repeat(128 * 1024 * 1024);",
        )],
        crate::HostModules::new(),
        limits,
    );
    match result {
        Err(ScriptError::Memory) => {}
        Err(other) => panic!("expected Memory, got {other:?}"),
        Ok(_) => panic!("the huge string was allocated"),
    }
}

#[test]
fn deep_recursion_hits_the_stack_limit() {
    let source = "function f(n) { const v = f(n + 1); return v + 1; } f(0);";
    let result = load(
        &[("main.js", source)],
        crate::HostModules::new(),
        Limits::default(),
    );
    match result {
        Err(ScriptError::Stack) => {}
        Err(other) => panic!("expected Stack, got {other:?}"),
        Ok(_) => panic!("deep recursion completed"),
    }
}

#[test]
fn all_queued_jobs_run_without_a_silent_cap() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
let count = 0;
function step() {
  count += 1;
  if (count < 1500) Promise.resolve().then(step);
  else record(String(count));
}
Promise.resolve().then(step);
"#;
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    script.run_pending().expect("drain all jobs");
    assert_eq!(&*records.borrow(), &["1500"]);
}

#[test]
fn a_chain_of_jobs_runs_inside_one_slice_budget() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
function spin() { Promise.resolve().then(spin); }
Promise.resolve().then(spin);
record("loaded");
"#;
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), short_slice()).expect("load");
    let error = script
        .run_pending()
        .expect_err("the endless microtask chain is cut");
    assert!(matches!(error, ScriptError::Budget), "{error:?}");
    assert_eq!(&*records.borrow(), &["loaded"]);
}

#[test]
fn a_job_exception_is_classified_and_the_next_job_still_runs() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
queueMicrotask(() => { throw new Error("job boom"); });
queueMicrotask(() => record("after"));
"#;
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    let error = script.run_pending().expect_err("the job threw");
    match error {
        ScriptError::Thrown { message, .. } => assert!(message.contains("job boom"), "{message}"),
        other => panic!("expected Thrown, got {other:?}"),
    }
    assert!(records.borrow().is_empty());
    script.run_pending().expect("the next job runs");
    assert_eq!(&*records.borrow(), &["after"]);
}

#[test]
fn a_panicking_host_callback_in_a_job_resumes_the_panic() {
    let (probe, _records) = Probe::new();
    let boom = crate::HostModule::new("boom").function("fail", |_| {
        panic!("host callback panicked");
    });
    let source = r#"
import { fail } from "boom";
queueMicrotask(() => fail());
"#;
    let (_root, mut script) = load(
        &[("main.js", source)],
        probe.modules().module(boom),
        limits(),
    )
    .expect("load");
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = script.run_pending();
    }))
    .is_err();
    assert!(panicked, "the job loop resumes the host callback panic");
}
