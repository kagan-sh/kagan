use std::path::Path;
use std::time::{Duration, Instant};

use gpui::TestAppContext;
use kg_domain::{Op, OpError, OpResult, PluginId, PluginOp, ThreadOp};
use serde_json::{Value, json};

use super::{
    ID, Sweep, dispatched, home, installed, open, plugin_dir, run, sample_manifest, save_notes_now,
    settled, thread, unique, write_plugin,
};

const WATCH_MAIN: &str = r#"
import { next, reply } from "kagan/jobs";
import { watch, unwatch, changed } from "kagan/files";

    (async () => {
      for (;;) {
        const job = await next();
        if (job.name !== "slice") continue;
        const input = job.input;
        const done = (value) => reply(job.id, { text: JSON.stringify(value === undefined ? null : value) });
        const failed = (error) => reply(job.id, { text: String(error), isError: true });
        if (input.op === "watch") {
          watch(input.path).then(() => done(null), failed);
        } else if (input.op === "watch-all") {
          Promise.all(input.paths.map((path) => watch(path).then(() => true, () => false))).then(done, failed);
        } else if (input.op === "unwatch") {
          try { unwatch(input.path); done(null); } catch (error) { failed(error); }
        } else if (input.op === "changed") {
          changed().then(done, failed);
        } else if (input.op === "changed-second") {
          const first = changed();
          first.catch(() => {});
          changed().then(done, failed);
        }
      }
    })();

"#;

fn watch_plugin(dir: &Path, folder: Option<&str>) {
    let mut value = sample_manifest();
    if let Some(folder) = folder {
        value["powers"]["read"] = json!([folder]);
    }
    value["tools"].as_array_mut().unwrap().push(json!({
        "name": "slice",
        "description": "Watch and read",
        "input": "schemas/any.json",
        "scope": "all"
    }));
    write_plugin(dir, &value);
    std::fs::write(dir.join("main.js"), WATCH_MAIN).unwrap();
}

fn watch_call(
    cx: &mut TestAppContext,
    input: Value,
) -> async_channel::Receiver<Result<OpResult, OpError>> {
    dispatched(
        cx,
        Op::Thread(ThreadOp::CallTool {
            id: thread(),
            name: "slice".into(),
            input,
        }),
    )
}

fn reply(result: Result<OpResult, OpError>) -> (String, bool) {
    let OpResult::ToolReply { text, is_error } = result.unwrap() else {
        panic!("tool reply")
    };
    (text, is_error)
}

fn call(cx: &mut TestAppContext, input: Value) -> (String, bool) {
    let receive = watch_call(cx, input);
    reply(settled(cx, &receive, Duration::ZERO))
}

fn unloaded_error(
    cx: &mut TestAppContext,
    receive: &async_channel::Receiver<Result<OpResult, OpError>>,
) -> String {
    match settled(cx, receive, Duration::ZERO) {
        Ok(OpResult::ToolReply { text, is_error }) => {
            assert!(is_error, "{text}");
            text
        }
        Ok(other) => panic!("unexpected result: {other:?}"),
        Err(error) => error.to_string(),
    }
}

fn changed_paths(
    cx: &mut TestAppContext,
    receive: &async_channel::Receiver<Result<OpResult, OpError>>,
) -> Vec<String> {
    let (text, is_error) = reply(settled(cx, receive, Duration::ZERO));
    assert!(!is_error, "{text}");
    serde_json::from_str(&text).unwrap()
}

fn watcher_folders(cx: &mut TestAppContext) -> usize {
    cx.read(|cx| {
        cx.global::<crate::PluginHostGlobal>()
            .0
            .read(cx)
            .watcher
            .folder_count()
    })
}

fn settle_waiter(cx: &mut TestAppContext) {
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(30));
    cx.run_until_parked();
}

#[gpui::test]
fn watch_changed_resolves_after_a_write_and_an_atomic_rename(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let name = unique("watch");
    let root = home().join(&name);
    let allowed = root.join("allowed");
    std::fs::create_dir_all(&allowed).unwrap();
    let _sweep = Sweep(root);
    let file = allowed.join("note.txt");
    std::fs::write(&file, "one").unwrap();
    let plugin = plugin_dir();
    watch_plugin(plugin.path(), Some(&format!("~/{name}/allowed")));
    open(cx, &[installed(plugin.path())]);
    let path = file.display().to_string();
    let (text, failed) = call(cx, json!({ "op": "watch", "path": path }));
    assert!(!failed, "{text}");

    let pending = watch_call(cx, json!({ "op": "changed" }));
    settle_waiter(cx);
    std::fs::write(&file, "two").unwrap();
    assert_eq!(changed_paths(cx, &pending), vec![path.clone()]);

    let pending = watch_call(cx, json!({ "op": "changed" }));
    settle_waiter(cx);
    let temp = allowed.join(".note.txt.tmp");
    std::fs::write(&temp, "three").unwrap();
    std::fs::rename(&temp, &file).unwrap();
    assert_eq!(changed_paths(cx, &pending), vec![path]);
}

#[gpui::test]
fn a_change_between_two_changed_calls_is_not_lost(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let name = unique("watch-gap");
    let root = home().join(&name);
    let allowed = root.join("allowed");
    std::fs::create_dir_all(&allowed).unwrap();
    let _sweep = Sweep(root);
    let file = allowed.join("note.txt");
    std::fs::write(&file, "one").unwrap();
    let plugin = plugin_dir();
    watch_plugin(plugin.path(), Some(&format!("~/{name}/allowed")));
    open(cx, &[installed(plugin.path())]);
    let path = file.display().to_string();
    let (text, failed) = call(cx, json!({ "op": "watch", "path": path }));
    assert!(!failed, "{text}");

    let pending = watch_call(cx, json!({ "op": "changed" }));
    settle_waiter(cx);
    std::fs::write(&file, "two").unwrap();
    assert_eq!(changed_paths(cx, &pending), vec![path.clone()]);

    std::fs::write(&file, "three").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    let started = Instant::now();
    let next = watch_call(cx, json!({ "op": "changed" }));
    let paths = changed_paths(cx, &next);
    assert_eq!(paths, vec![path]);
    assert!(started.elapsed() < Duration::from_millis(500));
}

#[test]
fn watch_refusals_are_typed() {
    use crate::files::{Error, open_roots};
    use crate::runtime::watch::Watches;
    use kg_watch::Watcher;

    let base = tempfile::tempdir().unwrap();
    let allowed = base.path().join("allowed");
    let sibling = base.path().join("sibling");
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&sibling).unwrap();
    std::fs::write(sibling.join("secret.txt"), "secret").unwrap();
    for index in 0..17 {
        std::fs::write(
            allowed.join(format!("file-{index}.txt")),
            format!("{index}"),
        )
        .unwrap();
    }
    let roots = open_roots(std::slice::from_ref(&allowed), |_| {});
    let watcher = Watcher::new();
    let registry = Watches::new();
    let data = base.path();
    let shown = |value: &Path| value.display().to_string();

    let error = registry
        .watch(&watcher, &roots, data, &shown(&sibling.join("secret.txt")))
        .unwrap_err();
    assert!(matches!(error, Error::NotGranted(_)), "{error}");
    let error = registry
        .watch(&watcher, &roots, data, &shown(&allowed))
        .unwrap_err();
    assert!(matches!(error, Error::NotAFile(_)), "{error}");
    let error = registry
        .watch(
            &watcher,
            &roots,
            data,
            &shown(&allowed.join("missing/file.txt")),
        )
        .unwrap_err();
    assert!(matches!(error, Error::NoFolder(_)), "{error}");
    for index in 0..16 {
        registry
            .watch(
                &watcher,
                &roots,
                data,
                &shown(&allowed.join(format!("file-{index}.txt"))),
            )
            .unwrap();
    }
    let error = registry
        .watch(&watcher, &roots, data, &shown(&allowed.join("file-16.txt")))
        .unwrap_err();
    assert!(matches!(error, Error::TooManyWatches), "{error}");
    let first = registry.changed().unwrap();
    let error = registry.changed().unwrap_err();
    assert!(matches!(error, Error::AlreadyWaiting), "{error}");
    registry.close(&watcher);
    assert_eq!(watcher.folder_count(), 0);
    assert_eq!(
        first.recv_blocking().unwrap(),
        Err("the plugin was unloaded".to_owned())
    );
}

#[gpui::test]
fn script_watch_refusals_reject(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let name = unique("watch-refuse");
    let root = home().join(&name);
    let allowed = root.join("allowed");
    let sibling = root.join("sibling");
    std::fs::create_dir_all(&allowed).unwrap();
    std::fs::create_dir_all(&sibling).unwrap();
    let _sweep = Sweep(root);
    std::fs::write(sibling.join("secret.txt"), "secret").unwrap();
    for index in 0..17 {
        std::fs::write(
            allowed.join(format!("file-{index}.txt")),
            format!("{index}"),
        )
        .unwrap();
    }
    let plugin = plugin_dir();
    watch_plugin(plugin.path(), Some(&format!("~/{name}/allowed")));
    open(cx, &[installed(plugin.path())]);

    let (text, failed) = call(
        cx,
        json!({ "op": "watch", "path": sibling.join("secret.txt").display().to_string() }),
    );
    assert!(failed, "{text}");
    let (text, failed) = call(
        cx,
        json!({ "op": "watch", "path": allowed.display().to_string() }),
    );
    assert!(failed, "{text}");
    let (text, failed) = call(
        cx,
        json!({ "op": "watch", "path": allowed.join("missing/file.txt").display().to_string() }),
    );
    assert!(failed, "{text}");
    for index in 0..16 {
        let (text, failed) = call(
            cx,
            json!({
                "op": "watch",
                "path": allowed.join(format!("file-{index}.txt")).display().to_string()
            }),
        );
        assert!(!failed, "{text}");
    }
    let (text, failed) = call(
        cx,
        json!({ "op": "watch", "path": allowed.join("file-16.txt").display().to_string() }),
    );
    assert!(failed, "{text}");
    let (text, failed) = call(cx, json!({ "op": "changed-second" }));
    assert!(failed, "{text}");
}

#[test]
fn concurrent_watch_calls_never_arm_more_than_the_cap() {
    use std::sync::{Arc, Barrier};

    use crate::files::open_roots;
    use crate::runtime::watch::Watches;
    use kg_watch::Watcher;

    let base = tempfile::tempdir().unwrap();
    let allowed = base.path().join("allowed");
    std::fs::create_dir_all(&allowed).unwrap();
    let mut paths = Vec::new();
    for index in 0..32 {
        let path = allowed.join(format!("file-{index}.txt"));
        std::fs::write(&path, format!("{index}")).unwrap();
        paths.push(path.display().to_string());
    }
    let roots = Arc::new(open_roots(std::slice::from_ref(&allowed), |_| {}));
    let watcher = Watcher::new();
    let registry = Watches::new();
    let barrier = Arc::new(Barrier::new(paths.len()));
    let data = base.path().to_path_buf();
    let mut threads = Vec::new();
    for path in paths {
        let roots = roots.clone();
        let watcher = watcher.clone();
        let registry = registry.clone();
        let barrier = barrier.clone();
        let data = data.clone();
        threads.push(std::thread::spawn(move || {
            barrier.wait();
            registry.watch(&watcher, &roots, &data, &path)
        }));
    }
    let outcomes: Vec<_> = threads
        .into_iter()
        .map(|thread| thread.join().unwrap())
        .collect();
    let armed = outcomes.iter().filter(|outcome| outcome.is_ok()).count();
    let refused = outcomes
        .iter()
        .filter(|outcome| matches!(outcome, Err(crate::files::Error::TooManyWatches)))
        .count();
    assert_eq!(armed, 16, "armed {armed} of 32 concurrent watches");
    assert_eq!(refused, 16, "refused {refused} of 32 concurrent watches");
    registry.close(&watcher);
    assert_eq!(watcher.folder_count(), 0);
}

#[gpui::test]
fn concurrent_watches_from_promise_all_stop_at_the_cap(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let name = unique("watch-cap");
    let root = home().join(&name);
    let allowed = root.join("allowed");
    std::fs::create_dir_all(&allowed).unwrap();
    let _sweep = Sweep(root);
    let mut paths = Vec::new();
    for index in 0..32 {
        let folder = allowed.join(format!("dir-{index}"));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join(format!("file-{index}.txt"));
        std::fs::write(&path, format!("{index}")).unwrap();
        paths.push(path.display().to_string());
    }
    let plugin = plugin_dir();
    watch_plugin(plugin.path(), Some(&format!("~/{name}/allowed")));
    open(cx, &[installed(plugin.path())]);
    let (text, failed) = call(cx, json!({ "op": "watch-all", "paths": paths }));
    assert!(!failed, "{text}");
    let results: Vec<bool> = serde_json::from_str(&text).unwrap();
    assert_eq!(
        results.iter().filter(|result| **result).count(),
        16,
        "{results:?}"
    );
    assert_eq!(
        results.iter().filter(|result| !**result).count(),
        16,
        "{results:?}"
    );
    assert_eq!(watcher_folders(cx), 16, "more than 16 watches were armed");
}

#[gpui::test]
fn disable_and_reload_reject_changed_and_drop_watches(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let name = unique("watch-clean");
    let root = home().join(&name);
    let allowed = root.join("allowed");
    std::fs::create_dir_all(&allowed).unwrap();
    let _sweep = Sweep(root);
    let file = allowed.join("note.txt");
    std::fs::write(&file, "one").unwrap();
    let plugin = plugin_dir();
    watch_plugin(plugin.path(), Some(&format!("~/{name}/allowed")));
    open(cx, &[installed(plugin.path())]);
    let path = file.display().to_string();
    let id = PluginId(ID.into());

    let (text, failed) = call(cx, json!({ "op": "watch", "path": path }));
    assert!(!failed, "{text}");
    let pending = watch_call(cx, json!({ "op": "changed" }));
    settle_waiter(cx);
    run(cx, Op::Plugin(PluginOp::Disable { id: id.clone() })).unwrap();
    let text = unloaded_error(cx, &pending);
    assert!(text.contains("was unloaded"), "{text}");
    assert_eq!(watcher_folders(cx), 0);

    run(cx, Op::Plugin(PluginOp::Enable { id: id.clone() })).unwrap();
    let (text, failed) = call(cx, json!({ "op": "watch", "path": path }));
    assert!(!failed, "{text}");
    let pending = watch_call(cx, json!({ "op": "changed" }));
    settle_waiter(cx);
    run(
        cx,
        Op::Plugin(PluginOp::Reload {
            id,
            thread_id: None,
        }),
    )
    .unwrap();
    let text = unloaded_error(cx, &pending);
    assert!(text.contains("was unloaded"), "{text}");
    assert_eq!(watcher_folders(cx), 0);
}

#[gpui::test]
fn a_folder_setting_change_rejects_changed_and_drops_watches(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let plugin = plugin_dir();
    watch_plugin(plugin.path(), None);
    open(cx, &[installed(plugin.path())]);
    let (_notes, folder) = save_notes_now(cx);
    let file = folder.join("note.txt");
    std::fs::write(&file, "one").unwrap();

    let (text, failed) = call(
        cx,
        json!({ "op": "watch", "path": file.display().to_string() }),
    );
    assert!(!failed, "{text}");
    let pending = watch_call(cx, json!({ "op": "changed" }));
    settle_waiter(cx);
    let (_new_notes, _new_folder) = save_notes_now(cx);
    let text = unloaded_error(cx, &pending);
    assert!(text.contains("was unloaded"), "{text}");
    assert_eq!(watcher_folders(cx), 0);
}

#[gpui::test]
fn unwatching_one_path_leaves_the_other_watched(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let name = unique("watch-unwatch");
    let root = home().join(&name);
    let allowed = root.join("allowed");
    std::fs::create_dir_all(&allowed).unwrap();
    let _sweep = Sweep(root);
    let first = allowed.join("first.txt");
    let second = allowed.join("second.txt");
    std::fs::write(&first, "one").unwrap();
    std::fs::write(&second, "two").unwrap();
    let plugin = plugin_dir();
    watch_plugin(plugin.path(), Some(&format!("~/{name}/allowed")));
    open(cx, &[installed(plugin.path())]);
    let first_path = first.display().to_string();
    let second_path = second.display().to_string();
    let (text, failed) = call(cx, json!({ "op": "watch", "path": first_path }));
    assert!(!failed, "{text}");
    let (text, failed) = call(cx, json!({ "op": "watch", "path": second_path }));
    assert!(!failed, "{text}");

    let pending = watch_call(cx, json!({ "op": "changed" }));
    settle_waiter(cx);
    let (text, failed) = call(cx, json!({ "op": "unwatch", "path": first_path }));
    assert!(!failed, "{text}");
    std::fs::write(&first, "changed").unwrap();
    std::thread::sleep(Duration::from_millis(350));
    cx.run_until_parked();
    assert!(
        pending.try_recv().is_err(),
        "a change to an unwatched path resolved changed()"
    );
    std::fs::write(&second, "changed").unwrap();
    assert_eq!(changed_paths(cx, &pending), vec![second_path]);
}
