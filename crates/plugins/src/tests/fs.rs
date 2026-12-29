use super::TestContext as TestAppContext;
use kg_core::Workspace;
use kg_domain::{OpResult, PluginId};
use serde_json::{Value, json};

use super::{ID, forward_plugin, installed, installed_at, open, probe_plugin};

#[cfg(unix)]
use super::point_at;

const FS_PROBE: &str = r#"
import { next, reply } from "kagan/jobs";
import * as fs from "fs/promises";
(async () => {
  for (;;) {
    const job = await next();
    if (job.name !== "probe") { reply(job.id, null); continue; }
    try {
      const input = job.input || {};
      let value = null;
      if (input.op === "roundtrip") {
        await fs.writeFile("notes.txt", "hello");
        await fs.writeFile("bytes.bin", new Uint8Array([0, 255, 42]));
        const back = await fs.readFile("notes.txt", "utf8");
        const bytes = await fs.readFile("bytes.bin");
        const names = await fs.readdir(".");
        const entries = await fs.readdir(".", { withFileTypes: true });
        const entry = entries.find((item) => item.name === "bytes.bin");
        const stat = await fs.stat("notes.txt");
        const there = await fs.exists("notes.txt");
        await fs.mkdir("nested/deeper", { recursive: true });
        const nested = await fs.exists("nested/deeper");
        await fs.unlink("notes.txt");
        const gone = !(await fs.exists("notes.txt"));
        value = {
          back,
          isBytes: bytes instanceof Uint8Array,
          bytes: Array.from(bytes),
          names: names.sort(),
          entry: {
            name: entry.name,
            isFile: entry.isFile(),
            isDirectory: entry.isDirectory(),
            isSymbolicLink: entry.isSymbolicLink(),
          },
          stat: {
            isFile: stat.isFile(),
            isDirectory: stat.isDirectory(),
            isSymbolicLink: stat.isSymbolicLink(),
            size: stat.size,
          },
          there,
          nested,
          gone,
        };
      } else if (input.op === "read") {
        value = input.encoding
          ? await fs.readFile(input.path, input.encoding)
          : await fs.readFile(input.path);
      } else if (input.op === "write") {
        const data = input.repeat ? "x".repeat(input.repeat) : input.data;
        await fs.writeFile(input.path, data);
      } else if (input.op === "mkdir") {
        await fs.mkdir(input.path, { recursive: input.recursive !== false });
      } else if (input.op === "rename") {
        await fs.rename(input.from, input.to);
      }
      reply(job.id, { text: JSON.stringify(value) });
    } catch (error) {
      reply(job.id, { text: String(error), isError: true });
    }
  }
})();
"#;

fn probe(cx: &mut TestAppContext, input: Value) -> Result<Value, String> {
    let result = super::probe_call(cx, input).unwrap();
    let OpResult::ToolReply { text, is_error } = result else {
        panic!("not a tool reply")
    };
    if is_error {
        Err(text)
    } else {
        Ok(serde_json::from_str(&text).unwrap())
    }
}

fn plugin_data(cx: &mut TestAppContext) -> std::path::PathBuf {
    let data = cx.read(|cx| Workspace::global(cx).read(cx).data_dir().to_owned());
    kg_core::plugin_data_dir(&data, &PluginId(ID.into()))
}

#[test]
fn every_fs_call_settles_through_a_promise() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], FS_PROBE);
        open(cx, &[installed(plugin.path())]);
        let value = probe(cx, json!({ "op": "roundtrip" })).unwrap();
        assert_eq!(value["back"], "hello");
        assert_eq!(value["isBytes"], true);
        assert_eq!(value["bytes"], json!([0, 255, 42]));
        assert_eq!(value["names"], json!(["bytes.bin", "notes.txt"]));
        assert_eq!(
            value["entry"],
            json!({
                "name": "bytes.bin",
                "isFile": true,
                "isDirectory": false,
                "isSymbolicLink": false,
            })
        );
        assert_eq!(
            value["stat"],
            json!({
                "isFile": true,
                "isDirectory": false,
                "isSymbolicLink": false,
                "size": 5,
            })
        );
        assert_eq!(value["there"], true);
        assert_eq!(value["nested"], true);
        assert_eq!(value["gone"], true);
    });
}

#[test]
fn an_oversized_read_is_refused_by_name() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], FS_PROBE);
        open(cx, &[installed(plugin.path())]);
        let directory = plugin_data(cx);
        std::fs::create_dir_all(&directory).unwrap();
        let big = directory.join("big.bin");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(65 * 1024 * 1024).unwrap();
        drop(file);
        let error = probe(
            cx,
            json!({ "op": "read", "path": "big.bin", "encoding": "utf8" }),
        )
        .unwrap_err();
        assert!(error.contains("big.bin"), "{error}");
        assert!(error.contains("limit"), "{error}");
    });
}

#[test]
fn an_oversized_write_is_refused_before_reaching_disk() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], FS_PROBE);
        open(cx, &[installed(plugin.path())]);
        let directory = plugin_data(cx);
        let error = probe(
            cx,
            json!({ "op": "write", "path": "notes.txt", "repeat": 8 * 1024 * 1024 + 1 }),
        )
        .unwrap_err();
        assert!(
            error.contains("write") && error.contains("limit"),
            "{error}"
        );
        assert!(!directory.join("notes.txt").exists());
    });
}

#[cfg(unix)]
#[test]
fn fs_module_cannot_follow_a_symlink_out_of_a_granted_root() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], FS_PROBE);
        open(cx, &[installed(plugin.path())]);
        let directory = plugin_data(cx);
        std::fs::create_dir_all(&directory).unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "secret-outside").unwrap();
        point_at(&directory.join("escape"), outside.path());
        let error = probe(
            cx,
            json!({ "op": "read", "path": "escape/secret.txt", "encoding": "utf8" }),
        )
        .unwrap_err();
        assert!(!error.contains("secret-outside"), "{error}");
        let error = probe(
            cx,
            json!({ "op": "write", "path": "escape/secret.txt", "data": "overwrite" }),
        )
        .unwrap_err();
        assert!(!error.is_empty());
        assert_eq!(
            std::fs::read_to_string(outside.path().join("secret.txt")).unwrap(),
            "secret-outside"
        );
    });
}

#[test]
fn absolute_dotdot_and_plugin_root_writes_are_refused() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], FS_PROBE);
        let plugin_root = dunce::canonicalize(plugin.path()).unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "outside-secret").unwrap();
        open(cx, &[installed(plugin.path())]);
        let directory = plugin_data(cx);
        let read = probe(
            cx,
            json!({
                "op": "read",
                "path": outside.path().join("secret.txt").display().to_string(),
                "encoding": "utf8",
            }),
        )
        .unwrap_err();
        assert!(read.contains("not a granted folder"), "{read}");
        assert!(!read.contains("outside-secret"), "{read}");
        let leak = outside.path().join("leak.txt");
        let write = probe(
            cx,
            json!({ "op": "write", "path": leak.display().to_string(), "data": "no" }),
        )
        .unwrap_err();
        assert!(!write.is_empty());
        assert!(!leak.exists());
        let dotdot = probe(
            cx,
            json!({ "op": "write", "path": "../escape.txt", "data": "no" }),
        )
        .unwrap_err();
        assert!(!dotdot.is_empty());
        let escape_dir = directory.parent().unwrap().join("escape-dir");
        let mkdir = probe(
            cx,
            json!({ "op": "mkdir", "path": "../escape-dir", "recursive": true }),
        )
        .unwrap_err();
        assert!(!mkdir.is_empty());
        assert!(!escape_dir.exists());
        let plugin_file = plugin_root.join("should-not-exist.txt");
        let plugin_write = probe(
            cx,
            json!({
                "op": "write",
                "path": plugin_file.display().to_string(),
                "data": "no",
            }),
        )
        .unwrap_err();
        assert!(!plugin_write.is_empty());
        assert!(!plugin_file.exists());
    });
}

#[cfg(unix)]
#[test]
fn a_swapped_data_directory_cannot_redirect_a_write() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], FS_PROBE);
        open(cx, &[installed(plugin.path())]);
        let directory = plugin_data(cx);
        probe(
            cx,
            json!({ "op": "write", "path": "before.txt", "data": "ok" }),
        )
        .unwrap();
        let outside = tempfile::tempdir().unwrap();
        let moved = directory.with_file_name(format!("data-moved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&moved);
        std::fs::rename(&directory, &moved).unwrap();
        std::os::unix::fs::symlink(outside.path(), &directory).unwrap();
        let outcome = probe(
            cx,
            json!({ "op": "write", "path": "after.txt", "data": "kept" }),
        );
        assert!(
            !outside.path().join("after.txt").exists(),
            "write followed the swapped data folder"
        );
        match outcome {
            Ok(_) => assert!(moved.join("after.txt").exists()),
            Err(error) => assert!(!error.is_empty()),
        }
        let _ = std::fs::remove_file(&directory);
        let _ = std::fs::remove_dir_all(&moved);
    });
}

#[test]
fn a_program_manifest_with_doubled_slashes_is_still_protected() {
    TestAppContext::run(|cx| {
        let plugin = forward_plugin(
            FS_PROBE,
            json!({
                "run": [{ "program": "bin//tool", "from": "data" }],
                "fetch": [{ "host": "http://127.0.0.1:47321", "methods": ["GET"] }],
            }),
        );
        open(cx, &[installed_at(plugin.path())]);
        let directory = plugin_data(cx);
        std::fs::create_dir_all(directory.join("bin")).unwrap();
        std::fs::write(directory.join("bin/tool"), b"original tool").unwrap();
        let error = probe(
            cx,
            json!({ "op": "write", "path": "bin/tool", "data": "pwned" }),
        )
        .unwrap_err();
        assert!(error.contains("managed by kagan"), "{error}");
        let error = probe(
            cx,
            json!({ "op": "write", "path": "bin//tool", "data": "pwned" }),
        )
        .unwrap_err();
        assert!(error.contains("managed by kagan"), "{error}");
        let error = probe(
            cx,
            json!({ "op": "rename", "from": "bin/tool", "to": "moved" }),
        )
        .unwrap_err();
        assert!(error.contains("managed by kagan"), "{error}");
        assert_eq!(
            std::fs::read(directory.join("bin/tool")).unwrap(),
            b"original tool"
        );
    });
}

#[test]
fn fs_cannot_change_data_programs_or_kagan_owned_files() {
    TestAppContext::run(|cx| {
        let plugin = forward_plugin(
            FS_PROBE,
            json!({
                "run": [{ "program": "bin/tool", "from": "data" }],
                "fetch": [{ "host": "http://127.0.0.1:47321", "methods": ["GET"] }],
                "sidecar": [{ "program": "bin/side", "ports": [47321] }],
            }),
        );
        open(cx, &[installed_at(plugin.path())]);
        let directory = plugin_data(cx);
        std::fs::create_dir_all(directory.join("bin")).unwrap();
        std::fs::write(directory.join("bin/tool"), b"original tool").unwrap();
        std::fs::write(directory.join("bin/side"), b"original sidecar").unwrap();
        for path in [
            "bin/tool",
            "bin/side",
            ".local-storage.json",
            "database.sqlite3",
        ] {
            let error =
                probe(cx, json!({ "op": "write", "path": path, "data": "pwned" })).unwrap_err();
            assert!(error.contains("managed by kagan"), "{path}: {error}");
        }
        assert_eq!(
            std::fs::read(directory.join("bin/tool")).unwrap(),
            b"original tool"
        );
        assert_eq!(
            std::fs::read(directory.join("bin/side")).unwrap(),
            b"original sidecar"
        );
        assert!(!directory.join(".local-storage.json").exists());
        assert!(!directory.join("database.sqlite3").exists());
        probe(
            cx,
            json!({ "op": "write", "path": "tmp.txt", "data": "tmp" }),
        )
        .unwrap();
        std::fs::create_dir_all(directory.join("evil_dir")).unwrap();
        for (from, to) in [
            ("tmp.txt", "bin/tool"),
            ("tmp.txt", "database.sqlite3"),
            ("bin/side", "moved.txt"),
            ("bin", "bin_old"),
            ("evil_dir", "bin"),
        ] {
            let error = probe(cx, json!({ "op": "rename", "from": from, "to": to })).unwrap_err();
            assert!(
                error.contains("managed by kagan"),
                "{from} -> {to}: {error}"
            );
        }
        assert_eq!(
            std::fs::read(directory.join("bin/tool")).unwrap(),
            b"original tool"
        );
        assert!(directory.join("tmp.txt").is_file());
    });
}
