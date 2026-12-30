#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::Duration;

use super::TestContext as TestAppContext;
use kg_core::Workspace;
use kg_domain::{
    Event, EventKind, Op, OpError, OpResult, PluginId, ProjectId, Role, ThreadId, ThreadOp,
    ThreadStatus, Timestamp, TurnOutcome,
};
use serde_json::{Value, json};

use crate::PluginHostGlobal;
use crate::source;

use super::{
    ID, IDLE_PLUGIN, QUIET_PLUGIN, THREAD, answer_standalone, answered, call, check_plugin,
    downloads_forwarding, emit_events, event_plugin, event_script, event_script_for, forward,
    forward_plugin, forwarded, forwarding, install, installed_at, job_seen, loaded_plugin, open,
    open_kept, plugin_disable, plugin_loaded, plugin_op, plugin_record, real_host,
    real_host_with_thread, real_load, real_probe, real_script_plugin, run, run_op, sample_manifest,
    sleep_command, standalone_approval, thread, write_plugin,
};

#[test]
fn a_tail_that_starts_on_a_whole_line_counts_that_line() {
    use crate::runtime::log::counts;
    use kg_domain::LogCounts;
    let data = tempfile::tempdir().unwrap();
    let id = PluginId("dev.test.tail".into());
    let path = kg_core::plugin_log_file(data.path(), &id);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let info = |message: &str| format!("{{\"level\":\"info\",\"message\":\"{message}\"}}\n");
    let warn = "{\"level\":\"warn\",\"message\":\"w\"}\n";
    let pad = 64 * 1024 - warn.len() - info("").len();
    let tail = format!("{warn}{}", info(&"x".repeat(pad)));
    assert_eq!(tail.len(), 64 * 1024);
    std::fs::write(
        &path,
        format!("{}{}{tail}", warn.repeat(2000), info("older").repeat(2000)),
    )
    .unwrap();
    assert_eq!(
        counts(data.path(), &id),
        LogCounts::Counted { warn: 1, error: 0 }
    );
}

#[test]
fn shared_logs_escape_messages_and_resume_after_complete_lines() {
    let data = tempfile::tempdir().unwrap();
    let id = PluginId(ID.into());
    crate::log(data.path(), &id, crate::Level::Info, "first\nline").unwrap();
    let path = data.path().join("plugins").join(ID).join("logs.jsonl");
    let OpResult::Logs { text, after, .. } = crate::development::logs(&path, 0).unwrap() else {
        panic!("logs")
    };
    assert_eq!(text.lines().count(), 1);
    let line: Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(line["message"], "first\nline");
    crate::log(data.path(), &id, crate::Level::Error, "crash").unwrap();
    let OpResult::Logs {
        text, after: next, ..
    } = crate::development::logs(&path, after).unwrap()
    else {
        panic!("logs")
    };
    assert!(text.contains("crash"));
    assert!(!text.contains("first"));
    assert!(next > after);
    assert!("unknown".parse::<crate::Level>().is_err());
}

#[cfg(unix)]
#[test]
fn writing_a_log_does_not_tighten_an_existing_folder_every_line() {
    use std::os::unix::fs::PermissionsExt as _;

    let data = tempfile::tempdir().unwrap();
    let id = PluginId("dev.test.mode".into());
    let folder = kg_core::plugin_dir(data.path(), &id);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    crate::log(data.path(), &id, crate::Level::Info, "line").unwrap();
    let mode = std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o755, "log changed an existing folder's mode");
}

#[test]
fn the_log_queue_drops_messages_past_its_byte_budget() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let runtime = kg_core::Runtime::tokio(rt.handle().clone());
    let data = tempfile::tempdir().unwrap();
    let id = PluginId(ID.into());
    let store = crate::secret::Store::new(None, data.path().to_path_buf());
    let message = "x".repeat(64 * 1024);
    let sink = crate::secret::sink(&runtime, id.clone(), store);
    for _ in 0..64 {
        sink(kg_script::LogLevel::Info, &message);
    }
    let path = kg_core::plugin_log_file(data.path(), &id);
    let mut last = 0;
    let mut stable = 0;
    for _ in 0..200 {
        rt.block_on(async { tokio::time::sleep(Duration::from_millis(5)).await });
        let lines = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .lines()
            .count();
        if lines > 0 && lines == last {
            stable += 1;
            if stable == 10 {
                break;
            }
        } else {
            stable = 0;
            last = lines;
        }
    }
    assert!(last > 0, "the log queue delivered nothing");
    assert!(last <= 16, "the log queue kept {last} 64 KiB messages");
}

#[test]
fn scaffold_and_types_match_the_running_shell() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("my-plugin");
    crate::development::new("my-plugin", Some(root.clone())).unwrap();
    check_plugin(&root).unwrap();
    let host = std::fs::read_to_string(root.join("kagan.d.ts")).unwrap();
    assert!(host.contains("declare module \"kagan/jobs\""));
    assert!(host.contains("export function next(): Promise<Job>"));
    assert!(host.contains("export function setStatus"));
    assert!(host.contains("declare module \"kagan/process\""));
    assert!(host.contains("declare module \"kagan/browser\""));
    assert!(host.contains("link?: \"terminal\" | \"acp\""));
    assert!(host.contains("options?: Record<string, string>"));
    assert!(host.contains("prompt?: string"));
    assert!(host.contains("export function startAgain(id: string): Promise<Thread>"));
    assert!(host.contains("export function open(threadId: string, url: string): Promise<View>"));
    assert!(
        !host.contains("overlay"),
        "native overlays are gone: {host}"
    );
    assert!(host.contains("declare module \"kagan/downloads\""));
    assert!(host.contains("export function download(url: string, dest: string"));
    assert!(host.contains("declare module \"kagan/sidecar\""));
    assert!(host.contains("export function changed(afterSeq: number): Promise<SidecarStatus>"));
    assert!(crate::development::new("my-plugin", Some(root)).is_err());
    assert!(crate::development::new("../escape", None).is_err());
}

#[test]
fn a_name_the_disk_cannot_hold_is_refused_plainly() {
    let directory = tempfile::tempdir().unwrap();
    let name = "a".repeat(300);
    let error = crate::development::new(&name, Some(directory.path().join(&name))).unwrap_err();
    assert_eq!(error.to_string(), "the plugin name is too long");
}

// The folder is the person's choice, so a name already taken there is a refusal that says how to
// go on, not a raw OS error.
#[test]
fn a_folder_that_is_already_there_is_refused_plainly() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("my-plugin");
    crate::development::new("my-plugin", Some(root.clone())).unwrap();
    let error = crate::development::new("my-plugin", Some(root.clone())).unwrap_err();
    assert!(matches!(error, OpError::Invalid(_)), "{error:?}");
    let said = error.to_string();
    assert!(said.contains(&root.display().to_string()), "{said:?}");
    assert!(said.contains("pick another name or folder"), "{said:?}");
}

#[test]
fn logs_rotate_and_reset_the_cursor() {
    let data = tempfile::tempdir().unwrap();
    let id = PluginId(ID.into());
    let directory = data.path().join("plugins").join(ID);
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("logs.jsonl");
    let previous = directory.join("logs.1.jsonl");
    std::fs::write(&previous, "older").unwrap();
    std::fs::File::create(&path)
        .unwrap()
        .set_len(crate::log::LIMIT)
        .unwrap();
    crate::log(data.path(), &id, crate::Level::Info, "fresh").unwrap();
    assert_eq!(
        std::fs::metadata(&previous).unwrap().len(),
        crate::log::LIMIT
    );
    let OpResult::Logs { text, after, reset } =
        crate::development::logs(&path, crate::log::LIMIT).unwrap()
    else {
        panic!("logs")
    };
    assert!(reset);
    assert!(text.contains("fresh"));
    assert_eq!(after, std::fs::metadata(path).unwrap().len());
    assert!(
        crate::log(
            data.path(),
            &id,
            crate::Level::Info,
            &"x".repeat(usize::try_from(crate::log::LIMIT).unwrap())
        )
        .is_err()
    );
}

#[test]
fn bounded_git_captures_its_output() {
    let mut command = Command::new("git");
    command.arg("--version");
    let (_keep, never) = async_channel::bounded::<()>(1);
    let output = source::run_git(command, Duration::from_secs(5), &never).unwrap();
    assert_eq!(output.code, 0);
    assert!(output.stdout.starts_with(b"git version"));
}

#[cfg(unix)]
#[test]
fn a_stopped_git_step_ends_at_once_with_a_plain_message() {
    let (stop, stopped) = async_channel::bounded::<()>(1);
    let started = std::time::Instant::now();
    let later = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        drop(stop);
    });
    let error = source::run_git(sleep_command(), Duration::from_secs(30), &stopped).unwrap_err();
    later.join().unwrap();
    assert_eq!(error, OpError::Failed("the install was stopped".into()));
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[cfg(unix)]
#[test]
fn a_stop_sent_as_a_message_also_ends_a_git_step() {
    let (stop, stopped) = async_channel::bounded::<()>(1);
    stop.try_send(()).unwrap();
    let error = source::run_git(sleep_command(), Duration::from_secs(30), &stopped).unwrap_err();
    assert_eq!(error, OpError::Failed("the install was stopped".into()));
}

#[test]
fn a_git_step_past_its_limit_says_so() {
    let (_keep, never) = async_channel::bounded::<()>(1);
    let error = source::run_git(sleep_command(), Duration::from_millis(30), &never).unwrap_err();
    assert_eq!(
        error,
        OpError::Failed("git took too long; check the host and try again".into())
    );
}

#[test]
fn a_thread_idle_event_reaches_only_a_subscribed_plugin() {
    TestAppContext::run(|cx| {
        let idle = event_plugin(IDLE_PLUGIN, &["thread.idle"]);
        let quiet = event_plugin(QUIET_PLUGIN, &["thread.archived"]);
        open(cx, &[installed_at(idle.path()), installed_at(quiet.path())]);
        assert!(!plugin_loaded(cx, IDLE_PLUGIN));
        assert!(!plugin_loaded(cx, QUIET_PLUGIN));

        let data = cx.read(|cx| Workspace::global(cx).read(cx).data_dir().to_owned());
        let idle_seen = data
            .join("plugins")
            .join(IDLE_PLUGIN)
            .join("data")
            .join("seen.json");
        let quiet_seen = data
            .join("plugins")
            .join(QUIET_PLUGIN)
            .join("data")
            .join("seen.json");
        std::fs::write(idle.path().join("main.js"), event_script(&idle_seen)).unwrap();
        std::fs::write(quiet.path().join("main.js"), event_script(&quiet_seen)).unwrap();

        let mut store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
        store
            .set_thread_status(&thread(), ThreadStatus::Active, Timestamp(1))
            .unwrap();
        let persisted = store
            .append_events(&thread(), Timestamp(2), [EventKind::Idle])
            .unwrap();
        drop(store);
        assert!(persisted.iter().any(|event| event.kind == EventKind::Idle));
        emit_events(cx, persisted);

        for _ in 0..2000 {
            cx.run_until_parked();
            if idle_seen.is_file() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let seen: Value =
            serde_json::from_str(&std::fs::read_to_string(&idle_seen).unwrap()).unwrap();
        assert_eq!(
            seen,
            json!({
                "kind": "event",
                "type": "idle",
                "threadId": THREAD,
                "projectId": "prj_test",
                "data": null
            })
        );
        assert!(plugin_loaded(cx, IDLE_PLUGIN));
        assert!(!plugin_loaded(cx, QUIET_PLUGIN));
        assert!(!quiet_seen.exists());
    });
}

#[test]
fn a_burst_of_events_reaches_a_plugin_whole() {
    TestAppContext::run(|cx| {
        const BURST: usize = 300;
        let plugin = event_plugin("dev.test.burst", &["thread.idle"]);
        open(cx, &[installed_at(plugin.path())]);
        let data = cx.read(|cx| Workspace::global(cx).read(cx).data_dir().to_owned());
        let seen = data
            .join("plugins")
            .join("dev.test.burst")
            .join("data")
            .join("seen.json");
        std::fs::write(
            plugin.path().join("main.js"),
            format!(
                r#"
import {{ next, reply }} from "kagan/jobs";
import {{ writeFile }} from "fs/promises";
(async () => {{
  let heard = 0;
  for (;;) {{
    const job = await next();
    if (job.kind !== "event") continue;
    heard += 1;
    await writeFile({}, JSON.stringify({{ type: heard === {BURST} ? "all" : "some" }}));
    reply(job.id, null);
  }}
}})();
"#,
                json!(seen)
            ),
        )
        .unwrap();
        let persisted = kg_store::Store::open(data.join("kagan.sqlite3"))
            .unwrap()
            .append_events(&thread(), Timestamp(2), vec![EventKind::Idle; BURST])
            .unwrap();
        emit_events(cx, persisted);
        job_seen(cx, &seen, "all");
    });
}

#[test]
fn turn_events_reach_a_subscribed_plugin() {
    TestAppContext::run(|cx| {
        let plugin = event_plugin(
            "dev.test.turns",
            &["thread.turn.started", "thread.turn.ended"],
        );
        open(cx, &[installed_at(plugin.path())]);
        let data = cx.read(|cx| Workspace::global(cx).read(cx).data_dir().to_owned());
        let dir = data.join("plugins").join("dev.test.turns").join("data");
        let started_path = dir.join("started.json");
        let ended_path = dir.join("ended.json");
        std::fs::write(
            plugin.path().join("main.js"),
            event_script_for("turn.started", &started_path, &ended_path),
        )
        .unwrap();
        let mut store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
        let persisted = store
            .append_events(
                &thread(),
                Timestamp(2),
                [
                    EventKind::TurnStarted,
                    EventKind::TurnEnded {
                        outcome: TurnOutcome::Completed,
                        error: None,
                    },
                ],
            )
            .unwrap();
        drop(store);
        emit_events(cx, persisted);
        let started = job_seen(cx, &started_path, "turn.started");
        assert_eq!(started["data"], Value::Null, "{started}");
        let ended = job_seen(cx, &ended_path, "turn.ended");
        assert_eq!(
            ended["data"],
            json!({ "outcome": "completed", "error": null }),
            "{ended}"
        );
    });
}

#[test]
fn panel_closed_reaches_only_the_owning_subscribed_plugin() {
    TestAppContext::run(|cx| {
        let owner = event_plugin("dev.test.panel-owner", &["panel.closed"]);
        let other = event_plugin("dev.test.panel-other", &["panel.closed"]);
        open(
            cx,
            &[installed_at(owner.path()), installed_at(other.path())],
        );
        let data = cx.read(|cx| Workspace::global(cx).read(cx).data_dir().to_owned());
        let seen = data
            .join("plugins")
            .join("dev.test.panel-owner")
            .join("data")
            .join("seen.json");
        let missed = data
            .join("plugins")
            .join("dev.test.panel-other")
            .join("data")
            .join("seen.json");
        std::fs::write(owner.path().join("main.js"), event_script(&seen)).unwrap();
        std::fs::write(other.path().join("main.js"), event_script(&missed)).unwrap();
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        host.update(cx, |host, cx| {
            host.deliver_panel_closed(&PluginId("dev.test.panel-owner".into()), "board", cx);
        });
        let event = job_seen(cx, &seen, "panel.closed");
        assert_eq!(
            event,
            json!({
                "kind": "event",
                "type": "panel.closed",
                "threadId": null,
                "projectId": null,
                "data": { "panelId": "board" }
            })
        );
        cx.run_until_parked();
        assert!(!missed.exists(), "a non-owner plugin received panel.closed");
    });
}

#[test]
fn usage_reaches_a_subscribed_plugin_as_structured_counts() {
    TestAppContext::run(|cx| {
        let plugin = event_plugin("dev.test.usage", &["thread.usage"]);
        open(cx, &[installed_at(plugin.path())]);
        let data = cx.read(|cx| Workspace::global(cx).read(cx).data_dir().to_owned());
        let seen = data
            .join("plugins")
            .join("dev.test.usage")
            .join("data")
            .join("seen.json");
        std::fs::write(plugin.path().join("main.js"), event_script(&seen)).unwrap();
        let persisted = kg_store::Store::open(data.join("kagan.sqlite3"))
            .unwrap()
            .append_events(
                &thread(),
                Timestamp(2),
                [EventKind::Usage {
                    used: 1234,
                    size: 200_000,
                }],
            )
            .unwrap();
        emit_events(cx, persisted);
        let seen = job_seen(cx, &seen, "usage");
        assert_eq!(
            seen,
            json!({
                "kind": "event",
                "type": "usage",
                "threadId": THREAD,
                "projectId": "prj_test",
                "data": { "used": 1234, "size": 200_000 }
            })
        );
    });
}

const TURN_ENDED_SCRIPT: &str = r#"
import { next, reply } from "kagan/jobs";
import { writeFile } from "fs/promises";
import process from "process";
(async () => {
  for (;;) {
    const job = await next();
    if (job.kind === "event") {
      await writeFile(process.dataDir + "/seen.json", JSON.stringify({ type: job.type, data: job.data }));
    }
    reply(job.id, { text: "ok" });
  }
})();
"#;

#[test]
fn turn_ended_carries_the_last_assistant_message_for_an_acp_thread() {
    use kg_domain::{Link, Role};
    let dir = real_script_plugin(
        "dev.test.assistant",
        &json!({ "events": ["thread.turn.ended"] }),
        TURN_ENDED_SCRIPT,
    );
    let live = real_host_with_thread(&[installed_at(dir.path())]);
    real_load(&live.host, "dev.test.assistant");
    let id = kg_domain::ThreadId(THREAD.into());
    let message = |seq, text: &str| Event {
        thread_id: id.clone(),
        seq,
        at: Timestamp(seq.cast_signed()),
        kind: EventKind::Message {
            role: Role::Agent,
            text: text.into(),
            message_id: Some("m1".into()),
            origin: None,
            attachments: Vec::new(),
        },
    };
    let events = [
        message(1, "Hello "),
        message(2, "world"),
        Event {
            thread_id: id.clone(),
            seq: 3,
            at: Timestamp(3),
            kind: EventKind::TurnEnded {
                outcome: TurnOutcome::Completed,
                error: None,
            },
        },
    ];
    assert_eq!(
        live.host
            .workspace()
            .read(|workspace, _| workspace.thread(&id).unwrap().record().link)
            .unwrap(),
        Link::Acp
    );
    for event in events {
        live.host.update(&mut (), |host, cx| {
            host.deliver_workspace_event(&event, &ProjectId("prj_test".into()), cx);
        });
    }
    let path = live
        .host
        .read(&())
        .plugin_data(&PluginId("dev.test.assistant".into()));
    let seen = path.join("seen.json");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let value: Value = loop {
        if let Ok(text) = std::fs::read_to_string(&seen)
            && let Ok(value) = serde_json::from_str(&text)
        {
            break value;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the event never arrived"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(value["type"], "turn.ended");
    assert_eq!(
        value["data"],
        json!({
            "outcome": "completed",
            "error": null,
            "lastAssistantMessage": { "text": "Hello world", "seq": 2 }
        })
    );
}

fn tracked_agent_message(id: &ThreadId, seq: u64, text: &str) -> Event {
    Event {
        thread_id: id.clone(),
        seq,
        at: Timestamp(seq.cast_signed()),
        kind: EventKind::Message {
            role: Role::Agent,
            text: text.into(),
            message_id: Some("m1".into()),
            origin: None,
            attachments: Vec::new(),
        },
    }
}

#[test]
fn archived_clears_tracked_assistant_text() {
    TestAppContext::run(|cx| {
        let plugin = event_plugin("dev.test.archived-track", &["thread.turn.ended"]);
        open(cx, &[installed_at(plugin.path())]);
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        let id = ThreadId("thr_tracked".into());
        let project = ProjectId("prj_test".into());
        host.update(cx, |host, cx| {
            host.deliver_workspace_event(&tracked_agent_message(&id, 1, "hello"), &project, cx);
        });
        assert!(host.read_with(cx, |host, _| host.turn_assistant.contains_key(&id)));
        let archived = Event {
            thread_id: id.clone(),
            seq: 2,
            at: Timestamp(2),
            kind: EventKind::Archived,
        };
        host.update(cx, |host, cx| {
            host.deliver_workspace_event(&archived, &project, cx);
        });
        assert!(!host.read_with(cx, |host, _| host.turn_assistant.contains_key(&id)));
    });
}

#[test]
fn unload_clears_tracked_assistant_text_when_no_turn_ended_subscriber_remains() {
    TestAppContext::run(|cx| {
        let plugin = event_plugin("dev.test.track-unload", &["thread.turn.ended"]);
        open(cx, &[installed_at(plugin.path())]);
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        let id = ThreadId("thr_tracked".into());
        let project = ProjectId("prj_test".into());
        host.update(cx, |host, cx| {
            host.deliver_workspace_event(&tracked_agent_message(&id, 1, "hello"), &project, cx);
        });
        assert!(host.read_with(cx, |host, _| host.turn_assistant.contains_key(&id)));
        host.update(cx, |host, cx| {
            host.unload(&PluginId("dev.test.track-unload".into()), cx);
        });
        assert!(host.read_with(cx, |host, _| host.turn_assistant.is_empty()));
    });
}

#[test]
fn messages_are_not_tracked_without_a_turn_ended_subscriber() {
    TestAppContext::run(|cx| {
        let plugin = event_plugin("dev.test.idle-track", &["thread.idle"]);
        open(cx, &[installed_at(plugin.path())]);
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        let id = ThreadId("thr_tracked".into());
        let project = ProjectId("prj_test".into());
        host.update(cx, |host, cx| {
            host.deliver_workspace_event(&tracked_agent_message(&id, 1, "hello"), &project, cx);
        });
        assert!(host.read_with(cx, |host, _| host.turn_assistant.is_empty()));
    });
}

#[test]
fn created_and_deleted_events_carry_the_project() {
    TestAppContext::run(|cx| {
        let plugin = event_plugin("dev.test.life", &["thread.created", "thread.deleted"]);
        open(cx, &[installed_at(plugin.path())]);
        let data = cx.read(|cx| Workspace::global(cx).read(cx).data_dir().to_owned());
        let seen = data
            .join("plugins")
            .join("dev.test.life")
            .join("data")
            .join("seen.json");
        std::fs::write(plugin.path().join("main.js"), event_script(&seen)).unwrap();

        let OpResult::Thread(forked) = run(
            cx,
            run_op(
                if cfg!(windows) { "cmd.exe" } else { "/bin/sh" }.into(),
                None,
            ),
        )
        .unwrap() else {
            panic!("run")
        };
        assert_eq!(
            job_seen(cx, &seen, "created"),
            json!({
                "kind": "event",
                "type": "created",
                "threadId": forked.id,
                "projectId": "prj_test",
                "data": null
            })
        );

        let deleting = cx.update(|cx| {
            Workspace::dispatch(
                Op::Thread(ThreadOp::Delete {
                    id: forked.id.clone(),
                    approval_thread_id: None,
                }),
                cx,
            )
        });
        cx.run_until_parked();
        answer_standalone(cx, "approve");
        cx.foreground_executor().block_test(deleting).unwrap();
        assert_eq!(
            job_seen(cx, &seen, "deleted"),
            json!({
                "kind": "event",
                "type": "deleted",
                "threadId": forked.id,
                "projectId": "prj_test",
                "data": null
            })
        );
    });
}

#[test]
fn removing_a_project_delivers_deleted_events_to_plugins() {
    TestAppContext::run(|cx| {
        let plugin = event_plugin("dev.test.removal", &["thread.deleted"]);
        open(cx, &[installed_at(plugin.path())]);
        let data = cx.read(|cx| Workspace::global(cx).read(cx).data_dir().to_owned());
        let seen = data
            .join("plugins")
            .join("dev.test.removal")
            .join("data")
            .join("seen.json");
        std::fs::write(plugin.path().join("main.js"), event_script(&seen)).unwrap();
        let removing = cx.update(|cx| {
            Workspace::dispatch(
                Op::Project(kg_domain::ProjectOp::Remove {
                    id: ProjectId("prj_test".into()),
                }),
                cx,
            )
        });
        cx.run_until_parked();
        answer_standalone(cx, "approve");
        cx.foreground_executor().block_test(removing).unwrap();
        assert_eq!(
            job_seen(cx, &seen, "deleted"),
            json!({
                "kind": "event", "type": "deleted", "threadId": THREAD,
                "projectId": "prj_test", "data": null
            })
        );
    });
}

#[test]
fn a_plugin_without_powers_says_what_it_cannot_do() {
    TestAppContext::run(|cx| {
        let plugin = tempfile::tempdir().unwrap();
        let mut value = sample_manifest();
        value["powers"] = json!({});
        value["settings"] = json!({});
        value["tools"] = json!([]);
        value.as_object_mut().unwrap().remove("instructions");
        write_plugin(plugin.path(), &value);
        open(cx, &[]);
        let install_task = plugin_op(cx, install(plugin.path().display().to_string(), None, None));
        let approval = standalone_approval(cx);
        let detail = approval.detail.expect("the card's parts");
        assert!(
            detail.powers.is_empty(),
            "no extra powers: {:?}",
            detail.powers
        );
        answer_standalone(cx, "decline");
        assert!(cx.foreground_executor().block_test(install_task).is_err());
    });
}

#[test]
fn process_run_refuses_an_env_name_outside_the_grant() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let (_plugin, _grant) = forwarding(
            cx,
            json!({"run": [{"program": "sh", "allowEnv": ["ELECTRON_OZONE_PLATFORM_HINT"]}]}),
        );
        // No shell starts: the grant check fails first, so this holds on every platform.
        let refused = forward(
            cx,
            "process",
            "run",
            &json!(["sh", [], {"env": {"UNGRANTED": "1"}}]),
        )
        .unwrap_err();
        assert!(refused.contains("not granted"), "{refused}");
    });
}

#[cfg(unix)]
#[test]
fn process_run_passes_only_allowlisted_env_into_the_child() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let (_plugin, _grant) = forwarding(
            cx,
            json!({"run": [{"program": "sh", "allowEnv": ["ELECTRON_OZONE_PLATFORM_HINT"]}]}),
        );
        let output = forward(
            cx,
            "process",
            "run",
            &json!([
                "sh",
                ["-c", "printf '%s|%s' \"$ELECTRON_OZONE_PLATFORM_HINT\" \"${KG_SOCKET:-absent}\""],
                {"env": {"ELECTRON_OZONE_PLATFORM_HINT": "x11"}}
            ]),
        )
        .unwrap();
        assert_eq!(output["exitCode"], 0);
        assert_eq!(output["stdout"], "x11|absent", "{output}");
    });
}

#[cfg(unix)]
#[test]
fn process_run_starts_a_data_program_in_the_data_folder() {
    TestAppContext::run(|cx| {
        use std::os::unix::fs::PermissionsExt as _;

        cx.executor().allow_parking();
        let (_plugin, _grant) = forwarding(
            cx,
            json!({"run": [
                {"program": "tool.sh", "from": "data"},
                {"program": "plain.sh", "from": "data"},
                {"program": "link/tool.sh", "from": "data"},
            ]}),
        );
        let data = cx.read(|cx| Workspace::global(cx).read(cx).data_dir().to_owned());
        let dir = data.join("plugins").join(ID).join("data");
        std::fs::create_dir_all(&dir).unwrap();
        let script = "#!/bin/sh\nprintf 'here:%s' \"$(pwd)\"\n";
        std::fs::write(dir.join("tool.sh"), script).unwrap();
        std::fs::write(dir.join("plain.sh"), script).unwrap();
        std::fs::set_permissions(dir.join("tool.sh"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        let output = forward(
            cx,
            "process",
            "run",
            &json!(["tool.sh", [], {"cwd": dir.display().to_string()}]),
        )
        .unwrap();
        let Some(printed) = output["stdout"]
            .as_str()
            .and_then(|stdout| stdout.strip_prefix("here:"))
        else {
            panic!("a data program runs in the data folder: {output}");
        };
        assert_eq!(
            dunce::canonicalize(std::path::Path::new(printed)).unwrap(),
            dunce::canonicalize(&dir).unwrap()
        );
        let refused = forward(cx, "process", "run", &json!(["plain.sh", []])).unwrap_err();
        assert!(refused.contains("is not executable"), "{refused}");
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("tool.sh"), script).unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.join("link")).unwrap();
        let refused = forward(cx, "process", "run", &json!(["link/tool.sh", []])).unwrap_err();
        assert!(
            refused.contains("inside the plugin's data folder"),
            "{refused}"
        );
    });
}

// Without the power the host never registers the module, so the script's import fails the
// load instead of reaching the network.
#[test]
fn downloads_stays_unregistered_without_the_power() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let (_plugin, _grant) = downloads_forwarding(cx, json!({}));
        let error = answered(
            cx,
            forwarded(
                "downloads",
                "download",
                &json!(["https://api.github.com/tool.tgz", "tool.tgz", {"sha256": "a".repeat(64)}]),
            ),
        )
        .unwrap_err();
        assert!(error.to_string().contains("downloads"), "{error}");
    });
}

#[test]
fn downloads_rejects_a_bad_digest_before_the_network() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let (_plugin, _grant) = downloads_forwarding(
            cx,
            json!({"downloads": [{"host": "api.github.com", "maxBytes": 1024}]}),
        );
        let refused = forward(
            cx,
            "downloads",
            "download",
            &json!(["https://api.github.com/tool.tgz", "tool.tgz", {"sha256": "not-hex"}]),
        )
        .unwrap_err();
        assert!(refused.contains("64 hex"), "{refused}");
    });
}

#[test]
fn downloads_rejects_a_dest_outside_the_data_folder() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let (_plugin, _grant) = downloads_forwarding(
            cx,
            json!({"downloads": [{"host": "api.github.com", "maxBytes": 1024}]}),
        );
        let sha = "a".repeat(64);
        for dest in ["..", "../x", "/abs", "a\\b", "a\0b"] {
            let refused = forward(
                cx,
                "downloads",
                "download",
                &json!(["https://api.github.com/tool.tgz", dest, {"sha256": sha}]),
            )
            .unwrap_err();
            assert!(refused.contains("relative path"), "{dest:?}: {refused}");
        }
    });
}

#[test]
fn unloading_a_plugin_cancels_its_downloads() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let (_plugin, _grant) = downloads_forwarding(
            cx,
            json!({"downloads": [{"host": "api.github.com", "maxBytes": 1024}]}),
        );
        // A refused call still loads the plugin, so its cancel flag is readable.
        let _ = forward(
            cx,
            "downloads",
            "download",
            &json!(["https://api.github.com/tool.tgz", "tool.tgz", {"sha256": "not-hex"}]),
        )
        .unwrap_err();
        let cancel = loaded_plugin(cx, |loaded| loaded.downloads.shared())
            .expect("the download test plugin is loaded");
        assert!(!cancel.cancel().load(Ordering::SeqCst));
        run(cx, Op::Plugin(plugin_disable(ID))).unwrap();
        assert!(cancel.cancel().load(Ordering::SeqCst));
    });
}

// The manifest never grants a denied variable, but a tampered in-memory grant must still lose
// to the runtime denylist.
#[test]
fn process_run_refuses_a_denied_env_even_when_the_grant_names_it() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let (_plugin, _grant) = forwarding(
            cx,
            json!({"run": [{"program": "sh", "allowEnv": ["ELECTRON_OZONE_PLATFORM_HINT"]}]}),
        );
        cx.update(|cx| {
            let host = cx.global::<PluginHostGlobal>().0.clone();
            host.update(cx, |host, _| {
                host.active
                    .get_mut(&PluginId(ID.into()))
                    .expect("active")
                    .grant
                    .powers
                    .run[0]
                    .allow_env
                    .insert("LD_PRELOAD".into());
            });
        });
        // No shell starts: the denylist check fails first, so this holds on every platform.
        let refused = forward(
            cx,
            "process",
            "run",
            &json!(["sh", [], {"env": {"LD_PRELOAD": "/tmp/x.so"}}]),
        )
        .unwrap_err();
        assert!(refused.contains("cannot be set"), "{refused}");
    });
}

#[cfg(unix)]
#[test]
fn plugin_folders_are_private_and_existing_ones_are_tightened() {
    TestAppContext::run(|cx| {
        use std::os::unix::fs::PermissionsExt as _;

        use super::{call, open_kept, plugin_dir};

        let plugin = plugin_dir();
        let data = tempfile::tempdir().unwrap();
        let path = data.path().to_path_buf();
        let plugins = path.join("plugins");
        let id_dir = plugins.join(ID);
        let plugin_data = id_dir.join("data");
        std::fs::create_dir_all(&plugin_data).unwrap();
        for folder in [&plugins, &id_dir, &plugin_data] {
            std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        open_kept(cx, &path, data, &[installed_at(plugin.path())]);
        call(cx, "echo", json!({ "text": "hi" })).unwrap();
        for folder in [&plugins, &id_dir, &plugin_data] {
            let mode = std::fs::symlink_metadata(folder)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700, "{} is {mode:o}", folder.display());
        }
    });
}

const ORDER_EVENTS: &str = r#"
import { next, reply } from "kagan/jobs";
const seen = [];
(async () => { for (;;) { const job = await next();
  if (job.kind === "event") { seen.push(Number(job.threadId)); reply(job.id, null); }
  else reply(job.id, { text: JSON.stringify(seen) }); } })();
"#;

#[test]
fn events_reach_a_plugin_in_order_on_the_real_runtime() {
    let dir = real_script_plugin(
        "dev.test.events",
        &json!({ "events": ["thread.idle"] }),
        ORDER_EVENTS,
    );
    let live = real_host(&[installed_at(dir.path())]);
    real_load(&live.host, "dev.test.events");
    for n in 0..300 {
        let event = Event {
            thread_id: kg_domain::ThreadId(n.to_string()),
            seq: 0,
            at: Timestamp(1),
            kind: EventKind::Idle,
        };
        live.host.update(&mut (), |host, cx| {
            host.deliver_workspace_event(&event, &ProjectId("p".into()), cx);
        });
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let seen: Vec<u32> = loop {
        let text = real_probe(&live.host, "dev.test.events");
        let seen: Vec<u32> = serde_json::from_str(&text).unwrap();
        if seen.len() == 300 || std::time::Instant::now() >= deadline {
            break seen;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(seen.len(), 300);
    let swapped = seen.windows(2).filter(|pair| pair[0] > pair[1]).count();
    assert_eq!(swapped, 0, "events arrived out of order");
}

const SMOKE: &str = r#"
import * as jobs from "kagan/jobs";
import * as panel from "kagan/panel";
import * as host from "kagan/host";
import * as fs from "fs/promises";
import * as hostProcess from "kagan/process";
import * as downloads from "kagan/downloads";
import * as sidecar from "kagan/sidecar";
import * as threads from "kagan/threads";
import * as database from "kagan/database";
import * as browser from "kagan/browser";
import * as programs from "kagan/programs";
import consoleDefault from "console";
import cryptoDefault, { randomBytes, createHash, randomUUID, getRandomValues } from "crypto";
import osDefault, { platform as osPlatform, arch as osArch, EOL, homedir, tmpdir } from "os";
import processDefault, { env, platform as processPlatform, arch as processArch, dataDir } from "process";

const exported = [
  ["jobs", jobs, ["next", "reply", "fail"]],
  ["panel", panel, ["post", "load"]],
  ["host", host, ["pluginId", "log", "settings", "context", "theme", "threadOnScreen", "onContextChanged", "openThread", "openNewThread", "openPanel", "openUrl", "toast", "pasteIntoThread", "writeClipboardPng", "setStatus", "setCommandState", "setCommandTitle"]],
  ["fs", fs, ["readFile", "writeFile", "mkdir", "readdir", "stat", "unlink", "rename", "exists"]],
  ["process", hostProcess, ["run"]],
  ["downloads", downloads, ["download"]],
  ["sidecar", sidecar, ["status", "start", "stop", "changed"]],
  ["threads", threads, ["sidebar", "output", "get", "list", "stop", "startAgain", "send", "sendIfIdle", "archive", "unarchive", "remove", "setPinned", "rename", "reparent", "markRead", "pendingInteractions", "metadata", "setMetadata", "events", "waitEvent", "wait", "ask", "projects", "project", "environment", "restoreEnvironment", "spawn", "changes", "diff"]],
  ["database", database, ["migrate", "query", "run", "transaction"]],
  ["browser", browser, ["open", "status", "snapshot", "goto", "back", "forward", "reload", "click", "fill", "type", "press", "select", "scroll", "close"]],
  ["programs", programs, ["list", "save", "remove"]],
];
for (const [label, module, names] of exported) {
  if (typeof module !== "object") throw new Error(`${label} did not load`);
  for (const name of names) {
    if (typeof module[name] !== "function") throw new Error(`${label}.${name} is missing`);
  }
}
for (const name of ["setTimeout", "clearTimeout", "setInterval", "clearInterval", "queueMicrotask", "encodeURIComponent", "decodeURIComponent", "TextEncoder", "TextDecoder"]) {
  if (typeof globalThis[name] !== "function") throw new Error(`missing global ${name}`);
}
if (consoleDefault !== globalThis.console || cryptoDefault !== globalThis.crypto || processDefault !== globalThis.process) {
  throw new Error("built-in modules do not match their globals");
}
for (const name of ["debug", "log", "info", "warn", "error"]) {
  if (typeof consoleDefault[name] !== "function") throw new Error(`missing console.${name}`);
}
const encodedBytes = new TextEncoder().encode("hé");
const decodedText = new TextDecoder("utf-8", { fatal: true }).decode(encodedBytes);
const target = new Uint8Array(4);
const encodedInto = new TextEncoder().encodeInto("hé", target);
let fatalRejected = false;
try { new TextDecoder("utf-8", { fatal: true }).decode(new Uint8Array([0xff])); } catch (_) { fatalRejected = true; }
const sha256 = createHash("sha256").update("abc").digest("hex");
const uuid = randomUUID();
const filled = new Uint8Array(16);
const filledSame = getRandomValues(filled) === filled;
const random = randomBytes(8);
const randomHex = random.toString("hex");
if (randomHex.length !== 16 || ![...randomHex].every((ch) => "0123456789abcdef".includes(ch))) {
  throw new Error("crypto.randomBytes hex");
}
if (!processDefault.dataDir || processDefault.dataDir !== dataDir) throw new Error("process.dataDir");
if (osPlatform() !== processPlatform || osArch() !== processArch || EOL !== osDefault.EOL || !homedir() || !tmpdir() || randomBytes(2).length !== 2) {
  throw new Error("built-in module exports");
}
const uri = decodeURIComponent(encodeURIComponent("a b/é?"));
const report = {
  modules: exported.length,
  encoded: Array.from(encodedBytes),
  decoded: decodedText,
  encodeInto: [encodedInto.read, encodedInto.written],
  fatalRejected,
  sha256,
  uuidLength: uuid.length,
  randomLength: random.length,
  filledSame,
  uri,
  processPlatform,
  processArch,
  envKeys: Object.keys(env).length,
  osPlatform: osDefault.platform(),
  osArch: osDefault.arch(),
  osEol: osDefault.EOL,
};
(async () => {
  for (;;) {
    const job = await jobs.next();
    if (job.kind === "tool" && job.name === "probe") {
      const microtasks = ["sync"];
      await new Promise((resolve) => {
        queueMicrotask(() => {
          microtasks.push("microtask");
          resolve();
        });
      });
      jobs.reply(job.id, { text: JSON.stringify({ ...report, microtasks: microtasks.join(",") }) });
    } else {
      jobs.reply(job.id, null);
    }
  }
})();
"#;

struct SmokeFixture {
    _smoke: tempfile::TempDir,
    _legacy: tempfile::TempDir,
    data: tempfile::TempDir,
    data_dir: std::path::PathBuf,
    plugins: Vec<kg_domain::Plugin>,
}

fn smoke_fixture() -> SmokeFixture {
    let powers = json!({
        "clipboard": { "write": true },
        "areas": ["threads", "database", "process", "browser", "programs"],
        "fetch": [{ "host": "http://127.0.0.1:47321", "methods": ["GET"] }],
        "downloads": [{ "host": "example.test", "maxBytes": 1024 }],
        "sidecar": [{ "program": "sidecar.sh", "ports": [47321] }]
    });
    let smoke = forward_plugin(SMOKE, powers);
    let data = tempfile::tempdir().unwrap();
    let data_dir = dunce::canonicalize(data.path()).unwrap();
    let sidecar = kg_core::plugin_data_dir(&data_dir, &PluginId(ID.into())).join("sidecar.sh");
    std::fs::create_dir_all(sidecar.parent().unwrap()).unwrap();
    std::fs::write(&sidecar, "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&sidecar, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let manifest = crate::manifest::read(smoke.path(), &data_dir).unwrap();
    let approved = serde_json::to_value(crate::manifest::Grant::of(&manifest)).unwrap();
    let smoke_record = plugin_record(smoke.path(), manifest.id, approved);
    let legacy = tempfile::tempdir().unwrap();
    let legacy_record = legacy_record(legacy.path());
    SmokeFixture {
        _smoke: smoke,
        _legacy: legacy,
        data,
        data_dir,
        plugins: vec![smoke_record, legacy_record],
    }
}

fn legacy_record(root: &std::path::Path) -> kg_domain::Plugin {
    let mut declared = sample_manifest();
    declared["id"] = json!("dev.test.legacy");
    declared["powers"] = json!({
        "clipboard": { "read": true, "write": true },
        "areas": ["threads", "chat"]
    });
    declared["ui"] = json!({
        "panels": [{
            "id": "board",
            "title": "Board",
            "web": "ui/board.html",
            "placement": "left",
            "store": true,
            "replaces": "threads"
        }]
    });
    declared["tools"] = json!([{
        "name": "legacy_probe",
        "description": "Boot a legacy approval",
        "input": "schemas/any.json",
        "scope": "all"
    }]);
    write_plugin(root, &declared);
    std::fs::write(
        root.join("main.js"),
        "import { next, reply } from \"kagan/jobs\";\n\
         (async () => { const job = await next(); reply(job.id, { text: \"legacy-booted\" }); })();\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("ui")).unwrap();
    std::fs::write(root.join("ui/board.html"), "<p>board</p>").unwrap();
    let mut record = installed_at(root);
    record.approved["powers"]["clipboard"]["read"] = json!(true);
    record
}

fn tool_text(cx: &mut TestAppContext, name: &str, input: Value) -> String {
    let reply = call(cx, name, input).unwrap();
    let OpResult::ToolReply { text, is_error } = reply else {
        panic!("not a tool reply");
    };
    assert!(!is_error, "{text}");
    text
}

#[test]
fn live_quickjs_runtime_loads_every_module_and_legacy_approval() {
    TestAppContext::run(|cx| {
        let SmokeFixture {
            _smoke,
            _legacy,
            data,
            data_dir,
            plugins,
        } = smoke_fixture();
        open_kept(cx, &data_dir, data, &plugins);
        let report: Value = serde_json::from_str(&tool_text(cx, "probe", json!({}))).unwrap();
        let expected = json!({
            "modules": 11,
            "encoded": [104, 195, 169],
            "decoded": "hé",
            "encodeInto": [2, 3],
            "fatalRejected": true,
            "sha256": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "uuidLength": 36,
            "randomLength": 8,
            "filledSame": true,
            "uri": "a b/é?",
            "processPlatform": std::env::consts::OS,
            "processArch": std::env::consts::ARCH,
            "envKeys": 0,
            "osPlatform": std::env::consts::OS,
            "osArch": std::env::consts::ARCH,
            "osEol": if cfg!(windows) { "\r\n" } else { "\n" },
            "microtasks": "sync,microtask",
        });
        assert_eq!(report, expected);
        assert_eq!(tool_text(cx, "legacy_probe", json!({})), "legacy-booted");
    });
}
