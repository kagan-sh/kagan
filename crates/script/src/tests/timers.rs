use std::time::{Duration, Instant};

use super::support::{Probe, limits, load, short_slice};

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
fn a_failing_interval_is_not_rescheduled_at_the_same_instant() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
setInterval(() => {
  record("boom");
  throw new Error("x");
}, 0);
"#;
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    let at = Instant::now() + Duration::from_secs(1);
    let error = script.fire_timers(at).expect_err("the callback threw");
    assert!(
        matches!(error, crate::ScriptError::Thrown { .. }),
        "{error:?}"
    );
    assert_eq!(&*records.borrow(), &["boom"]);
    let next = script.next_timer().expect("the interval stays scheduled");
    assert!(
        next >= at + Duration::from_millis(10),
        "the failing interval was rescheduled before the interval floor: {next:?}"
    );
    assert!(next <= at + Duration::from_millis(11));
}

const TIMER_REFERENCE_MS: u64 = 1000;
const TIMER_WINDOW_MS: u64 = 2;

#[test]
fn a_zero_delay_timer_respects_the_floor() {
    let (probe, _records) = Probe::new();
    let source = r"
setTimeout(() => {}, 0);
setTimeout(() => {}, 1000);
";
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    let zero = script.next_timer().expect("a timer is pending");
    script
        .fire_timers(zero)
        .expect("fire the zero-delay timeout");
    let reference = script.next_timer().expect("the reference timer is pending");
    let gap = reference.duration_since(zero);
    let floor = Duration::from_millis(4);
    let expected = Duration::from_millis(TIMER_REFERENCE_MS)
        .checked_sub(floor)
        .expect("the reference delay exceeds the floor");
    let window = Duration::from_millis(TIMER_WINDOW_MS);
    assert!(
        gap >= expected.saturating_sub(window) && gap <= expected + window,
        "the zero-delay timeout gap was {gap:?}, not {expected:?} ± {window:?}"
    );
}

#[test]
fn a_zero_delay_interval_respects_the_floor() {
    let (probe, _records) = Probe::new();
    let source = r"
const handle = setInterval(() => clearInterval(handle), 0);
setInterval(() => {}, 1000);
";
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    let zero = script.next_timer().expect("the interval is pending");
    script
        .fire_timers(zero)
        .expect("fire the zero-delay interval");
    let reference = script
        .next_timer()
        .expect("the reference interval is pending");
    let gap = reference.duration_since(zero);
    let floor = Duration::from_millis(10);
    let expected = Duration::from_millis(TIMER_REFERENCE_MS)
        .checked_sub(floor)
        .expect("the reference delay exceeds the floor");
    let window = Duration::from_millis(TIMER_WINDOW_MS);
    assert!(
        gap >= expected.saturating_sub(window) && gap <= expected + window,
        "the zero-delay interval gap was {gap:?}, not {expected:?} ± {window:?}"
    );
}

#[test]
fn a_budget_cut_interval_is_stopped_not_rearmed() {
    let (probe, _records) = Probe::new();
    let source = r#"
import { next } from "jobs";
setInterval(() => { for (;;) {} }, 0);
next();
"#;
    let (_root, mut script) = load(
        &[("main.js", source)],
        probe.modules().module(super::support::job_module(
            super::support::CallLog::default(),
        )),
        short_slice(),
    )
    .expect("load");
    let error = script
        .fire_timers(Instant::now() + Duration::from_secs(1))
        .expect_err("the busy timer is cut");
    assert!(matches!(error, crate::ScriptError::Budget), "{error:?}");
    assert!(
        script.next_timer().is_none(),
        "the budget-cut interval was rearmed"
    );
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
