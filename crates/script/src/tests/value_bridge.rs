use crate::{Args, HostError, HostModule, Script, Value};

use super::support::{Probe, limits, load};

fn echo_module() -> HostModule {
    HostModule::new("echo").function("echo", |args| {
        Ok(args.get(0).cloned().unwrap_or(Value::Null))
    })
}

fn load_echo(
    source: &str,
) -> (
    tempfile::TempDir,
    Script,
    std::rc::Rc<std::cell::RefCell<Vec<String>>>,
) {
    let (probe, records) = Probe::new();
    let (root, script) = load(
        &[("main.js", source)],
        probe.modules().module(echo_module()),
        limits(),
    )
    .expect("load");
    (root, script, records)
}

#[test]
fn values_round_trip_with_object_field_order() {
    let source = r#"
import { echo } from "echo";
import { record } from "probe";
const input = { z: 1, a: [true, null, "x"], m: { inner: 2.5 } };
const output = echo(input);
record([
  Object.keys(output).join(","),
  output.z,
  output.a[0],
  output.a[1],
  output.a[2],
  output.m.inner,
  Object.keys(output.m).join(","),
].join("|"));
"#;
    let (_root, _script, records) = load_echo(source);
    assert_eq!(&*records.borrow(), &["z,a,m|1|true||x|2.5|inner"]);
}

#[test]
fn value_bridge_enforces_depth_array_function_and_cycle_limits() {
    let source = r#"
import { echo } from "echo";
import { record } from "probe";
let allowed = "leaf";
for (let index = 0; index < 16; index += 1) allowed = [allowed];
const accepted = echo(allowed);
let tooDeep = "leaf";
for (let index = 0; index < 17; index += 1) tooDeep = [tooDeep];
let depth = "accepted";
try { echo(tooDeep); } catch (error) { depth = error instanceof TypeError ? "TypeError" : "other"; }
let array = "accepted";
try { echo(new Array(10001).fill(0)); } catch (error) { array = error instanceof RangeError ? "RangeError" : "other"; }
const full = echo(new Array(10000).fill(0));
let callback = "accepted";
try { echo(() => 1); } catch (error) { callback = error instanceof TypeError ? "TypeError" : "other"; }
const cyclic = { a: 1 };
cyclic.self = cyclic;
let cycle = "accepted";
try { echo(cyclic); } catch (error) { cycle = error instanceof TypeError ? "TypeError" : "other"; }
record([
  Array.isArray(accepted),
  depth,
  array,
  full.length,
  callback,
  cycle,
].join("|"));
"#;
    let (_root, _script, records) = load_echo(source);
    assert_eq!(
        &*records.borrow(),
        &["true|TypeError|RangeError|10000|TypeError|TypeError"]
    );
}

#[test]
fn a_shared_dag_is_cut_at_the_bridge_budget() {
    let source = r#"
import { echo } from "echo";
import { record } from "probe";
let shared = [1];
for (let index = 0; index < 14; index += 1) shared = [shared, shared];
let outcome = "accepted";
try { echo(shared); } catch (error) { outcome = error instanceof RangeError ? "RangeError" : "other"; }
record(outcome);
"#;
    let (_root, _script, records) = load_echo(source);
    assert_eq!(&*records.borrow(), &["RangeError"]);
}

#[test]
fn args_accessors_report_typed_host_errors() {
    let args = Args::new([Value::from("text"), Value::from(1.5), Value::from(true)]);
    assert_eq!(args.string(0).expect("string"), "text");
    assert_eq!(args.number(1).expect("number"), 1.5);
    assert!(args.boolean(2).expect("boolean"));
    assert!(args.value(9).is_err());
    assert!(args.string(1).is_err());
    assert!(args.number(0).is_err());
    assert!(args.boolean(0).is_err());
    assert!(args.integer(0).is_err());
    assert!(args.integer(1).is_err());
    assert_eq!(
        Args::new([Value::Number(42.0)])
            .integer(0)
            .expect("whole number"),
        42
    );
    assert!(Args::new([Value::Number(1e30)]).integer(0).is_err());
    assert!(Args::new([Value::Number(f64::NAN)]).integer(0).is_err());
    let error: HostError = Args::new([]).string(0).expect_err("missing argument");
    assert!(error.message().contains("argument 1 is missing"));
}
