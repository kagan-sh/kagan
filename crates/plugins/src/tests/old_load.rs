use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kg_core::PluginRequest;
use kg_domain::{Op, OpResult, PluginId, PluginOp, ThreadId, ThreadOp};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{
    RealHost, installed_at, real_host, real_host_with_thread, real_load, real_script_plugin,
};
use crate::HostUiEvent;

const GOOD: &str = r#"
import { next, reply } from "kagan/jobs";
(async () => { for (;;) { const job = await next(); reply(job.id, { text: "ok" }); } })();
"#;

fn reload(host: &crate::PluginHostHandle, id: &PluginId) -> Result<(), String> {
    futures::executor::block_on(crate::host::dispatch(
        host,
        PluginRequest::Plugin(
            PluginOp::Reload {
                id: id.clone(),
                thread_id: None,
            },
            None,
        ),
    ))
    .map(|_| ())
    .map_err(|error| error.to_string())
}

fn swap_case(spin_ms: Option<u64>) -> (usize, usize, Vec<String>) {
    let (mut tried, mut bad, mut notes) = (0, 0, Vec::new());
    for round in 0..20u64 {
        let old = spin_ms.map_or_else(
            || GOOD.to_owned(),
            |at| format!("{GOOD}\nsetTimeout(() => {{ for (;;) {{}} }}, {at});"),
        );
        let dir = real_script_plugin("dev.test.old", &json!({}), &old);
        let live = real_host(&[installed_at(dir.path())]);
        let id = PluginId("dev.test.old".into());
        real_load(&live.host, "dev.test.old");
        let from = Instant::now();
        let before = live.host.read(&()).activation(&id);
        std::fs::write(dir.path().join("main.js"), GOOD).unwrap();
        std::thread::sleep(Duration::from_millis(150 + round).saturating_sub(from.elapsed()));
        let outcome = reload(&live.host, &id);
        let (after, clean) = {
            let state = live.host.read(&());
            (state.activation(&id), state.active[&id].fault.is_none())
        };
        if after == before || !clean {
            notes.push(format!(
                "round {round}: skipped, after={after:?} clean={clean} {outcome:?}"
            ));
            continue;
        }
        tried += 1;
        std::thread::sleep(Duration::from_millis(300));
        let fault = live.host.read(&()).active[&id].fault.clone();
        let load = live.host.update(&mut (), |host, cx| host.load(&id, cx));
        let load = futures::executor::block_on(load)
            .map(|_| ())
            .map_err(|error| error.to_string());
        if fault.is_some() || load.is_err() {
            bad += 1;
            notes.push(format!("round {round}: fault={fault:?} next load={load:?}"));
        }
    }
    (tried, bad, notes)
}

#[test]
fn an_old_copy_does_not_fail_the_reloaded_one() {
    let (tried, bad, notes) = swap_case(Some(150));
    assert!(tried > 0, "no round reached the reload");
    assert_eq!(bad, 0, "{notes:#?}");
}

const TITLES: &str = r#"
import { setCommandTitle } from "kagan/host";
setInterval(() => { const end = Date.now() + 8; while (Date.now() < end) {} setCommandTitle("go", "OLD"); }, 30);
"#;

#[test]
fn an_old_copy_does_not_title_the_reloaded_one() {
    let mut bad = 0;
    for round in 0..40u64 {
        let dir = real_script_plugin(
            "dev.test.title",
            &json!({ "commands": [{ "id": "go", "title": "Go" }] }),
            TITLES,
        );
        let live = real_host(&[installed_at(dir.path())]);
        let id = PluginId("dev.test.title".into());
        real_load(&live.host, "dev.test.title");
        std::fs::write(dir.path().join("main.js"), GOOD).unwrap();
        std::thread::sleep(Duration::from_millis(100 + round));
        let titled = live.host.read(&()).command_states.contains_key(&id);
        reload(&live.host, &id).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let left = live.host.read(&()).command_states.contains_key(&id);
        assert!(titled, "the old copy never set its title");
        bad += usize::from(left);
    }
    assert_eq!(bad, 0, "{bad} of 40 stale titles");
}

fn spin_effect(imports: &str, effect: &str) -> String {
    format!(
        r#"
{imports}
setTimeout(() => {{
  localStorage.setItem("spinning", "1");
  const end = Date.now() + 35;
  while (Date.now() < end) {{}}
  try {{
    const run = (value) => {{ Promise.resolve(value).catch(() => {{}}); }};
    {effect}
  }} catch (_) {{}}
}}, 20);
{GOOD}
"#
    )
}

struct Late {
    _plugin: TempDir,
    live: RealHost,
    id: PluginId,
    data: PathBuf,
}

fn start_late(id: &str, extra: &Value, imports: &str, effect: &str, with_thread: bool) -> Late {
    let dir = real_script_plugin(id, extra, &spin_effect(imports, effect));
    let plugins = [installed_at(dir.path())];
    let live = if with_thread {
        real_host_with_thread(&plugins)
    } else {
        real_host(&plugins)
    };
    let plugin_id = PluginId(id.into());
    let data = live.host.read(&()).plugin_data(&plugin_id);
    real_load(&live.host, id);
    std::fs::write(dir.path().join("main.js"), GOOD).unwrap();
    Late {
        _plugin: dir,
        live,
        id: plugin_id,
        data,
    }
}

fn wait_spinning(data: &Path) {
    let file = data.join(".local-storage.json");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if std::fs::read_to_string(&file).is_ok_and(|text| text.contains("spinning")) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the old load never reached its late call"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn finish_late(late: &Late) {
    wait_spinning(&late.data);
    reload(&late.live.host, &late.id).unwrap();
    real_load(&late.live.host, &late.id.0);
}

fn watch_ui() -> Arc<Mutex<Vec<String>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorded = seen.clone();
    let ui = crate::HostUi::global(&()).expect("the UI host");
    ui.on_event(move |event| {
        let label = match event {
            HostUiEvent::OpenThread { reply, .. } => {
                let _ = reply.try_send(Ok(()));
                "openThread"
            }
            HostUiEvent::OpenNewThread { reply, .. } => {
                let _ = reply.try_send(Ok(()));
                "openNewThread"
            }
            HostUiEvent::ChatDraft { reply, .. } => {
                let _ = reply.try_send(Ok(String::new()));
                "chatDraft"
            }
            HostUiEvent::OpenPanel { reply, .. } => {
                let _ = reply.try_send(Ok(()));
                "openPanel"
            }
            HostUiEvent::Toast { reply, .. } => {
                let _ = reply.try_send(Ok(()));
                "toast"
            }
            HostUiEvent::Comment { reply, .. } => {
                let _ = reply.try_send(Ok(()));
                "comment"
            }
            HostUiEvent::PostPage { reply, .. } => {
                let _ = reply.try_send(Ok(()));
                "postPage"
            }
            HostUiEvent::LoadPage { reply, .. } => {
                let _ = reply.try_send(Ok(()));
                "loadPage"
            }
        };
        recorded.lock().unwrap().push(label.to_owned());
    });
    seen
}

fn assert_no_event(seen: &Arc<Mutex<Vec<String>>>, label: &str) {
    let seen = seen.lock().unwrap();
    assert!(
        !seen.iter().any(|event| event == label),
        "{label}: {seen:?}"
    );
}

fn assert_not_created(path: &Path) {
    let deadline = Instant::now() + Duration::from_millis(250);
    while Instant::now() < deadline {
        assert!(
            !path.exists(),
            "{} was created by the old load",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn thread_metadata(live: &RealHost, plugin: &PluginId) -> Value {
    let result = futures::executor::block_on(live.host.workspace().dispatch(Op::Thread(
        ThreadOp::Metadata {
            id: ThreadId(super::THREAD.into()),
            plugin_id: plugin.clone(),
        },
    )))
    .unwrap();
    let OpResult::Metadata(value) = result else {
        panic!("metadata result");
    };
    value
}

fn thread_interactions(live: &RealHost) -> usize {
    let result = futures::executor::block_on(live.host.workspace().dispatch(Op::Thread(
        ThreadOp::Interactions {
            id: ThreadId(super::THREAD.into()),
        },
    )))
    .unwrap();
    let OpResult::Interactions(list) = result else {
        panic!("interactions result");
    };
    list.len()
}

#[test]
fn an_old_copy_does_not_set_command_state_on_the_reloaded_one() {
    let late = start_late(
        "dev.test.state",
        &json!({ "commands": [{ "id": "stage", "title": "Stage", "kind": "toggle" }] }),
        r#"import { setCommandState } from "kagan/host";"#,
        r#"setCommandState("stage", { on: true });"#,
        false,
    );
    finish_late(&late);
    let state = late.live.host.read(&());
    assert!(
        !state.command_states.contains_key(&late.id),
        "the old copy set the new load's command state"
    );
}

#[test]
fn an_old_copy_does_not_open_a_panel_on_the_reloaded_one() {
    let late = start_late(
        "dev.test.panel",
        &json!({}),
        r#"import { openPanel } from "kagan/host";"#,
        r#"run(openPanel("board", { old: true }));"#,
        false,
    );
    let seen = watch_ui();
    finish_late(&late);
    assert_no_event(&seen, "openPanel");
}

#[test]
fn an_old_copy_does_not_post_to_the_reloaded_panel() {
    let late = start_late(
        "dev.test.post",
        &json!({}),
        r#"import { post } from "kagan/panel";"#,
        r#"run(post("board", { old: true }));"#,
        false,
    );
    let seen = watch_ui();
    finish_late(&late);
    assert_no_event(&seen, "postPage");
}

#[test]
fn an_old_copy_does_not_open_threads_or_pickers_on_the_reloaded_one() {
    let late = start_late(
        "dev.test.open",
        &json!({}),
        r#"import { openThread, openNewThread } from "kagan/host";"#,
        r#"run(openThread("thr_1")); run(openNewThread());"#,
        true,
    );
    let seen = watch_ui();
    finish_late(&late);
    assert_no_event(&seen, "openThread");
    assert_no_event(&seen, "openNewThread");
}

#[test]
fn an_old_copy_does_not_change_the_prompt_draft_of_the_reloaded_one() {
    let late = start_late(
        "dev.test.draft",
        &json!({ "powers": { "areas": ["chat"] } }),
        r#"import * as chat from "kagan/chat";"#,
        r#"run(chat.setDraft("thr_1", "OLD"));"#,
        true,
    );
    let seen = watch_ui();
    finish_late(&late);
    assert_no_event(&seen, "chatDraft");
}

#[test]
fn an_old_copy_does_not_toast_after_the_reload() {
    let late = start_late(
        "dev.test.toast",
        &json!({}),
        r#"import * as host from "kagan/host";"#,
        r#"run(host.toast("OLD"));"#,
        false,
    );
    let seen = watch_ui();
    finish_late(&late);
    assert_no_event(&seen, "toast");
}

#[test]
fn an_old_copy_does_not_write_local_storage_after_the_reload() {
    let late = start_late(
        "dev.test.storage",
        &json!({}),
        "",
        r#"localStorage.setItem("late", "late-value");"#,
        false,
    );
    finish_late(&late);
    let text = std::fs::read_to_string(late.data.join(".local-storage.json")).unwrap_or_default();
    assert!(!text.contains("late-value"), "{text}");
}

const WAITING: &str = r#"
import { next } from "kagan/jobs";
import { log, onContextChanged } from "kagan/host";
log("info", "started");
(async () => {
  try { await next(); } catch (error) { log("error", `job loop stopped: ${error}`); }
})();
(async () => {
  try { await onContextChanged(); } catch (error) { log("error", `context loop stopped: ${error}`); }
})();
"#;

#[test]
fn an_unloaded_copy_does_not_run_its_catch_handlers() {
    let mut dirs = Vec::new();
    let mut plugins = Vec::new();
    for n in 0..12 {
        let id = format!("dev.test.wait{n}");
        let dir = real_script_plugin(&id, &json!({}), WAITING);
        plugins.push(installed_at(dir.path()));
        dirs.push((id, dir));
    }
    let live = real_host(&plugins);
    let data_dir = live.host.read(&()).data_dir.clone();
    let ids: Vec<PluginId> = dirs.iter().map(|(id, _)| PluginId(id.clone())).collect();
    let logs: Vec<PathBuf> = ids
        .iter()
        .map(|id| kg_core::plugin_log_file(&data_dir, id))
        .collect();
    for (id, _) in &dirs {
        real_load(&live.host, id);
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    for log in &logs {
        loop {
            if std::fs::read_to_string(log).is_ok_and(|text| text.contains("started")) {
                break;
            }
            assert!(Instant::now() < deadline, "the plugin never started");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    std::thread::sleep(Duration::from_millis(100));
    for id in &ids {
        futures::executor::block_on(crate::host::dispatch(
            &live.host,
            PluginRequest::Plugin(PluginOp::Disable { id: id.clone() }, None),
        ))
        .unwrap();
    }
    let deadline = Instant::now() + Duration::from_millis(300);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    for log in &logs {
        let text = std::fs::read_to_string(log).unwrap_or_default();
        assert!(!text.contains("job loop stopped"), "{text}");
        assert!(!text.contains("context loop stopped"), "{text}");
    }
}

#[test]
fn an_old_copy_does_not_write_files_after_the_reload() {
    let late = start_late(
        "dev.test.fs",
        &json!({}),
        r#"import { writeFile } from "fs/promises";"#,
        r#"run(writeFile("old.txt", "old"));"#,
        false,
    );
    finish_late(&late);
    assert_not_created(&late.data.join("old.txt"));
}

#[test]
fn an_old_copy_does_not_write_the_database_after_the_reload() {
    let late = start_late(
        "dev.test.database",
        &json!({ "powers": { "areas": ["database"] } }),
        r#"import * as database from "kagan/database";"#,
        r#"run(database.migrate(["CREATE TABLE old (id INTEGER)"]));"#,
        false,
    );
    finish_late(&late);
    assert_not_created(&late.data.join("database.sqlite3"));
}

#[test]
fn an_old_copy_does_not_run_a_process_after_the_reload() {
    let (program, args) = if cfg!(windows) {
        ("cmd", r#"["/C", "echo old > marker.txt"]"#)
    } else {
        ("sh", r#"["-c", "echo old > marker.txt"]"#)
    };
    let extra = json!({
        "powers": {
            "areas": ["process"],
            "run": [{ "program": program }]
        }
    });
    let effect =
        format!(r#"run(hostProcess.run("{program}", {args}, {{ cwd: process.dataDir }}));"#);
    let late = start_late(
        "dev.test.process",
        &extra,
        r#"import * as hostProcess from "kagan/process";"#,
        &effect,
        false,
    );
    finish_late(&late);
    assert_not_created(&late.data.join("marker.txt"));
}

#[test]
fn an_old_copy_does_not_log_after_the_reload() {
    let late = start_late(
        "dev.test.log",
        &json!({}),
        r#"import * as host from "kagan/host";"#,
        r#"host.log("warn", "OLD-LOG");"#,
        false,
    );
    finish_late(&late);
    let data_dir = late.live.host.read(&()).data_dir.clone();
    let log =
        std::fs::read_to_string(kg_core::plugin_log_file(&data_dir, &late.id)).unwrap_or_default();
    assert!(!log.contains("OLD-LOG"), "{log}");
}

#[cfg(not(target_os = "linux"))]
#[test]
fn an_old_copy_does_not_write_the_clipboard_after_the_reload() {
    let late = start_late(
        "dev.test.clipboard",
        &json!({ "powers": { "clipboard": { "write": true } } }),
        r#"import * as host from "kagan/host";"#,
        r#"host.writeClipboardPng("iVBORw0KGgo=");"#,
        false,
    );
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    late.live.host.set_clipboard_png(move |_, _| {
        counter.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    finish_late(&late);
    assert_eq!(
        hits.load(Ordering::Relaxed),
        0,
        "the old copy wrote the clipboard"
    );
}

#[test]
fn an_old_copy_does_not_write_thread_metadata_after_the_reload() {
    let late = start_late(
        "dev.test.metadata",
        &json!({}),
        r#"import * as threads from "kagan/threads";"#,
        r#"run(threads.setMetadata("thr_1", { old: true }));"#,
        true,
    );
    finish_late(&late);
    let deadline = Instant::now() + Duration::from_millis(250);
    loop {
        let value = thread_metadata(&late.live, &late.id);
        assert!(value.is_null(), "the old copy wrote metadata: {value}");
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_old_copy_does_not_ask_after_the_reload() {
    let late = start_late(
        "dev.test.ask",
        &json!({}),
        r#"import * as threads from "kagan/threads";"#,
        r#"run(threads.ask("thr_1", "Old?", [{ id: "yes", label: "Yes" }, { id: "no", label: "No" }]));"#,
        true,
    );
    finish_late(&late);
    let deadline = Instant::now() + Duration::from_millis(250);
    loop {
        assert_eq!(
            thread_interactions(&late.live),
            0,
            "the old copy asked a question"
        );
        if Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
