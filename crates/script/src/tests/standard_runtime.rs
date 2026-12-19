use crate::{HostModules, ScriptError};

use super::support::{Probe, limits, load};

const TEXT_CODING: &str = r#"
import { record } from "probe";

const encoder = new TextEncoder();
const bytes = encoder.encode("hé中😀");
const target = new Uint8Array(4);
const into = encoder.encodeInto("a中中", target);
const lone = [...encoder.encode("\ud800")].join(",");

const decoder = new TextDecoder();
const streamed = new TextDecoder("utf8");
const parts = [
  streamed.decode(bytes.subarray(0, 4), { stream: true }),
  streamed.decode(bytes.subarray(4, 9), { stream: true }),
  streamed.decode(bytes.subarray(9)),
];
let fatal;
try {
  new TextDecoder("utf-8", { fatal: true }).decode(new Uint8Array([0xff]));
  fatal = "accepted";
} catch (error) {
  fatal = error instanceof TypeError ? "TypeError" : "other";
}
let label;
try { new TextDecoder("latin1"); label = "accepted"; }
catch (error) { label = error instanceof RangeError ? "RangeError" : "other"; }
const bom = new Uint8Array([0xef, 0xbb, 0xbf, 0x61]);

record([
  encoder.encoding,
  [...bytes].join(","),
  `${into.read}:${into.written}:${[...target].join(",")}`,
  lone,
  decoder.decode(bytes.buffer),
  parts.join("/"),
  decoder.decode(new Uint8Array([0x61, 0xff, 0x62])),
  fatal,
  label,
  decoder.decode(bom).length,
  new TextDecoder("utf-8", { ignoreBOM: true }).decode(bom).length,
  decoder.decode(new DataView(bytes.buffer, 0, 1)),
].join("|"));
"#;

#[test]
fn text_encoder_and_decoder_follow_the_encoding_standard() {
    let (probe, records) = Probe::new();
    let (_root, _script) =
        load(&[("main.js", TEXT_CODING)], probe.modules(), limits()).expect("load");
    let expected = "utf-8|\
        104,195,169,228,184,173,240,159,152,128|\
        2:4:97,228,184,173|\
        239,191,189|\
        h\u{e9}\u{4e2d}\u{1f600}|\
        h\u{e9}/\u{4e2d}/\u{1f600}|\
        a\u{fffd}b|\
        TypeError|\
        RangeError|\
        1|2|h";
    assert_eq!(&*records.borrow(), &[expected]);
}

#[test]
fn standard_modules_execute_inside_the_script_host() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
import path from "path";
import { createHash } from "crypto";

const input = new TextEncoder().encode("shell");
const digest = createHash("sha256").update(input).digest("hex");
const url = new URL("https://example.com/a?b=1");
record([
  path.join("a", "b"),
  url.hostname,
  digest,
].join("|"));
"#;
    let (_root, _script) = load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    let joined = format!("a{}b", std::path::MAIN_SEPARATOR);
    let expected = format!(
        "{joined}|example.com|ce635c4eabff5e4f56dba8fb1e39ca235530aa2b6b18533eef1af3862016c577"
    );
    assert_eq!(&*records.borrow(), &[expected]);
}

#[test]
fn node_prefixed_modules_are_not_part_of_the_contract() {
    let result = load(
        &[(
            "main.js",
            "import { Buffer } from \"node:buffer\"; export default Buffer;",
        )],
        HostModules::new(),
        limits(),
    );
    assert!(matches!(
        result,
        Err(ScriptError::Module { specifier }) if specifier == "node:buffer"
    ));
}

#[test]
fn callback_style_fs_module_is_not_part_of_the_contract() {
    let result = load(
        &[("main.js", "import fs from \"fs\"; export default fs;")],
        HostModules::new(),
        limits(),
    );
    assert!(matches!(
        result,
        Err(ScriptError::Module { specifier }) if specifier == "fs"
    ));
}

#[test]
fn standard_globals_hold_only_the_documented_surface() {
    let data_dir = std::path::PathBuf::from("/tmp/kg-script-test-data");
    let logs = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = logs.clone();
    let (probe, records) = Probe::new();
    let modules = probe
        .modules()
        .data_dir(data_dir.clone())
        .log(move |_level, message| sink.borrow_mut().push(message.to_owned()));
    let source = r#"
import console from "console";
import os from "os";
import process from "process";
import { record } from "probe";
console.log("standard runtime", os.platform());
record([
  typeof process.run,
  typeof process.cwd,
  typeof process.env,
  Object.keys(process.env).length,
  typeof os.homedir,
  typeof os.tmpdir,
  process.platform,
  process.arch,
  process.dataDir,
  os.EOL === "\n" || os.EOL === "\r\n",
].join("|"));
"#;
    let (_root, _script) = load(&[("main.js", source)], modules, limits()).expect("load");
    let expected = format!(
        "undefined|undefined|object|0|function|function|{}|{}|{}|true",
        std::env::consts::OS,
        std::env::consts::ARCH,
        data_dir.display()
    );
    assert_eq!(&*records.borrow(), &[expected]);
    let expected_log = format!("standard runtime {}", std::env::consts::OS);
    assert_eq!(
        logs.borrow().first().map(String::as_str),
        Some(expected_log.as_str())
    );
}

#[test]
fn crypto_supports_random_bytes_uuids_and_random_values() {
    let (probe, records) = Probe::new();
    let source = super::support::crypto_probe(
        "import { randomBytes, randomUUID, getRandomValues, createHash } from \"crypto\";\n\
         const crypto = { randomBytes, randomUUID, getRandomValues, createHash };",
        "",
    );
    let (_root, _script) = load(&[("main.js", &source)], probe.modules(), limits()).expect("load");
    let expected = format!(
        "true|8|true|true|4|{}|{}",
        super::support::EMPTY_SHA256_HEX,
        super::support::EMPTY_SHA256_BASE64
    );
    assert_eq!(&*records.borrow(), &[expected]);
}

#[test]
fn url_and_search_params_update_the_href() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";

const url = new URL("https://example.com/a?b=1");
url.searchParams.set("tkn", "a b");
url.searchParams.append("x", "1");
record([
  url.hostname,
  url.protocol,
  url.port,
  url.pathname,
  url.search,
  url.searchParams.get("tkn"),
  url.searchParams.get("x"),
  url.href,
].join("|"));

const relative = new URL("../c?d=2", "https://example.com/a/b/");
record([relative.href, relative.pathname, relative.searchParams.get("d")].join("|"));
"#;
    let (_root, _script) = load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    assert_eq!(
        &*records.borrow(),
        &[
            "example.com|https:||/a|?b=1&tkn=a+b&x=1|a b|1|https://example.com/a?b=1&tkn=a+b&x=1",
            "https://example.com/a/c?d=2|/a/c|2",
        ]
    );
}

#[test]
fn path_helpers_cover_join_normalize_and_basename() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
import path from "path";
record([
  path.join("a", "b"),
  path.normalize("a/./b/../c"),
  path.basename("/x/y.txt", ".txt"),
  path.extname("y.txt"),
  path.dirname("/x/y.txt"),
  path.isAbsolute("/x"),
].join("|"));
"#;
    let (_root, _script) = load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    let sep = std::path::MAIN_SEPARATOR;
    let expected = format!("a{sep}b|a{sep}c|y|.txt|/x|true");
    assert_eq!(&*records.borrow(), &[expected]);
}

#[test]
fn path_helpers_treat_backslash_as_a_separator_only_on_windows() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
import path from "path";
record([
  path.dirname("a\\b.txt"),
  path.basename("a\\b.txt"),
].join("|"));
"#;
    let (_root, _script) = load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    let expected = if cfg!(windows) {
        "a|b.txt"
    } else {
        r".|a\b.txt"
    };
    assert_eq!(&*records.borrow(), &[expected]);
}

#[test]
fn url_host_setter_accepts_a_port() {
    let (probe, records) = Probe::new();
    let source = r#"
import { record } from "probe";
const url = new URL("https://example.com/a");
url.host = "other.test:8443";
record([url.hostname, url.port, url.host].join("|"));
"#;
    let (_root, _script) = load(&[("main.js", source)], probe.modules(), limits()).expect("load");
    assert_eq!(&*records.borrow(), &["other.test|8443|other.test:8443"]);
}
