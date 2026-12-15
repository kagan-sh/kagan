use std::time::{Duration, Instant};

use crate::{Limits, ScriptError};

use super::support::{Probe, load, short_load, short_slice};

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
    match script.run_pending() {
        Err(ScriptError::Budget) => {}
        Err(other) => panic!("expected Budget, got {other:?}"),
        Ok(()) => panic!("the job loop was not cut"),
    }
    script
        .run_pending()
        .expect("the next job still runs after a budget stop");
    assert_eq!(&*records.borrow(), &["alive"]);
}

#[test]
fn a_timer_callback_has_its_own_budget() {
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
