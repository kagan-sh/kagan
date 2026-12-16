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
fn path_helpers_cover_resolve_relative_sep_parse_and_format() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
import path from "path";
const parsed = path.parse("x/y.txt");
const resolved = path.resolve("a");
record([
  path.isAbsolute(resolved),
  path.relative("/a/b", "/a/b/c"),
  path.sep,
  parsed.root,
  parsed.dir,
  parsed.base,
  parsed.ext,
  parsed.name,
  path.format(parsed),
].join("|"));
"#;
    let (_root, _script) = load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    let sep = std::path::MAIN_SEPARATOR;
    let expected = format!("true|c|{sep}||x|y.txt|.txt|y|x{sep}y.txt");
    assert_eq!(&*records.borrow(), &[expected]);
}

#[test]
fn the_crypto_global_exposes_every_documented_function() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
const bytes = crypto.randomBytes(8);
const uuid = crypto.randomUUID();
const filled = new Uint8Array(4);
const same = crypto.getRandomValues(filled) === filled;
const empty = crypto.createHash("sha256").update("").digest("hex");
const base64 = crypto.createHash("sha256").update("").digest("base64");
record([
  typeof crypto.randomUUID,
  typeof crypto.getRandomValues,
  typeof crypto.randomBytes,
  typeof crypto.createHash,
  bytes instanceof Uint8Array,
  bytes.length,
  /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(uuid),
  same,
  filled.length,
  empty,
  base64,
].join("|"));
"#;
    let (_root, _script) = load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    let expected = "function|function|function|function|true|8|true|true|4|\
        e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855|\
        47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=";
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
