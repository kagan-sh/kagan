use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

use crate::{HostError, HostGlobal, HostModule, HostModules, Response, ScriptError, Value};

use super::support::{CallLog, Probe, limits, load, write_root};

#[test]
fn embedder_globals_serve_sync_functions_and_storage() {
    let (probe, records) = Probe::new();
    let flush_calls = CallLog::default();
    let flush_log = flush_calls.clone();
    let storage = Rc::new(RefCell::new(BTreeMap::<String, String>::new()));
    let get_store = storage.clone();
    let set_store = storage.clone();
    let remove_store = storage.clone();
    let clear_store = storage;
    let modules = probe
        .modules()
        .global_function("join", |args| {
            Ok(Value::from(format!(
                "{}+{}",
                args.string(0)?,
                args.string(1)?
            )))
        })
        .global_object(
            HostGlobal::new("localStorage")
                .function("getItem", move |args| {
                    let key = args.string(0)?;
                    Ok(Value::from(get_store.borrow().get(key).cloned()))
                })
                .function("setItem", move |args| {
                    let key = args.string(0)?.to_owned();
                    let value = args.string(1)?.to_owned();
                    set_store.borrow_mut().insert(key, value);
                    Ok(Value::Null)
                })
                .function("removeItem", move |args| {
                    let key = args.string(0)?;
                    remove_store.borrow_mut().remove(key);
                    Ok(Value::Null)
                })
                .function("clear", move |_| {
                    clear_store.borrow_mut().clear();
                    Ok(Value::Null)
                })
                .async_function("flush", move |_args, call| {
                    flush_log.push(call);
                    Ok(())
                }),
        );
    let source = r#"
import { record } from "probe";
const before = localStorage.getItem("missing");
localStorage.setItem("contract.persist", "kept");
const after = localStorage.getItem("contract.persist");
localStorage.setItem("contract.removed", "x");
localStorage.removeItem("contract.removed");
const removed = localStorage.getItem("contract.removed");
localStorage.setItem("contract.clear", "y");
localStorage.clear();
const cleared = localStorage.getItem("contract.clear");
const flush = localStorage.flush();
record(`sync:${join("a", "b")}|${before}|${after}|${removed}|${cleared}`);
flush.then(() => record("flushed"));
"#;
    let (_root, mut script) = load(&[("main.js", source)], modules, limits()).expect("load");
    let flush_ids = flush_calls.take();
    assert_eq!(flush_ids.len(), 1, "flush was called once");
    assert_eq!(&*records.borrow(), &["sync:a+b|null|kept|null|null"]);
    script
        .resolve(flush_ids[0], Ok(Value::Null))
        .expect("resolve flush");
    script.run_pending().expect("run continuation");
    assert_eq!(
        &*records.borrow(),
        &["sync:a+b|null|kept|null|null", "flushed"]
    );
}

#[test]
fn an_async_global_response_carries_text_json_bytes_and_headers() {
    let (probe, records) = Probe::new();
    let calls = CallLog::default();
    let fetch_calls = calls.clone();
    let modules = probe
        .modules()
        .global_async_function("fetch", move |args, call| {
            let _url = args.string(0)?.to_owned();
            fetch_calls.push(call);
            Ok(())
        });
    let source = r#"
import { record } from "probe";
fetch("https://example.test/contract?x=1").then(async (response) => {
  const json = JSON.stringify(await response.json());
  const text = await response.text();
  const buffer = new TextDecoder().decode(await response.arrayBuffer());
  const bytes = Array.from(await response.bytes()).join(",");
  record([
    response.status,
    response.ok,
    response.url,
    response.headers.get("Content-Type"),
    response.headers.has("content-type"),
    response.headers.get("x-missing"),
    text,
    json,
    buffer,
    bytes,
  ].join("|"));
});
"#;
    let (_root, mut script) = load(&[("main.js", source)], modules, limits()).expect("load");
    let ids = calls.take();
    assert_eq!(ids.len(), 1, "fetch was called once");
    script
        .resolve_response(
            ids[0],
            Ok(Response::new(
                200,
                "https://example.test/contract?x=1",
                br#"{"ok":true}"#.to_vec(),
            )
            .header("Content-Type", "application/json")),
        )
        .expect("resolve response");
    script.run_pending().expect("run continuation");
    assert_eq!(
        &*records.borrow(),
        &[
            "200|true|https://example.test/contract?x=1|application/json|true||\
             {\"ok\":true}|{\"ok\":true}|{\"ok\":true}|123,34,111,107,34,58,116,114,117,101,125"
        ]
    );
}

#[test]
fn an_async_global_rejection_reaches_the_catch_handler() {
    let (probe, records) = Probe::new();
    let host = probe
        .modules()
        .global_async_function("deny", |_args, _call| Err(HostError::new("not granted")));
    let source = r#"
import { record } from "probe";
deny().catch((error) => record(`rejected:${error.message}`));
"#;
    let (_root, mut script) = load(&[("main.js", source)], host, limits()).expect("load");
    script.run_pending().expect("run rejection");
    let captured = records.borrow();
    assert_eq!(captured.len(), 1);
    assert!(captured[0].contains("not granted"), "{}", captured[0]);
}

#[test]
fn invalid_global_registrations_are_config_errors() {
    for modules in [
        HostModules::new().global_function("process", |_| Ok(Value::Null)),
        HostModules::new().global_function("bad-name", |_| Ok(Value::Null)),
        HostModules::new()
            .global_object(HostGlobal::new("storage").function("bad-method", |_| Ok(Value::Null))),
        HostModules::new().global_function("__kg_hidden", |_| Ok(Value::Null)),
        HostModules::new().global_function("Promise", |_| Ok(Value::Null)),
        HostModules::new().global_function("Uint8Array", |_| Ok(Value::Null)),
        HostModules::new().global_function("Object", |_| Ok(Value::Null)),
    ] {
        let root = write_root(&[("main.js", "")]);
        let result = super::support::load_at(root.path(), "main.js", modules, limits());
        assert!(
            matches!(result, Err(ScriptError::Config { .. })),
            "{:?}",
            result.err().map(|error| error.to_string())
        );
    }
}

#[test]
fn unawaited_async_host_calls_hit_the_per_script_limit() {
    let (probe, records) = Probe::new();
    let started = Rc::new(Cell::new(0_usize));
    let counter = started.clone();
    let host = HostModule::new("slow").async_function("call", move |_args, _call| {
        counter.set(counter.get() + 1);
        Ok(())
    });
    let source = r#"
import { call } from "slow";
import { record } from "probe";
let rejected = 0;
let limited = false;
for (let index = 0; index < 2000; index += 1) {
  call().catch((error) => {
    rejected += 1;
    limited = limited || String(error.message).includes("outstanding host call limit");
  });
}
Promise.resolve().then(() => record(`limit:${rejected}:${limited}`));
"#;
    let (_root, mut script) = load(
        &[("main.js", source)],
        probe.modules().module(host),
        limits(),
    )
    .expect("load");
    script.run_pending().expect("run rejection jobs");
    assert_eq!(started.get(), 1024);
    assert_eq!(&*records.borrow(), &["limit:976:true"]);
}

#[test]
fn internal_host_globals_are_not_reachable_from_plugin_code() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
import * as probe from "probe";
const internal = Object.getOwnPropertyNames(globalThis)
  .filter((name) => name.startsWith("__kg_"))
  .sort();
const leaks = [];
function checkFunction(label, value) {
  if (typeof value !== "function") return;
  const source = Function.prototype.toString.call(value);
  if (source.includes("__kg_")) leaks.push(`${label}:source`);
}
function inspect(label, value) {
  if (value === null || (typeof value !== "object" && typeof value !== "function")) return;
  let names;
  try { names = Object.getOwnPropertyNames(value); } catch { return; }
  for (const name of names) {
    if (name.startsWith("__kg_")) leaks.push(`${label}.${name}`);
    let descriptor;
    try { descriptor = Object.getOwnPropertyDescriptor(value, name); } catch { continue; }
    if (!descriptor) continue;
    if (descriptor.get) checkFunction(`${label}.${name}:get`, descriptor.get);
    if (descriptor.set) checkFunction(`${label}.${name}:set`, descriptor.set);
    if (typeof descriptor.value === "function") checkFunction(`${label}.${name}`, descriptor.value);
  }
}
for (const name of Object.getOwnPropertyNames(globalThis)) {
  let descriptor;
  try { descriptor = Object.getOwnPropertyDescriptor(globalThis, name); } catch { continue; }
  if (!descriptor) continue;
  if (descriptor.get) checkFunction(`${name}:get`, descriptor.get);
  if (descriptor.set) checkFunction(`${name}:set`, descriptor.set);
  if (typeof descriptor.value === "function") checkFunction(name, descriptor.value);
  if (descriptor.value !== null && typeof descriptor.value === "object"
      && (name === "console" || name === "crypto" || name === "process")) {
    inspect(name, descriptor.value);
  }
}
const moduleExports = Object.keys(probe).sort();
for (const name of moduleExports) {
  if (name.startsWith("__kg_")) leaks.push(`probe.${name}`);
  checkFunction(`probe.${name}`, probe[name]);
}
record([
  typeof globalThis.__kg_timer_add,
  typeof globalThis.__kg_timer_cancel,
  typeof globalThis.__kg_log,
  typeof __kg_timers,
  internal.length,
  leaks.length,
  moduleExports.join(","),
].join("|"));
"#;
    let (_root, _script) = load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    assert_eq!(
        &*records.borrow(),
        &["undefined|undefined|undefined|undefined|0|0|record"]
    );
}

#[test]
fn timers_hit_the_per_script_cap() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
let capped = false;
let count = 0;
try {
  for (let index = 0; index < 10001; index += 1) {
    setTimeout(() => {}, 1000);
    count += 1;
  }
} catch (error) {
  capped = error instanceof RangeError && String(error.message).includes("10000");
}
record(`${count}|${capped}`);
"#;
    let (_root, _script) = load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    assert_eq!(&*records.borrow(), &["10000|true"]);
}

#[test]
fn a_failed_load_with_a_pending_async_call_returns_an_error() {
    let calls = CallLog::default();
    let source = r#"
import { next } from "jobs";
next();
throw new Error("boom");
"#;
    let result = load(
        &[("main.js", source)],
        HostModules::new().module(super::support::job_module(calls)),
        limits(),
    );
    match result {
        Err(ScriptError::Thrown { message, .. }) => assert!(message.contains("boom"), "{message}"),
        Err(other) => panic!("expected Thrown, got {other:?}"),
        Ok(_) => panic!("the top-level throw was accepted"),
    }
}

#[test]
fn a_panicking_load_with_a_pending_async_call_unwinds_without_aborting() {
    let calls = CallLog::default();
    let boom = HostModule::new("boom").function("fail", |_| {
        panic!("host callback panicked");
    });
    let source = r#"
import { next } from "jobs";
import { fail } from "boom";
next();
fail();
"#;
    let modules = HostModules::new()
        .module(super::support::job_module(calls))
        .module(boom);
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = load(&[("main.js", source)], modules, limits());
    }))
    .is_err();
    assert!(panicked, "the host callback panic unwinds out of load");
}

#[test]
fn a_tampered_async_bridge_does_not_redirect_or_settle_a_call() {
    let (probe, records) = Probe::new();
    let calls = CallLog::default();
    let source = r#"
import { next } from "jobs";
import { record } from "probe";
next().then((value) => record(`resolved:${value}`));
globalThis.__kg_calls = { "1": [() => record("tampered-table"), () => {}] };
globalThis.__kg_async_start = () => record("tampered-start");
globalThis.Promise = function () { return { then() { record("tampered-promise"); } }; };
"#;
    let (_root, mut script) = load(
        &[("main.js", source)],
        probe
            .modules()
            .module(super::support::job_module(calls.clone())),
        limits(),
    )
    .expect("load");
    let ids = calls.take();
    assert_eq!(ids.len(), 1);
    script
        .resolve(ids[0], Ok(Value::from("real")))
        .expect("resolve");
    script.run_pending().expect("run continuations");
    assert_eq!(&*records.borrow(), &["resolved:real"]);
}
