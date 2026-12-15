use std::time::{Duration, Instant};

use super::support::{Probe, limits, load};

#[test]
fn timers_fire_in_due_order_and_clear_timeout_wins() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
setTimeout(() => record("20"), 20);
setTimeout((value) => record(`10:${value}`), 10, "arg");
setTimeout(() => record("0"), 0);
const cancelled = setTimeout(() => record("cancelled"), 5);
clearTimeout(cancelled);
"#;
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    assert!(script.next_timer().is_some());
    script
        .fire_timers(Instant::now() + Duration::from_secs(1))
        .expect("fire");
    assert_eq!(&*records.borrow(), &["0", "10:arg", "20"]);
    assert!(script.next_timer().is_none());
}

#[test]
fn a_future_timer_does_not_fire_early() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
setTimeout(() => record("late"), 60000);
"#;
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    let due = script.next_timer().expect("timer is pending");
    script.fire_timers(Instant::now()).expect("nothing due yet");
    assert!(records.borrow().is_empty());
    script.fire_timers(due).expect("fires when due");
    assert_eq!(&*records.borrow(), &["late"]);
    assert!(script.next_timer().is_none());
}

#[test]
fn intervals_repeat_until_cleared() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
let count = 0;
const handle = setInterval(() => {
  count += 1;
  record(`tick:${count}`);
  if (count === 2) clearInterval(handle);
}, 10);
"#;
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    let first = script.next_timer().expect("first tick is due");
    script.fire_timers(first).expect("first tick");
    let second = script.next_timer().expect("second tick is due");
    assert!(second > first);
    script.fire_timers(second).expect("second tick");
    assert_eq!(&*records.borrow(), &["tick:1", "tick:2"]);
    assert!(script.next_timer().is_none());
}

#[test]
fn dropping_a_script_with_pending_timers_and_jobs_runs_nothing() {
    let (probe, records) = Probe::new();
    let calls = super::support::CallLog::default();
    let source = r#"
import { next } from "jobs";
import { record } from "probe";
setTimeout(() => record("timer"), 0);
Promise.resolve().then(() => record("job"));
queueMicrotask(() => record("micro"));
next().then(() => record("call"));
"#;
    let (_root, script) = load(
        &[("main.js", source)],
        probe
            .modules()
            .module(super::support::job_module(calls.clone())),
        limits(),
    )
    .expect("load");
    assert_eq!(calls.take().len(), 1, "the async call is pending");
    assert!(script.next_timer().is_some());
    drop(script);
    assert!(records.borrow().is_empty());
}
