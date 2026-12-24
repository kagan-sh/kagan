use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

#[test]
fn an_old_copy_does_not_fail_the_reloaded_one() {
    let (mut tried, mut bad, mut notes) = (0, 0, Vec::new());
    for round in 0..6u64 {
        let old = format!("{GOOD}\nsetTimeout(() => {{ for (;;) {{}} }}, 150);");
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
    for round in 0..15u64 {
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
    assert_eq!(bad, 0, "{bad} of 15 stale titles");
}

const SPIN_MS: u64 = 35;
const ROUNDS: usize = 20;

fn spin_effect(imports: &str, effect: &str) -> String {
    format!(
        r#"
{imports}
setTimeout(() => {{
  const start = Date.now();
  localStorage.setItem("spinning", String(start));
  while (Date.now() < start + {SPIN_MS}) {{}}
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
    seen: Arc<Mutex<Vec<String>>>,
}

// Only a round whose unload lands while the old copy still spins has its call come late.
fn late_call(id: &str, extra: &Value, imports: &str, effect: &str, with_thread: bool) -> Late {
    let id = PluginId(id.into());
    for _ in 0..ROUNDS {
        let dir = real_script_plugin(&id.0, extra, &spin_effect(imports, effect));
        let plugins = [installed_at(dir.path())];
        let live = if with_thread {
            real_host_with_thread(&plugins)
        } else {
            real_host(&plugins)
        };
        let seen = watch_ui(&live);
        let data = live.host.read(&()).plugin_data(&id);
        real_load(&live.host, &id.0);
        std::fs::write(dir.path().join("main.js"), GOOD).unwrap();
        let started = wait_spinning(&data);
        live.host.update(&mut (), |host, cx| host.unload(&id, cx));
        let unloaded = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        if unloaded.as_millis() >= u128::from(started + SPIN_MS) {
            continue;
        }
        reload(&live.host, &id).unwrap();
        real_load(&live.host, &id.0);
        return Late {
            _plugin: dir,
            live,
            id,
            data,
            seen,
        };
    }
    panic!("no unload of {ROUNDS} landed while the old copy was running");
}

fn wait_spinning(data: &Path) -> u64 {
    let file = data.join(".local-storage.json");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let started = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|values| values["spinning"].as_str()?.parse().ok());
        if let Some(started) = started {
            return started;
        }
        assert!(
            Instant::now() < deadline,
            "the old load never reached its late call"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn watch_ui(live: &RealHost) -> Arc<Mutex<Vec<String>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let recorded = seen.clone();
    let copied = seen.clone();
    live.host.set_clipboard_png(move |_, _| {
        copied.lock().unwrap().push("clipboard".to_owned());
        Ok(())
    });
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

fn assert_no_event(late: &Late, label: &str) {
    let seen = late.seen.lock().unwrap();
    assert!(
        !seen.iter().any(|event| event == label),
        "{label}: {seen:?}"
    );
}

fn assert_no_log(late: &Late, line: &str) {
    std::thread::sleep(Duration::from_millis(250));
    let data_dir = late.live.host.read(&()).data_dir.clone();
    let log =
        std::fs::read_to_string(kg_core::plugin_log_file(&data_dir, &late.id)).unwrap_or_default();
    assert!(!log.contains(line), "{log}");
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
    let late = late_call(
        "dev.test.state",
        &json!({ "commands": [{ "id": "stage", "title": "Stage", "kind": "toggle" }] }),
        r#"import { setCommandState } from "kagan/host";"#,
        r#"setCommandState("stage", { on: true });"#,
        false,
    );
    let state = late.live.host.read(&());
    assert!(
        !state.command_states.contains_key(&late.id),
        "the old copy set the new load's command state"
    );
}

#[test]
fn an_old_copy_does_not_open_a_panel_on_the_reloaded_one() {
    let late = late_call(
        "dev.test.panel",
        &json!({}),
        r#"import { openPanel } from "kagan/host";"#,
        r#"run(openPanel("board", { old: true }));"#,
        false,
    );
    assert_no_event(&late, "openPanel");
}

#[test]
fn an_old_copy_does_not_post_to_the_reloaded_panel() {
    let late = late_call(
        "dev.test.post",
        &json!({}),
        r#"import { post } from "kagan/panel";"#,
        r#"run(post("board", { old: true }));"#,
        false,
    );
    assert_no_event(&late, "postPage");
}

#[test]
fn an_old_copy_does_not_open_threads_or_pickers_on_the_reloaded_one() {
    let late = late_call(
        "dev.test.open",
        &json!({}),
        r#"import { openThread, openNewThread } from "kagan/host";"#,
        r#"run(openThread("thr_1")); run(openNewThread());"#,
        true,
    );
    assert_no_event(&late, "openThread");
    assert_no_event(&late, "openNewThread");
}

#[test]
fn an_old_copy_does_not_change_the_prompt_draft_of_the_reloaded_one() {
    let late = late_call(
        "dev.test.draft",
        &json!({ "powers": { "areas": ["chat"] } }),
        r#"import * as chat from "kagan/chat";"#,
        r#"run(chat.setDraft("thr_1", "OLD"));"#,
        true,
    );
    assert_no_event(&late, "chatDraft");
}

#[test]
fn an_old_copy_does_not_toast_after_the_reload() {
    let late = late_call(
        "dev.test.toast",
        &json!({}),
        r#"import * as host from "kagan/host";"#,
        r#"run(host.toast("OLD"));"#,
        false,
    );
    assert_no_event(&late, "toast");
}

#[test]
fn an_old_copy_does_not_write_local_storage_after_the_reload() {
    let late = late_call(
        "dev.test.storage",
        &json!({}),
        "",
        r#"localStorage.setItem("late", "late-value");"#,
        false,
    );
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
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        crate::runtime::tasks::REFUSED.load(Ordering::Relaxed),
        0,
        "an unloaded copy ran its catch handlers and called the host"
    );
}

#[test]
fn an_old_copy_does_not_write_files_after_the_reload() {
    let late = late_call(
        "dev.test.fs",
        &json!({}),
        r#"import { writeFile } from "fs/promises";"#,
        r#"run(writeFile("old.txt", "old"));"#,
        false,
    );
    assert_not_created(&late.data.join("old.txt"));
}

#[test]
fn an_old_copy_does_not_write_the_database_after_the_reload() {
    let late = late_call(
        "dev.test.database",
        &json!({ "powers": { "areas": ["database"] } }),
        r#"import * as database from "kagan/database";"#,
        r#"run(database.migrate(["CREATE TABLE old (id INTEGER)"]));"#,
        false,
    );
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
    let late = late_call(
        "dev.test.process",
        &extra,
        r#"import * as hostProcess from "kagan/process";"#,
        &effect,
        false,
    );
    assert_not_created(&late.data.join("marker.txt"));
}

#[test]
fn an_old_copy_does_not_write_the_console_after_the_reload() {
    let late = late_call(
        "dev.test.console",
        &json!({}),
        "",
        r#"console.error("OLD-CONSOLE");"#,
        false,
    );
    assert_no_log(&late, "OLD-CONSOLE");
}

#[test]
fn an_old_copy_does_not_log_after_the_reload() {
    let late = late_call(
        "dev.test.log",
        &json!({}),
        r#"import * as host from "kagan/host";"#,
        r#"host.log("warn", "OLD-LOG");"#,
        false,
    );
    assert_no_log(&late, "OLD-LOG");
}

#[cfg(not(target_os = "linux"))]
#[test]
fn an_old_copy_does_not_write_the_clipboard_after_the_reload() {
    let late = late_call(
        "dev.test.clipboard",
        &json!({ "powers": { "clipboard": { "write": true } } }),
        r#"import * as host from "kagan/host";"#,
        r#"host.writeClipboardPng("iVBORw0KGgo=");"#,
        false,
    );
    assert_no_event(&late, "clipboard");
}

#[test]
fn an_old_copy_does_not_write_thread_metadata_after_the_reload() {
    let late = late_call(
        "dev.test.metadata",
        &json!({}),
        r#"import * as threads from "kagan/threads";"#,
        r#"run(threads.setMetadata("thr_1", { old: true }));"#,
        true,
    );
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
    let late = late_call(
        "dev.test.ask",
        &json!({}),
        r#"import * as threads from "kagan/threads";"#,
        r#"run(threads.ask("thr_1", "Old?", [{ id: "yes", label: "Yes" }, { id: "no", label: "No" }]));"#,
        true,
    );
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
