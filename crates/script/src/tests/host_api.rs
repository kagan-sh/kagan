use std::time::{Duration, Instant};

use crate::{CallId, HostModule, Value};

use super::support::{CallLog, Probe, limits, load};

#[test]
fn javascript_imports_a_host_registered_module() {
    let (probe, records) = Probe::new();
    let host = HostModule::new("calculator")
        .function("increment", |args| Ok(Value::from(args.number(0)? + 1.0)));
    let modules = probe.modules().module(host);
    let (_root, _script) = load(
        &[(
            "main.js",
            r#"
import { increment } from "calculator";
import { record } from "probe";
record(`answer:${increment(41)}`);
"#,
        )],
        modules,
        limits(),
    )
    .expect("load");
    assert_eq!(&*records.borrow(), &["answer:42"]);
}

#[test]
fn a_sync_host_refusal_throws_a_catchable_error() {
    let (probe, records) = Probe::new();
    let host = HostModule::new("calculator").function("refuse", |_| Err("nope".into()));
    let (_root, _script) = load(
        &[(
            "main.js",
            r#"
import { refuse } from "calculator";
import { record } from "probe";
try { refuse(); } catch (error) { record(error.message); }
"#,
        )],
        probe.modules().module(host),
        limits(),
    )
    .expect("load");
    let captured = records.borrow();
    assert_eq!(captured.len(), 1);
    assert!(captured[0].contains("nope"), "{}", captured[0]);
}

#[test]
fn javascript_awaits_an_asynchronous_host_function() {
    let (probe, records) = Probe::new();
    let calls = CallLog::default();
    let call_log = calls.clone();
    let host = HostModule::new("slow").async_function("call", move |args| {
        let _value = args.number(0)?;
        let id = CallId::new();
        call_log.push(id);
        Ok(id)
    });
    let (_root, mut script) = load(
        &[(
            "main.js",
            r#"
import { call } from "slow";
import { record } from "probe";
call(21).then((value) => record(`answer:${value}`), (error) => record(`error:${error.message}`));
call(0).then((value) => record(`answer:${value}`), (error) => record(`refused:${error.message}`));
"#,
        )],
        probe.modules().module(host),
        limits(),
    )
    .expect("load");
    let ids = calls.take();
    assert_eq!(ids.len(), 2, "two promises are pending");
    assert!(
        records.borrow().is_empty(),
        "nothing settled before resolve"
    );
    script
        .resolve(ids[0], Ok(Value::from(42)))
        .expect("resolve");
    script.resolve(ids[1], Err("nope".into())).expect("reject");
    script.run_pending().expect("run continuations");
    assert_eq!(&*records.borrow(), &["answer:42", "refused:nope"]);
}

#[test]
fn resolving_an_unknown_call_is_ignored() {
    let (probe, _records) = Probe::new();
    let (_root, mut script) = load(
        &[("main.js", "export const x = 1;")],
        probe.modules(),
        limits(),
    )
    .expect("load");
    script
        .resolve(CallId::new(), Ok(Value::Null))
        .expect("unknown id is ignored");
}

#[test]
fn cancelling_a_timer_prevents_its_callback() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
const handle = setTimeout(() => record("fired"), 0);
clearTimeout(handle);
record("cancelled");
"#;
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    assert_eq!(&*records.borrow(), &["cancelled"]);
    assert!(script.next_timer().is_none());
    script
        .fire_timers(Instant::now() + Duration::from_secs(1))
        .expect("fire");
    assert_eq!(&*records.borrow(), &["cancelled"]);
}

#[test]
fn an_async_host_validation_error_rejects_the_promise() {
    let (probe, records) = Probe::new();
    let host = HostModule::new("slow").async_function("call", |args| {
        let _ = args.string(0)?;
        Err("validation stopped".into())
    });
    let (_root, mut script) = load(
        &[(
            "main.js",
            r#"
import { call } from "slow";
import { record } from "probe";
call("x").catch((error) => record(error.message));
"#,
        )],
        probe.modules().module(host),
        limits(),
    )
    .expect("load");
    script.run_pending().expect("run rejection");
    let captured = records.borrow();
    assert_eq!(captured.len(), 1);
    assert!(
        captured[0].contains("validation stopped"),
        "{}",
        captured[0]
    );
}
