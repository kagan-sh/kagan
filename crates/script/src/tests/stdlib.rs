use super::support::{Probe, limits, load};

#[test]
fn queue_microtask_runs_after_synchronous_code() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
queueMicrotask(() => record("micro"));
record("sync");
let refused = "accepted";
try { queueMicrotask(1); } catch (error) { refused = error instanceof TypeError ? "TypeError" : "other"; }
record(refused);
"#;
    let (_root, mut script) =
        load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    script.run_pending().expect("run microtask");
    assert_eq!(&*records.borrow(), &["sync", "TypeError", "micro"]);
}

#[test]
fn the_crypto_global_exposes_every_documented_function() {
    let (probe, records) = Probe::new();
    let source = super::support::crypto_probe(
        "",
        "  typeof crypto.randomUUID,\n  \
         typeof crypto.getRandomValues,\n  \
         typeof crypto.randomBytes,\n  \
         typeof crypto.createHash,\n",
    );
    let (_root, _script) = load(&[("main.js", &source)], probe.modules(), limits()).expect("load");
    let expected = format!(
        "function|function|function|function|true|8|true|true|4|{}|{}",
        super::support::EMPTY_SHA256_HEX,
        super::support::EMPTY_SHA256_BASE64
    );
    assert_eq!(&*records.borrow(), &[expected]);
}

#[test]
fn decoding_views_ignores_shadowed_byte_properties() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
const bytes = new Uint8Array([104, 105]);
Object.defineProperty(bytes, "byteOffset", { value: 2 ** 63 });
Object.defineProperty(bytes, "byteLength", { value: 2 ** 63 });
const view = new DataView(new Uint8Array([104, 105, 33]).buffer, 1, 1);
Object.defineProperty(view, "byteOffset", { value: 2 ** 63 });
Object.defineProperty(view, "byteLength", { value: 2 ** 63 });
record(`${new TextDecoder().decode(bytes)}|${new TextDecoder().decode(view)}`);
"#;
    let (_root, _script) = load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    assert_eq!(&*records.borrow(), &["hi|i"]);
}

#[test]
fn encode_into_ignores_shadowed_length_and_set() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
const target = new Uint8Array(3);
Object.defineProperty(target, "length", { value: "boom" });
Object.defineProperty(target, "byteLength", { value: 2 ** 63 });
Object.defineProperty(target, "set", { value: () => { throw new Error("shadowed set"); } });
const result = new TextEncoder().encodeInto("hé", target);
record(`${result.read}|${result.written}|${new TextDecoder().decode(target)}`);
"#;
    let (_root, _script) = load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    assert_eq!(&*records.borrow(), &["2|3|hé"]);
}
