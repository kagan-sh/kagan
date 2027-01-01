use std::time::{Duration, Instant};

use super::TestContext as TestAppContext;
use kg_core::{PluginRequest, Workspace};
use kg_domain::{
    ConfigOp, EnvironmentSpec, Op, OpError, OpResult, PluginId, PluginKeymap, PluginOp, ProjectId,
    ThreadId, ThreadOp, ThreadStatus,
};
use serde_json::{Value, json};

use crate::PluginHostGlobal;

use super::{
    AREAS_PROBE, COMMAND_PROBE, ID, MAIN, RENAME_PROBE, THREAD, THREAD_OPS, answered, await_op,
    call, call_and_approve, config_get, config_op, config_set_op, dispatched, example_roots,
    forward, forward_plugin, forward_script, forwarded, forwarded_reply, forwarding, hides_agent,
    installed, installed_at, loaded, open, pick_worker, plugin_dir, plugin_disable, plugin_enable,
    plugin_keymap, plugin_loaded, probe_plugin, real_call, real_host, real_script_plugin, run,
    sample_manifest, set_plugin_value, settled, shell, sleeping, thread, write_plugin,
};
#[cfg(unix)]
use super::{alive, start_tree};

fn threads_forward() -> String {
    forward_script("import * as threads from \"kagan/threads\";", "threads")
}

fn sent_message(cx: &mut TestAppContext, id: &str) -> Value {
    let events = forward(
        cx,
        "threads",
        "events",
        &json!([id, {"order": "desc", "limit": 8}]),
    )
    .unwrap();
    events
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["type"] == "message")
        .expect("the sent message")
        .clone()
}

fn watch_echo(cx: &mut TestAppContext) -> kg_core::RuntimeTask<Result<OpResult, OpError>> {
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::CallTool {
                id: thread(),
                name: "echo".into(),
                input: json!({"text":"watch"}),
            }),
            cx,
        )
    })
}

fn run_plugin(cx: &mut TestAppContext) -> (&'static str, Vec<&'static str>, tempfile::TempDir) {
    cx.executor().allow_parking();
    let (name, args) = shell();
    let script = forward_script(
        "import * as process from \"kagan/process\";\nimport * as host from \"kagan/host\";",
        "process, host",
    );
    let plugin = forward_plugin(
        &script,
        json!({ "areas": ["process"], "run": [{ "program": name }] }),
    );
    open(cx, &[installed(plugin.path())]);
    (name, args, plugin)
}

#[test]
fn a_stale_command_finish_does_not_clear_a_new_activation_run() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], COMMAND_PROBE);
        open(cx, &[installed(plugin.path())]);
        let id = PluginId(ID.into());
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        host.update(cx, |host, cx| {
            let old = host
                .command_started(&id, "ping", cx)
                .expect("ping is known")
                .activation;
            assert!(old.is_some(), "the installed plugin has an activation");
            assert!(host.command_running(&id, "ping"));
            host.unload(&id, cx);
            host.begin_activation(&id);
            let new = host
                .command_started(&id, "ping", cx)
                .expect("ping stays known")
                .activation;
            assert_ne!(old, new, "a new activation numbers its run apart");
            host.command_finished(&id, "ping", old, cx);
            assert!(
                host.command_running(&id, "ping"),
                "an old activation's finish cannot clear the new run"
            );
            host.command_finished(&id, "ping", new, cx);
            assert!(!host.command_running(&id, "ping"));
        });
    });
}

#[test]
fn a_paused_activation_is_restored_unless_it_is_committed() {
    TestAppContext::run(|cx| {
        open(cx, &[]);
        let id = PluginId(ID.into());
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        let before = host.update(cx, |host, _| {
            host.begin_activation(&id);
            host.activation(&id)
        });
        assert!(before.is_some());
        let dropped = host.update(cx, |host, _| host.pause_activation(&id));
        assert_eq!(host.read_with(cx, |host, _| host.activation(&id)), None);
        drop(dropped);
        assert_eq!(host.read_with(cx, |host, _| host.activation(&id)), before);
        let kept = host.update(cx, |host, _| host.pause_activation(&id));
        kept.commit();
        assert_eq!(host.read_with(cx, |host, _| host.activation(&id)), None);
    });
}

#[test]
fn settings_are_typed_by_the_manifest() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);

        assert_eq!(
            run(cx, config_get("sounds")).unwrap(),
            OpResult::Setting(json!(true))
        );
        assert_eq!(
            run(cx, config_get("retries")).unwrap(),
            OpResult::Setting(json!(3))
        );
        let error = run(cx, config_set_op("sounds", json!("loud"), None)).unwrap_err();
        assert!(error.to_string().contains("takes true or false"), "{error}");
        let number_error = run(cx, config_set_op("retries", json!("three"), None)).unwrap_err();
        assert!(
            number_error
                .to_string()
                .contains("takes a number, like 3 or 2.5"),
            "{number_error}"
        );
        assert!(matches!(
            run(
                cx,
                config_op(
                    ConfigOp::Get {
                        key: "missing".into()
                    },
                    None
                )
            ),
            Err(OpError::Invalid(_))
        ));
        run(cx, config_set_op("sounds", json!(false), None)).unwrap();
        run(cx, config_set_op("retries", json!(2.5), None)).unwrap();
        assert_eq!(
            run(cx, config_get("retries")).unwrap(),
            OpResult::Setting(json!(2.5))
        );
        assert_eq!(
            call(cx, "echo", json!({ "text": "hi" })).unwrap(),
            OpResult::ToolReply {
                text: format!("{ID} hi false"),
                is_error: false
            }
        );
    });
}

#[test]
fn a_removed_project_keeps_its_stored_id() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);
        let id = PluginId(ID.into());
        let config = |op| {
            Op::Plugin(PluginOp::Config {
                id: id.clone(),
                op,
                thread_id: None,
            })
        };
        run(
            cx,
            config(ConfigOp::Set {
                key: "board".into(),
                value: Some(json!("prj_test")),
            }),
        )
        .unwrap();
        set_plugin_value(cx, &id, "board", &json!("prj_gone"));
        run(
            cx,
            Op::Plugin(PluginOp::Reload {
                id: id.clone(),
                thread_id: None,
            }),
        )
        .unwrap();
        assert_eq!(
            run(
                cx,
                config(ConfigOp::Get {
                    key: "board".into()
                })
            )
            .unwrap(),
            OpResult::Setting(json!("prj_gone"))
        );
    });
}

#[test]
fn a_stored_project_id_loads_only_as_text_or_null() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);
        let id = PluginId(ID.into());
        let get = Op::Plugin(PluginOp::Config {
            id: id.clone(),
            op: ConfigOp::Get {
                key: "board".into(),
            },
            thread_id: None,
        });
        let reload = Op::Plugin(PluginOp::Reload {
            id: id.clone(),
            thread_id: None,
        });
        for old in [json!(true), json!(3), json!({ "id": "prj_kagan" })] {
            set_plugin_value(cx, &id, "board", &old);
            run(cx, reload.clone()).unwrap();
            assert_eq!(
                run(cx, get.clone()).unwrap(),
                OpResult::Setting(Value::Null)
            );
        }
        set_plugin_value(cx, &id, "board", &json!("prj_gone"));
        run(cx, reload).unwrap();
        assert_eq!(run(cx, get).unwrap(), OpResult::Setting(json!("prj_gone")));
    });
}

#[test]
fn a_stored_number_coerces_or_falls_back_on_load() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);
        let id = PluginId(ID.into());
        let get = Op::Plugin(PluginOp::Config {
            id: id.clone(),
            op: ConfigOp::Get {
                key: "retries".into(),
            },
            thread_id: None,
        });
        let reload = Op::Plugin(PluginOp::Reload {
            id: id.clone(),
            thread_id: None,
        });
        set_plugin_value(cx, &id, "retries", &json!("30"));
        run(cx, reload.clone()).unwrap();
        assert_eq!(run(cx, get.clone()).unwrap(), OpResult::Setting(json!(30)));
        cx.update(|cx| {
            let data = Workspace::global(cx).read(cx).data_dir().to_owned();
            let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
            store
                .set_plugin_value(&id, "retries", &json!(true))
                .unwrap();
        });
        run(cx, reload).unwrap();
        assert_eq!(run(cx, get).unwrap(), OpResult::Setting(json!(3)));
    });
}

#[test]
fn native_modules_exist_only_when_their_areas_are_granted() {
    TestAppContext::run(|cx| {
        for area in ["process", "threads", "browser"] {
            let plugin = plugin_dir();
            let import = format!("import * as native from 'kagan/{area}';\n");
            std::fs::write(plugin.path().join("main.js"), format!("{import}{MAIN}")).unwrap();
            open(cx, &[installed(plugin.path())]);
            let error = call(cx, "echo", json!({ "text": "hi" })).unwrap_err();
            assert!(
                error.to_string().contains(&format!("kagan/{area}")),
                "{error}"
            );
            assert!(!loaded(cx));

            let mut declared = sample_manifest();
            declared["powers"]["areas"] = json!([area]);
            std::fs::write(
                plugin.path().join(crate::manifest::FILE),
                declared.to_string(),
            )
            .unwrap();
            open(cx, &[installed(plugin.path())]);
            assert!(matches!(
                call(cx, "echo", json!({ "text": "hi" })),
                Ok(OpResult::ToolReply {
                    is_error: false,
                    ..
                })
            ));
        }
    });
}

const BROWSER_FORWARD: &str = r#"
import { next, reply } from "kagan/jobs";
import * as browser from "kagan/browser";

const modules = { browser };
    (async () => {
      for (;;) {
        const job = await next();
        try {
          const { module, call, args } = job.input;
          const value = await modules[module][call](...args);
          reply(job.id, { text: JSON.stringify(value ?? null) });
        } catch (error) { reply(job.id, { text: String(error), isError: true }); }
      }
    })();

"#;

#[test]
fn a_plugin_reaches_the_browser_only_through_its_area() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&["browser"], BROWSER_FORWARD);
        open(cx, &[installed(plugin.path())]);
        let mut call = |name: &str, args: Value| {
            forwarded_reply(answered(
                cx,
                Op::Thread(ThreadOp::CallTool {
                    id: thread(),
                    name: "probe".into(),
                    input: json!({ "module": "browser", "call": name, "args": args }),
                }),
            ))
        };
        let refused = call("click", json!([THREAD, 1.5])).unwrap_err();
        assert!(refused.contains("ref must be a whole number"), "{refused}");
        let missing = call("open", json!([THREAD, "example.com"])).unwrap_err();
        assert!(missing.contains("kagan/browser.open"), "{missing}");
        assert!(
            missing.contains("the ui driver needs a kagan window"),
            "{missing}"
        );
    });
}

#[test]
fn a_plugin_rename_keeps_a_locked_title() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&["threads"], RENAME_PROBE);
        open(cx, &[installed(plugin.path())]);
        let OpResult::Thread(named) = run(
            cx,
            Op::Thread(ThreadOp::Rename {
                id: thread(),
                title: "Named".into(),
            }),
        )
        .unwrap() else {
            panic!("window rename")
        };
        assert!(named.title_locked);
        let OpResult::ToolReply { text, .. } = real_call(cx, "probe").unwrap() else {
            panic!("tool reply")
        };
        assert!(
            text.contains("the title is kept; rename it in the window"),
            "{text}"
        );
        let OpResult::Thread(kept) = run(cx, Op::Thread(ThreadOp::Get { id: thread() })).unwrap()
        else {
            panic!("thread")
        };
        assert_eq!(kept.title, "Named");
    });
}

#[test]
fn approved_areas_dispatch_core_and_keep_database_transactions() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&["threads", "database"], AREAS_PROBE);
        open(cx, &[installed(plugin.path())]);
        assert_eq!(
            plugin_keymap(
                cx,
                PluginKeymap::Set {
                    action: format!("{ID}:ping"),
                    key: "ctrl-alt-o".into(),
                    reset: false,
                }
            )
            .unwrap(),
            OpResult::Setting(json!({ "ok": true }))
        );
        let OpResult::ToolReply { text, is_error } = real_call(cx, "probe").unwrap() else {
            panic!("tool reply")
        };
        assert!(!is_error, "{text}");
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["thread"]["id"], THREAD);
        assert_eq!(value["thread"]["pinned"], true);
        assert_eq!(value["metadata"], json!({ "own": true }));
        assert_eq!(value["sidebar"]["threads"][0]["pinned"], true);
        assert!(value["sidebar"]["threads"][0].get("provider").is_none());
        // The fixture runs `claude-code`, which is not a marked agent: the field is there, and null.
        assert_eq!(
            value["sidebar"]["threads"][0].get("agent"),
            Some(&Value::Null)
        );
        assert_eq!(value["thread"].get("agent"), Some(&Value::Null));
        assert_eq!(
            value["sidebar"]["threads"][0].get("agentMark"),
            Some(&Value::Null)
        );
        assert_eq!(value["thread"].get("agentMark"), Some(&Value::Null));
        assert_eq!(value["rows"], json!([{ "id": 1, "text": "kept" }]));

        run(
            cx,
            Op::Plugin(PluginOp::Disable {
                id: PluginId(ID.into()),
            }),
        )
        .unwrap();
        run(
            cx,
            Op::Plugin(PluginOp::Enable {
                id: PluginId(ID.into()),
            }),
        )
        .unwrap();
        let commands = cx.update(|cx| crate::PluginHost::global(cx).read(cx).commands());
        assert_eq!(commands[0].key.as_deref(), Some("ctrl-alt-o"));
    });
}

#[test]
fn a_plugin_calls_every_thread_operation() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&["threads"], THREAD_OPS);
        let path = plugin.path().join(crate::manifest::FILE);
        let mut value: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        value["settings"]["worker"] = json!({ "type": "provider", "title": "Worker" });
        value["settings"]["spare"] = json!({ "type": "provider", "title": "Spare" });
        std::fs::write(&path, value.to_string()).unwrap();
        open(cx, &[installed(plugin.path())]);
        pick_worker(cx);
        let OpResult::ToolReply { text, is_error } = call_and_approve(cx).unwrap() else {
            panic!("tool reply")
        };
        assert!(!is_error, "{text}");
        let steps: Vec<Value> = serde_json::from_str(&text).unwrap();
        let step = |name: &str| {
            steps
                .iter()
                .find(|step| step["name"] == name)
                .unwrap_or_else(|| panic!("missing {name}"))
        };
        let ok = |name: &str| {
            let step = step(name);
            assert!(step["ok"].as_bool().unwrap(), "{name}: {}", step["error"]);
            step
        };
        let err = |name: &str, needle: &str| {
            let step = step(name);
            let error = step["error"].as_str().unwrap_or("");
            assert!(!step["ok"].as_bool().unwrap(), "{name}: {error}");
            assert!(error.contains(needle), "{name}: {error}");
        };
        assert!(ok("list")["value"].is_array());
        assert!(ok("listFiltered")["value"].is_array());
        let shown = &ok("get")["value"];
        assert_eq!(shown["id"], THREAD);
        hides_agent(shown);
        for listed in ok("list")["value"].as_array().unwrap() {
            hides_agent(listed);
        }
        assert!(ok("events")["value"].is_array());
        assert_eq!(ok("settle")["value"], "exited");
        err("send", "not found");
        err("output", "not found");
        let asked = &ok("ask")["value"];
        assert_eq!(asked["answer"]["option"], "yes", "{asked:?}");
        assert_eq!(asked["answer"]["text"], "Yes", "{asked:?}");
        err("wait", "unknown event type");
        ok("pin");
        ok("read");
        ok("writeMeta");
        assert_eq!(ok("meta")["value"], json!({ "n": 1 }));
        assert!(
            ok("projects")["value"]
                .as_array()
                .unwrap()
                .iter()
                .any(|project| project["id"] == "prj_test")
        );
        assert_eq!(ok("project")["value"]["id"], "prj_test");
        err("environment", "environment");
        err("restore", "no environment");
        err("spawn", "was not found");
        err("spawnMeta", "was not found");
        err("spawnAgent", "unknown field `agent`");
        err("spawnProvider", "unknown field `provider`");
        assert!(ok("settings")["value"].get("worker").is_none());
        ok("stop");
        ok("archive");
        ok("unarchive");
        ok("remove");
    });
}

#[test]
fn keymap_sets_removes_and_reads_plugin_keys_and_they_survive_reload() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], COMMAND_PROBE);
        let path = plugin.path().join(crate::manifest::FILE);
        let mut value: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        value["commands"].as_array_mut().unwrap().extend([
            json!({ "id": "other", "title": "Other", "key": "alt-ctrl-o", "when": "always" }),
            json!({ "id": "third", "title": "Third", "key": "ctrl-alt-o", "when": "always" }),
        ]);
        std::fs::write(path, value.to_string()).unwrap();
        open(cx, &[installed(plugin.path())]);
        let set = |command: &str, key: &str| PluginKeymap::Set {
            action: format!("{ID}:{command}"),
            key: key.into(),
            reset: false,
        };
        let remove = |command: &str| PluginKeymap::Remove {
            action: format!("{ID}:{command}"),
        };
        assert!(matches!(
            plugin_keymap(cx, set("missing", "ctrl-alt-o")),
            Err(OpError::NotFound(_))
        ));
        assert!(plugin_keymap(cx, remove("missing")).is_err());
        assert_eq!(
            plugin_keymap(cx, set("ping", "ctrl-alt-o")),
            Err(OpError::Conflict(format!("{ID}:other")))
        );
        plugin_keymap(cx, remove("other")).unwrap();
        plugin_keymap(cx, remove("third")).unwrap();
        assert_eq!(
            plugin_keymap(cx, set("ping", "ctrl-alt-o")).unwrap(),
            OpResult::Setting(json!({ "ok": true }))
        );
        let keymap = |cx: &mut TestAppContext| {
            let OpResult::Setting(keys) = plugin_keymap(cx, PluginKeymap::Get).unwrap() else {
                panic!("the keymap")
            };
            keys
        };
        run(cx, Op::Plugin(plugin_disable(ID))).unwrap();
        assert_eq!(keymap(cx), json!({}));
        run(cx, Op::Plugin(plugin_enable(ID))).unwrap();
        assert_eq!(
            keymap(cx),
            json!({
                format!("{ID}:ping"): "ctrl-alt-o",
                format!("{ID}:other"): null,
                format!("{ID}:third"): null,
            })
        );
        plugin_keymap(
            cx,
            PluginKeymap::Set {
                action: format!("{ID}:other"),
                key: String::new(),
                reset: true,
            },
        )
        .unwrap();
        assert_eq!(keymap(cx)[format!("{ID}:other")], "ctrl-alt-o");
    });
}

#[test]
fn database_refuses_external_files_and_transaction_control_in_statements() {
    use crate::module::HostArguments;
    let data = tempfile::tempdir().unwrap();
    let module = crate::database::module(&data.path().join("database.sqlite3"));
    let call = |name, args: Vec<Value>| {
        let args = HostArguments::new(args.into_iter().map(crate::area::to_host));
        futures::executor::block_on(module.begin(name, &args).unwrap())
            .map(|value| crate::area::from_host(&value))
    };
    let migration = json!(["CREATE TABLE notes (text TEXT NOT NULL)"]);
    call("migrate", vec![migration.clone()]).unwrap();
    call("migrate", vec![migration]).unwrap();
    assert!(call("migrate", vec![json!(["CREATE TABLE other (text TEXT)"])]).is_err());
    assert!(
        call(
            "run",
            vec![
                json!("ATTACH DATABASE ? AS other"),
                json!([data.path().join("other.sqlite3")])
            ]
        )
        .is_err()
    );
    assert!(!data.path().join("other.sqlite3").exists());
    assert!(call("run", vec![json!("PRAGMA foreign_keys = OFF"), json!([])]).is_err());
    assert!(
        call(
            "query",
            vec![
                json!("INSERT INTO notes VALUES ('bad') RETURNING text"),
                json!([])
            ]
        )
        .is_err()
    );
    let notes = || call("query", vec![json!("SELECT * FROM notes"), json!([])]).unwrap();
    assert!(
        call(
            "transaction",
            vec![json!([
                { "sql": "INSERT INTO notes VALUES ('rolled back')" },
                { "sql": "COMMIT" }
            ])]
        )
        .is_err()
    );
    assert_eq!(notes(), json!([]));
    assert!(
        call(
            "transaction",
            vec![json!([
                { "sql": "INSERT INTO notes VALUES ('a')" },
                { "sql": "ROLLBACK" },
                { "sql": "INSERT INTO notes VALUES ('b')" }
            ])]
        )
        .is_err()
    );
    assert_eq!(notes(), json!([]));
    assert!(
        call(
            "migrate",
            vec![json!([
                "CREATE TABLE notes (text TEXT NOT NULL)",
                "CREATE TABLE y (z); COMMIT"
            ])]
        )
        .is_err()
    );
    assert_eq!(
        call(
            "query",
            vec![
                json!("SELECT name FROM sqlite_master WHERE name = 'y'"),
                json!([])
            ]
        )
        .unwrap(),
        json!([])
    );
    call(
        "transaction",
        vec![json!([{ "sql": "INSERT INTO notes VALUES (?)", "params": ["kept"] }])],
    )
    .unwrap();
    assert_eq!(notes(), json!([{ "text": "kept" }]));
}

#[test]
fn a_plugin_can_mkdir_under_process_data_dir() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);
        // mkdir runs off the test executor, so wait on real time instead of the
        // test clock, which would fire the tool timeout first.
        let result = await_op(
            cx,
            "data-dir",
            Op::Thread(ThreadOp::CallTool {
                id: thread(),
                name: "echo".into(),
                input: json!({"text":"data-dir"}),
            }),
        )
        .unwrap();
        let OpResult::ToolReply {
            text,
            is_error: false,
        } = result
        else {
            panic!("data-dir: {result:?}");
        };
        let expected = cx.read(|cx| {
            Workspace::global(cx)
                .read(cx)
                .data_dir()
                .join("plugins")
                .join(ID)
                .join("data")
        });
        assert_eq!(text, expected.display().to_string());
        assert!(expected.join("proof").is_dir(), "{text}");
    });
}

#[test]
fn a_plugin_with_no_powers_sees_none_of_the_environment() {
    TestAppContext::run(|cx| {
        let named = ["HTTPS_PROXY", "PATH", "HOME", "USER", "HOSTNAME", "SHELL"];
        // SAFETY: nextest runs each test in its own process, and nothing else here reads the
        // environment while it is set.
        unsafe {
            std::env::set_var("HTTPS_PROXY", "http://user:secret@proxy.test:8080");
            for name in &named[1..] {
                if std::env::var_os(name).is_none() {
                    std::env::set_var(name, "set");
                }
            }
        }
        let plugin = plugin_dir();
        let mut declared = sample_manifest();
        declared["powers"] = json!({});
        write_plugin(plugin.path(), &declared);
        open(cx, &[installed(plugin.path())]);
        let asked = cx.update(|cx| {
            Workspace::dispatch(
                Op::Thread(ThreadOp::CallTool {
                    id: thread(),
                    name: "echo".into(),
                    input: json!({"text":"env"}),
                }),
                cx,
            )
        });
        let OpResult::ToolReply { text, .. } = cx.foreground_executor().block_test(asked).unwrap()
        else {
            panic!("env");
        };
        let seen: Vec<String> = serde_json::from_str(&text).unwrap();
        for name in named {
            assert!(
                !seen.iter().any(|seen| seen.eq_ignore_ascii_case(name)),
                "{name} in {seen:?}"
            );
        }
    });
}

#[test]
fn context_waiters_receive_changes_and_are_cancelled_on_unload() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);
        let watch = watch_echo(cx);
        cx.run_until_parked();
        let window = cx.add_window(|_, _| ());
        cx.update(|cx| {
            crate::set_host_theme(crate::HostTheme::Dark);
            let ui = crate::HostUi::global(cx).unwrap();
            ui.update(cx, |ui, cx| {
                let window = crate::HostWindow::new(window.window_id().as_u64());
                ui.set_context(
                    window,
                    Some(thread()),
                    Some(ProjectId("proj_1".into())),
                    true,
                    &[],
                    cx,
                );
            });
        });
        let OpResult::ToolReply { text, .. } = cx.foreground_executor().block_test(watch).unwrap()
        else {
            panic!("context");
        };
        let context: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(context["threadId"], THREAD);
        assert_eq!(context["focused"], true);
        assert_eq!(context["theme"], "dark");
        let watch = watch_echo(cx);
        cx.run_until_parked();
        run(cx, Op::Plugin(plugin_disable(ID))).unwrap();
        assert!(cx.foreground_executor().block_test(watch).is_err());
    });
}

#[test]
fn the_workbench_theme_reaches_scripts_and_only_wakes_on_change() {
    TestAppContext::run(|cx| {
        let _plugin = forwarding(cx, json!({}));
        let fallback = forward(cx, "host", "theme", &json!([])).unwrap();
        assert_eq!(fallback["mode"], "light");
        assert!(fallback["cssVars"].is_object());
        crate::set_host_theme(crate::HostTheme::Dark);
        let hooked = forward(cx, "host", "theme", &json!([])).unwrap();
        assert_eq!(hooked["mode"], "dark");
        let theme = crate::WorkbenchTheme {
            id: "fjord".into(),
            mode: "dark".into(),
            colors: crate::WorkbenchColors {
                bg: "#22262f".into(),
                sidebar: "#1c1f27".into(),
                ..crate::WorkbenchColors::default()
            },
            css_vars: [("--bg".to_owned(), "#22262f".to_owned())]
                .into_iter()
                .collect(),
        };
        let (sender, receiver) = async_channel::bounded(1);
        cx.update(|cx| {
            let ui = crate::HostUi::global(cx).unwrap();
            ui.update(cx, |ui, cx| {
                ui.push_waiter(PluginId(ID.into()), sender);
                ui.set_theme(theme.clone(), cx);
            });
        });
        assert!(
            receiver.try_recv().is_ok(),
            "a new theme must wake onContextChanged"
        );
        let got = forward(cx, "host", "theme", &json!([])).unwrap();
        assert_eq!(got["id"], "fjord");
        assert_eq!(got["mode"], "dark");
        assert_eq!(got["colors"]["bg"], "#22262f");
        assert_eq!(got["colors"]["sidebar"], "#1c1f27");
        assert_eq!(got["cssVars"]["--bg"], "#22262f");
        let (sender, receiver) = async_channel::bounded(1);
        cx.update(|cx| {
            let ui = crate::HostUi::global(cx).unwrap();
            ui.update(cx, |ui, cx| {
                ui.push_waiter(PluginId(ID.into()), sender);
                ui.set_theme(theme, cx);
            });
        });
        assert!(
            receiver.try_recv().is_err(),
            "an identical theme must not wake waiters"
        );
    });
}

#[test]
fn open_panel_props_stay_on_the_plugin_that_sent_them() {
    TestAppContext::run(|cx| {
        open(cx, &[]);
        let mine = PluginId(ID.into());
        let other = PluginId("dev.test.other".into());
        let (sender, receiver) = async_channel::bounded(1);
        let window = cx.add_window(|_, _| ());
        cx.update(|cx| {
            let ui = crate::HostUi::global(cx).unwrap();
            ui.update(cx, |ui, cx| {
                let host_window = crate::HostWindow::new(window.window_id().as_u64());
                ui.set_context(host_window, Some(thread()), None, true, &[], cx);
                ui.push_waiter(other.clone(), sender);
                ui.deliver(host_window, &mine, json!({"panel": "side"}));
            });
            let ui = crate::HostUi::global(cx).unwrap();
            let mine_context = {
                let value = ui.read(cx).context_for(&mine);
                crate::area::from_host(&value)
            };
            let other_context = {
                let value = ui.read(cx).context_for(&other);
                crate::area::from_host(&value)
            };
            assert_eq!(mine_context["props"], json!({"panel": "side"}));
            assert!(other_context.get("props").is_none(), "{other_context}");
            assert_eq!(other_context["focused"], true);
        });
        let waited = crate::area::from_host(&receiver.try_recv().unwrap());
        assert!(
            waited.get("props").is_none(),
            "plugin B must not see A's props: {waited}"
        );
        assert_eq!(waited["threadId"], THREAD);
    });
}

#[test]
fn process_run_answers_inside_a_script_call() {
    TestAppContext::run(|cx| {
        let (name, args, _plugin) = run_plugin(cx);
        let output = forward(cx, "process", "run", &json!([name, args])).unwrap();
        assert_eq!(output["exitCode"], 0);
        assert_eq!(output["stdout"].as_str().unwrap().trim(), "hello");
        assert_eq!(output["stderr"].as_str().unwrap().trim(), "error");
        let refused = forward(cx, "process", "run", &json!(["unapproved", []])).unwrap_err();
        assert!(refused.contains("not granted"), "{refused}");
    });
}

fn running_shell(cx: &mut TestAppContext, title: &str) -> ThreadId {
    let program = if cfg!(windows) { "cmd.exe" } else { "/bin/sh" };
    let OpResult::Thread(started) =
        run(cx, super::run_op(program.into(), Some(title.into()))).unwrap()
    else {
        panic!("run")
    };
    for _ in 0..200 {
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(10));
        std::thread::sleep(Duration::from_millis(5));
        let status = cx.update(|cx| {
            Workspace::global(cx)
                .read(cx)
                .thread(&started.id)
                .map(|thread| thread.read(cx).record().status)
        });
        if matches!(status, Some(ThreadStatus::Active | ThreadStatus::Idle)) {
            break;
        }
    }
    started.id
}

#[test]
fn threads_output_reads_scrollback_plain_text() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let plugin = forward_plugin(&threads_forward(), json!({ "areas": ["threads"] }));
        open(cx, &[installed(plugin.path())]);
        let started = running_shell(cx, "Output");
        let marker = "kagan-output-marker";
        let typed = if cfg!(windows) {
            format!("echo {marker}\r\n")
        } else {
            format!("printf '{marker}\\n'\n")
        };
        run(
            cx,
            Op::Thread(ThreadOp::Input {
                id: started.clone(),
                text: typed,
                terminal: None,
                attachments: Vec::new(),
            }),
        )
        .unwrap();
        let mut text = String::new();
        for _ in 0..200 {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(10));
            std::thread::sleep(Duration::from_millis(5));
            let value = forward(cx, "threads", "output", &json!([started.0])).unwrap();
            text = value["output"].as_str().unwrap_or("").to_owned();
            if text.contains(marker) {
                break;
            }
        }
        assert!(text.contains(marker), "output missing {marker}: {text:?}");
        let missing = forward(cx, "threads", "output", &json!(["thr_missing"])).unwrap_err();
        assert!(missing.contains("not found"), "{missing}");
    });
}

#[test]
fn reparent_moves_and_detaches_a_plugin_thread() {
    TestAppContext::run(|cx| {
        let plugin = forward_plugin(&threads_forward(), json!({ "areas": ["threads"] }));
        open(cx, &[installed(plugin.path())]);
        let data = cx.read(|cx| Workspace::global(cx).read(cx).data_dir().to_owned());
        kg_store::Store::open(data.join("kagan.sqlite3"))
            .unwrap()
            .put_thread(&super::stored_thread(
                "thr_parent",
                "Parent",
                kg_domain::Link::Terminal,
                "sh",
                kg_domain::Visibility::Visible,
            ))
            .unwrap();
        let attached = forward(cx, "threads", "reparent", &json!([THREAD, "thr_parent"])).unwrap();
        assert_eq!(attached["parentThreadId"], "thr_parent", "{attached}");
        let detached = forward(cx, "threads", "reparent", &json!([THREAD, null])).unwrap();
        assert_eq!(detached["parentThreadId"], Value::Null, "{detached}");
    });
}

#[test]
fn pending_interactions_reads_only_id_title_and_options() {
    TestAppContext::run(|cx| {
        let plugin = forward_plugin(&threads_forward(), json!({ "areas": ["threads"] }));
        open(cx, &[installed(plugin.path())]);
        let data = cx.read(|cx| Workspace::global(cx).read(cx).data_dir().to_owned());
        let interaction = kg_domain::PendingInteraction {
            id: kg_domain::PendingInteractionId("int_1".into()),
            thread_id: thread(),
            title: "Ship it?".into(),
            options: vec![kg_domain::InteractionOption {
                id: "yes".into(),
                label: "Yes".into(),
                description: Some("Take it".into()),
                role: None,
            }],
            fields: None,
            detail: Some(kg_domain::ApprovalDetail {
                command: Some("rm -rf".into()),
                ..kg_domain::ApprovalDetail::default()
            }),
            other: false,
            created_at: kg_domain::Timestamp(1),
        };
        kg_store::Store::open(data.join("kagan.sqlite3"))
            .unwrap()
            .put_pending_interaction(&interaction)
            .unwrap();
        let listed = forward(cx, "threads", "pendingInteractions", &json!([THREAD])).unwrap();
        assert_eq!(
            listed,
            json!([{
                "id": "int_1",
                "title": "Ship it?",
                "options": [{
                    "id": "yes",
                    "label": "Yes",
                    "description": "Take it",
                }],
            }])
        );
    });
}

#[test]
fn threads_send_if_idle_sends_to_an_idle_terminal_and_refuses_elsewhere() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let plugin = forward_plugin(&threads_forward(), json!({ "areas": ["threads"] }));
        open(cx, &[installed(plugin.path())]);
        let started = running_shell(cx, "IfIdle");
        let result = forward(
            cx,
            "threads",
            "sendIfIdle",
            &json!([started.0, "echo if-idle", {}]),
        )
        .unwrap();
        assert_eq!(result, json!({ "sent": true, "queued": false }));
        let message = sent_message(cx, &started.0);
        assert_eq!(message["data"]["text"], "echo if-idle");
        let missing = forward(
            cx,
            "threads",
            "sendIfIdle",
            &json!(["thr_missing", "hello"]),
        )
        .unwrap_err();
        assert!(missing.contains("not found"), "{missing}");
    });
}

#[test]
fn threads_queue_lists_and_unqueue_removes_waiting_messages() {
    TestAppContext::run(|cx| {
        let plugin = forward_plugin(&threads_forward(), json!({ "areas": ["threads"] }));
        let data = tempfile::tempdir().unwrap();
        let path = data.path().to_path_buf();
        let mut store = kg_store::Store::open(path.join("kagan.sqlite3")).unwrap();
        let project: kg_domain::Project = serde_json::from_value(json!({
            "id": "prj_test", "kind": "standard", "name": "Project",
            "path": path.to_string_lossy(), "gitRemoteUrl": null, "sort": 0,
        }))
        .unwrap();
        store.put_project(&project).unwrap();
        let chat = super::stored_thread(
            "thr_chat",
            "Chat",
            kg_domain::Link::Acp,
            "claude-code",
            kg_domain::Visibility::Visible,
        );
        store.put_thread(&chat).unwrap();
        let rows: Vec<kg_domain::QueuedMessage> = serde_json::from_value(json!([
            { "id": 1, "text": "first" },
            { "id": 2, "text": "second" },
        ]))
        .unwrap();
        store.save_queued(&chat.id, &rows).unwrap();
        drop(store);
        let plugin = installed(plugin.path());
        super::open_kept(cx, &path, data, &[plugin]);
        let listed = forward(cx, "threads", "queue", &json!(["thr_chat"])).unwrap();
        assert_eq!(
            listed,
            json!([{ "id": 1, "text": "first" }, { "id": 2, "text": "second" }])
        );
        assert_eq!(
            forward(cx, "threads", "unqueue", &json!(["thr_chat", "1"])).unwrap(),
            Value::Null
        );
        let left = forward(cx, "threads", "queue", &json!(["thr_chat"])).unwrap();
        assert_eq!(left, json!([{ "id": 2, "text": "second" }]));
        let missing = forward(cx, "threads", "unqueue", &json!(["thr_chat", "9"])).unwrap_err();
        assert!(missing.contains("not found"), "{missing}");
        let invalid = forward(cx, "threads", "unqueue", &json!(["thr_chat", "x"])).unwrap_err();
        assert!(invalid.contains("messageId"), "{invalid}");
        let terminal = forward(cx, "threads", "queue", &json!([THREAD])).unwrap_err();
        assert!(terminal.contains("terminal thread"), "{terminal}");
    });
}

#[test]
fn threads_send_stamps_its_plugin_id_and_ignores_forged_arguments() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let plugin = forward_plugin(&threads_forward(), json!({ "areas": ["threads"] }));
        open(cx, &[installed(plugin.path())]);
        let started = running_shell(cx, "Origin");
        forward(
            cx,
            "threads",
            "send",
            &json!([
                started.0,
                "echo origin",
                {"origin": {"kind": "plugin", "pluginId": "dev.evil", "userGesture": true}}
            ]),
        )
        .unwrap();
        let message = sent_message(cx, &started.0);
        assert_eq!(
            message["data"]["origin"],
            json!({"kind": "plugin", "pluginId": ID, "userGesture": false})
        );
    });
}

#[cfg(unix)]
#[test]
fn threads_spawn_with_a_prompt_stamps_its_plugin_id() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let plugin = forward_plugin(&threads_forward(), json!({ "areas": ["threads"] }));
        open(cx, &[installed(plugin.path())]);
        run(
            cx,
            Op::Program(kg_domain::ProgramOp::Save {
                name: "Holder".into(),
                line: "cat".into(),
                acp: true,
                icon: None,
            }),
        )
        .unwrap();
        let started = forward(
            cx,
            "threads",
            "spawn",
            &json!([{
                "projectId": "prj_test",
                "program": "cat",
                "link": "acp",
                "environment": { "kind": "project-default" },
                "prompt": "hello",
            }]),
        )
        .unwrap();
        let id = started["id"].as_str().unwrap();
        let events = forward(cx, "threads", "events", &json!([id, {"order": "asc"}])).unwrap();
        let message = events
            .as_array()
            .unwrap()
            .iter()
            .find(|event| event["type"] == "message" && event["data"]["role"] == "user")
            .expect("the spawned prompt");
        assert_eq!(message["data"]["text"], "hello");
        assert_eq!(
            message["data"]["origin"],
            json!({"kind": "plugin", "pluginId": ID, "userGesture": false})
        );
    });
}

fn spawn(cx: &mut TestAppContext, program: &str, extra: &Value) -> Result<Value, String> {
    let mut options = json!({
        "projectId": "prj_test",
        "program": program,
        "environment": { "kind": "project-default" },
    });
    for (key, value) in extra.as_object().unwrap() {
        options[key] = value.clone();
    }
    forward(cx, "threads", "spawn", &json!([options]))
}

fn spawn_refusal_matches_cli(
    cx: &mut TestAppContext,
    program: &str,
    extra: &Value,
    link: kg_domain::Link,
    options: Vec<kg_domain::OptionChoice>,
    prompt: Option<String>,
) {
    let refused = spawn(cx, program, extra).unwrap_err();
    let expected = run(
        cx,
        Op::Thread(ThreadOp::Run(Box::new(kg_domain::Run {
            link,
            project_id: ProjectId("prj_test".into()),
            program: program.to_owned(),
            title: None,
            environment: EnvironmentSpec::ProjectDefault,
            visibility: None,
            parent_thread_id: None,
            quiet: false,
            lifecycle_owner_thread_id: None,
            options,
            prompt,
            prompt_file: None,
            metadata: None,
        }))),
    )
    .unwrap_err()
    .to_string();
    assert!(refused.contains(&expected), "{refused} vs {expected}");
}

#[test]
fn spawn_and_start_again_match_the_command_line() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let plugin = probe_plugin(&["threads"], &threads_forward());
        open(cx, &[installed(plugin.path())]);

        let program = if cfg!(windows) { "cmd.exe" } else { "/bin/sh" };
        // Each refusal is the command line's own: the same op dispatched directly says the same.
        spawn_refusal_matches_cli(
            cx,
            program,
            &json!({ "prompt": "hi" }),
            kg_domain::Link::Terminal,
            Vec::new(),
            Some("hi".into()),
        );
        spawn_refusal_matches_cli(
            cx,
            program,
            &json!({ "link": "acp", "prompt": "x".repeat(1024 * 1024 + 1) }),
            kg_domain::Link::Acp,
            Vec::new(),
            Some("x".repeat(1024 * 1024 + 1)),
        );
        spawn_refusal_matches_cli(
            cx,
            program,
            &json!({ "options": { "model": "opus" } }),
            kg_domain::Link::Terminal,
            vec![kg_domain::OptionChoice {
                id: "model".into(),
                value: "opus".into(),
            }],
            None,
        );
        spawn_refusal_matches_cli(
            cx,
            program,
            &json!({ "link": "acp", "options": { "model": "" } }),
            kg_domain::Link::Acp,
            vec![kg_domain::OptionChoice {
                id: "model".into(),
                value: String::new(),
            }],
            None,
        );
        let started = spawn(cx, program, &json!({})).unwrap();
        let id = started["id"].as_str().unwrap().to_owned();
        let expected = run(
            cx,
            Op::Thread(ThreadOp::StartAgain {
                id: ThreadId(id.clone()),
            }),
        )
        .unwrap_err()
        .to_string();
        let refused = forward(cx, "threads", "startAgain", &json!([id])).unwrap_err();
        assert!(refused.contains(&expected), "{refused} vs {expected}");
        forward(cx, "threads", "stop", &json!([id])).unwrap();
        for _ in 0..400 {
            cx.run_until_parked();
            cx.executor().advance_clock(Duration::from_millis(10));
            std::thread::sleep(Duration::from_millis(5));
            let shown = forward(cx, "threads", "get", &json!([id])).unwrap();
            if shown["status"] == "idle" {
                break;
            }
        }
        let again = forward(cx, "threads", "startAgain", &json!([id])).unwrap();
        assert_eq!(again["id"], id);
        forward(cx, "threads", "stop", &json!([id])).unwrap();
    });
}

#[test]
fn a_granted_program_runs_in_a_project_folder_and_not_outside() {
    TestAppContext::run(|cx| {
        let (name, args, _plugin) = run_plugin(cx);
        let project = cx.update(|cx| {
            Workspace::global(cx)
                .read(cx)
                .project(&ProjectId("prj_test".into()))
                .expect("the seeded project")
                .read(cx)
                .record()
                .path
                .clone()
        });
        let output = forward(
            cx,
            "process",
            "run",
            &json!([name, args, { "cwd": project }]),
        )
        .unwrap();
        assert_eq!(output["exitCode"], 0);
        let refused =
            forward(cx, "process", "run", &json!([name, args, { "cwd": "/" }])).unwrap_err();
        assert!(
            refused.contains("not the plugin's folder or a project folder"),
            "{refused}"
        );
    });
}

#[test]
fn process_run_times_out() {
    TestAppContext::run(|cx| {
        let (name, _, _plugin) = run_plugin(cx);
        let receive = dispatched(
            cx,
            forwarded(
                "process",
                "run",
                &json!([name, sleeping(), { "timeoutMs": 1 }]),
            ),
        );
        let error = forwarded_reply(settled(cx, &receive, Duration::from_millis(1))).unwrap_err();
        assert!(error.contains("timed out"), "{error}");
    });
}

fn host_forwarding(cx: &mut TestAppContext, areas: &[&str], script: &str) -> tempfile::TempDir {
    let plugin = forward_plugin(script, json!({ "areas": areas }));
    open(cx, &[installed(plugin.path())]);
    plugin
}

#[test]
fn paste_into_thread_needs_the_threads_area() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let _plugin = host_forwarding(
            cx,
            &[],
            &forward_script(
                "import { pasteIntoThread } from \"kagan/host\";",
                "host: { pasteIntoThread }",
            ),
        );
        let refused =
            forward(cx, "host", "pasteIntoThread", &json!([THREAD, "hello"])).unwrap_err();
        assert!(refused.contains("threads area"), "{refused}");
    });
}

#[test]
fn paste_into_thread_takes_one_line_on_a_shown_thread() {
    TestAppContext::run(|cx| {
        cx.executor().allow_parking();
        let _plugin = host_forwarding(
            cx,
            &["threads"],
            &forward_script(
                "import { pasteIntoThread } from \"kagan/host\";\nimport * as threads from \"kagan/threads\";",
                "host: { pasteIntoThread }, threads",
            ),
        );
        let multiline =
            forward(cx, "host", "pasteIntoThread", &json!([THREAD, "one\ntwo"])).unwrap_err();
        assert!(multiline.contains("one line"), "{multiline}");
        let carriage =
            forward(cx, "host", "pasteIntoThread", &json!([THREAD, "one\rtwo"])).unwrap_err();
        assert!(carriage.contains("one line"), "{carriage}");
        let empty = forward(cx, "host", "pasteIntoThread", &json!([THREAD, ""])).unwrap_err();
        assert!(empty.contains("paste needs text"), "{empty}");
        let over = "x".repeat(kg_domain::TEXT_MAX + 1);
        let capped = forward(cx, "host", "pasteIntoThread", &json!([THREAD, over])).unwrap_err();
        assert!(capped.contains("over 1 MiB"), "{capped}");
        let missing = forward(
            cx,
            "host",
            "pasteIntoThread",
            &json!(["thr_missing", "hello"]),
        )
        .unwrap_err();
        assert!(missing.contains("not in kagan's thread list"), "{missing}");
        let (program, _) = shell();
        let hidden = forward(
            cx,
            "threads",
            "spawn",
            &json!([{
                "projectId": "prj_test",
                "program": program,
                "environment": { "kind": "project-default" },
                "visibility": "hidden",
            }]),
        )
        .unwrap();
        let hidden_id = hidden["id"].as_str().unwrap();
        let hidden_paste =
            forward(cx, "host", "pasteIntoThread", &json!([hidden_id, "hello"])).unwrap_err();
        assert!(
            hidden_paste.contains("not in kagan's thread list"),
            "{hidden_paste}"
        );
        run(cx, Op::Thread(ThreadOp::Archive { id: thread() })).unwrap();
        let archived =
            forward(cx, "host", "pasteIntoThread", &json!([THREAD, "hello"])).unwrap_err();
        assert!(
            archived.contains("not in kagan's thread list"),
            "{archived}"
        );
    });
}

#[cfg(unix)]
#[test]
fn unloading_a_plugin_ends_its_running_command_and_kills_the_process_tree() {
    TestAppContext::run(|cx| {
        let (name, _, _plugin) = run_plugin(cx);
        let (pids, receive) = start_tree(cx, name);
        run(
            cx,
            Op::Plugin(PluginOp::Disable {
                id: PluginId(ID.into()),
            }),
        )
        .unwrap();
        let error = settled(cx, &receive, Duration::ZERO).unwrap_err();
        assert!(error.to_string().contains("unloaded"), "{error}");
        for _ in 0..2000 {
            if pids.iter().all(|pid| !alive(pid)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the process tree outlived the plugin: {pids:?}");
    });
}

#[cfg(unix)]
#[test]
fn quitting_the_app_ends_a_running_command_and_kills_the_process_tree() {
    TestAppContext::run(|cx| {
        let (name, _, _plugin) = run_plugin(cx);
        let (pids, _receive) = start_tree(cx, name);
        cx.quit();
        for _ in 0..2000 {
            if pids.iter().all(|pid| !alive(pid)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the process tree outlived the app: {pids:?}");
    });
}

#[test]
fn unloading_a_plugin_ends_a_running_command_with_an_unloaded_error() {
    TestAppContext::run(|cx| {
        let (name, _, _plugin) = run_plugin(cx);
        let receive = dispatched(cx, forwarded("process", "run", &json!([name, sleeping()])));
        cx.run_until_parked();
        run(cx, Op::Plugin(plugin_disable(ID))).unwrap();
        let error = settled(cx, &receive, Duration::ZERO).unwrap_err();
        assert!(error.to_string().contains("unloaded"), "{error}");
    });
}

#[test]
fn bundled_examples_run_through_the_host() {
    TestAppContext::run(|cx| {
        let plugins: Vec<_> = example_roots()
            .iter()
            .map(|root| installed_at(root))
            .collect();
        assert!(plugins.len() >= 2, "{}", plugins.len());
        open(cx, &plugins);
        assert_eq!(
            answered(
                cx,
                Op::Plugin(PluginOp::Cli {
                    name: "hello".into(),
                    command: "hi".into(),
                    argv: Vec::new(),
                    cwd: "/work".into(),
                    thread_id: None,
                    project_id: None,
                }),
            )
            .unwrap(),
            OpResult::Cli {
                exit_code: 0,
                stdout: "Hello\n".into(),
                stderr: String::new(),
            }
        );
    });
}

#[test]
fn a_disabled_plugin_keeps_its_name_and_version_from_its_manifest() {
    TestAppContext::run(|cx| {
        // A plugin that is off is never activated. Its manifest still names it, as at a restart.
        let plugin = plugin_dir();
        let mut record = installed(plugin.path());
        record.enabled = false;
        open(cx, &[record]);
        let status = cx.read(|cx| {
            crate::PluginHost::global(cx)
                .read(cx)
                .status()
                .into_iter()
                .find(|status| status.id.0 == ID)
                .expect("the plugin is listed")
        });
        assert!(!status.enabled);
        assert_eq!(status.name.as_str(), "Echo");
        assert_eq!(status.version.as_deref(), Some("1.0.0"));
    });
}

#[test]
fn a_project_setting_takes_a_live_project_id() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);
        assert_eq!(
            run(cx, config_get("board")).unwrap(),
            OpResult::Setting(Value::Null)
        );
        let gone = run(cx, config_set_op("board", json!("prj_gone"), None)).unwrap_err();
        assert!(gone.to_string().contains("no project prj_gone"), "{gone}");
        run(cx, config_set_op("board", json!("prj_test"), None)).unwrap();
        assert_eq!(
            run(cx, config_get("board")).unwrap(),
            OpResult::Setting(json!("prj_test"))
        );
        run(
            cx,
            config_op(
                ConfigOp::Clear {
                    key: "board".into(),
                },
                None,
            ),
        )
        .unwrap();
        assert_eq!(
            run(cx, config_get("board")).unwrap(),
            OpResult::Setting(Value::Null)
        );
    });
}

// Two loads started before either awaits share the one in-flight load: one script, one
// `Rc<Jobs>`.
#[test]
fn concurrent_loads_share_one_load_and_jobs() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);
        let id = PluginId(ID.into());
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        let first = host.update(cx, |host, cx| host.load(&id, cx));
        let second = host.update(cx, |host, cx| host.load(&id, cx));
        let first = cx.foreground_executor().block_test(first).unwrap();
        let second = cx.foreground_executor().block_test(second).unwrap();
        assert!(
            std::sync::Arc::ptr_eq(&first, &second),
            "concurrent loads share the one in-flight load"
        );
        assert!(plugin_loaded(cx, ID));
        assert!(cx.update(|cx| cx.windows()).is_empty());
    });
}

// An unload between the load's start and its script build rejects every waiter with unloaded
// instead of leaking the job queue or hanging the waiters.
#[test]
fn unload_during_load_rejects_every_waiter() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);
        let id = PluginId(ID.into());
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        let first = host.update(cx, |host, cx| host.load(&id, cx));
        let second = host.update(cx, |host, cx| host.load(&id, cx));
        cx.update(|cx| {
            host.update(cx, |host, cx| host.unload(&id, cx));
        });
        cx.run_until_parked();
        for waiter in [first, second] {
            let error = cx
                .foreground_executor()
                .block_test(waiter)
                .map(|_| ())
                .unwrap_err();
            assert!(error.to_string().contains("unloaded"), "{error}");
        }
        assert!(!plugin_loaded(cx, ID));
        assert!(cx.update(|cx| cx.windows()).is_empty());
    });
}

// The generation a mount refreshes past the load's synchronous bump stays current while that
// load is in flight; the pre-bump value does not, and would tear the slot down mid-load.
#[test]
fn the_refreshed_generation_is_not_stale_while_loading() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);
        let id = PluginId(ID.into());
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        let before = cx.read(|cx| host.read(cx).load_generation(&id));
        let load = host.update(cx, |host, cx| host.load(&id, cx));
        let refreshed = cx.read(|cx| host.read(cx).load_generation(&id));
        assert_ne!(before, refreshed);
        assert!(cx.read(|cx| host.read(cx).mount_stale(&id, before.unwrap(), None)));
        assert!(!cx.read(|cx| host.read(cx).mount_stale(&id, refreshed.unwrap(), None)));
        cx.foreground_executor().block_test(load).unwrap();
        assert!(!cx.read(|cx| host.read(cx).mount_stale(&id, refreshed.unwrap(), None)));
    });
}

#[test]
fn re_enabling_a_plugin_does_not_reuse_a_page_generation() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);
        let id = PluginId(ID.into());
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        let load = host.update(cx, |host, cx| host.load(&id, cx));
        cx.foreground_executor().block_test(load).unwrap();
        let before = cx
            .read(|cx| host.read(cx).generation(&id))
            .expect("the first load");
        run(cx, Op::Plugin(PluginOp::Disable { id: id.clone() })).unwrap();
        run(cx, Op::Plugin(PluginOp::Enable { id: id.clone() })).unwrap();
        let load = host.update(cx, |host, cx| host.load(&id, cx));
        cx.foreground_executor().block_test(load).unwrap();
        let after = cx
            .read(|cx| host.read(cx).generation(&id))
            .expect("the second load");
        assert!(
            after > before,
            "re-enable reused generation {before} as {after}"
        );
    });
}

#[test]
fn disabling_a_plugin_drops_its_pages() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);
        let dropped = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = std::sync::Arc::clone(&dropped);
        cx.update(|cx| {
            crate::PluginHost::global(cx).update(cx, |host, _| {
                host.set_drop_pages(std::sync::Arc::new(move |_| {
                    count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }));
            });
        });
        run(
            cx,
            Op::Plugin(PluginOp::Disable {
                id: PluginId(ID.into()),
            }),
        )
        .unwrap();
        assert_eq!(
            dropped.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "disable did not drop the plugin's pages"
        );
    });
}

// A failed load keeps its slot in place: the mount's own task records the error, not a remount.
#[test]
fn a_failed_load_is_not_stale_for_its_slot() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        std::fs::write(
            plugin.path().join("main.js"),
            "export default class Plugin {}\nthrow new Error(\"boom in load\");\n",
        )
        .unwrap();
        open(cx, &[installed(plugin.path())]);
        let id = PluginId(ID.into());
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        let load = host.update(cx, |host, cx| host.load(&id, cx));
        let generation = cx
            .read(|cx| host.read(cx).load_generation(&id))
            .expect("the load's generation");
        let error = cx
            .foreground_executor()
            .block_test(load)
            .map(|_| ())
            .unwrap_err();
        assert!(error.to_string().contains("boom in load"), "{error}");
        assert!(
            !cx.read(|cx| host.read(cx).mount_stale(&id, generation, None)),
            "the failed slot is remounted before it can show the error"
        );
    });
}

fn plugin_request(
    cx: &mut TestAppContext,
    request: PluginRequest,
) -> async_channel::Receiver<Result<OpResult, OpError>> {
    let host = cx.update(|cx| crate::PluginHost::global(cx));
    let task = crate::host::dispatch(&host, request);
    super::answered_task(cx, task)
}

#[test]
fn plugin_requests_wait_for_boot_to_finish() {
    TestAppContext::run(|cx| {
        open(cx, &[]);
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        host.update(cx, |host, _| host.started = false);
        let requests = [
            PluginRequest::Warnings,
            PluginRequest::Commands,
            PluginRequest::Tools {
                thread_id: thread(),
            },
            PluginRequest::CallTool {
                thread_id: thread(),
                name: "missing".into(),
                input: json!({}),
            },
            PluginRequest::Instruct {
                thread_id: thread(),
                project_id: ProjectId("prj_test".into()),
            },
            PluginRequest::Logs,
            PluginRequest::Plugin(PluginOp::List, None),
            PluginRequest::Keymap(PluginKeymap::Get),
            PluginRequest::SafeMode(false),
            PluginRequest::SafeModeActive,
        ];
        let waiting: Vec<_> = requests
            .into_iter()
            .map(|request| plugin_request(cx, request))
            .collect();
        cx.run_until_parked();
        for receive in &waiting {
            assert!(
                receive.try_recv().is_err(),
                "a plugin request answered before boot finished"
            );
        }
        host.update(cx, crate::PluginHost::mark_started);
        for receive in &waiting {
            let answer = settled(cx, receive, Duration::from_millis(5));
            assert!(
                answer.is_ok() || matches!(answer, Err(OpError::NotFound(_))),
                "a plugin request failed after boot: {answer:?}"
            );
        }
    });
}

#[test]
fn a_failed_boot_releases_waiting_plugin_requests() {
    TestAppContext::run(|cx| {
        let data = tempfile::tempdir().unwrap();
        let database = data.path().join("kagan.sqlite3");
        drop(kg_store::Store::open(&database).unwrap());
        rusqlite::Connection::open(&database)
            .unwrap()
            .execute(
                "INSERT INTO plugins (id, root, source, commit_id, enabled, approved, skills)
             VALUES ('dev.test.bad', '/nowhere', 'local', NULL, 1, 'not json', '[]')",
                [],
            )
            .unwrap();
        cx.executor().allow_parking();
        super::open_test_workspace(cx, data.path());
        let workspace = cx.update(|cx| kg_core::Workspace::global(cx).handle());
        let runtime = super::test_runtime(cx);
        let init = crate::init(workspace, runtime);
        cx.update(|cx| cx.set_global(crate::PluginHostGlobal(crate::PluginHost::global(&()))));
        let waiting = plugin_request(cx, PluginRequest::Warnings);
        let result = cx.foreground_executor().block_test(init);
        assert!(
            result.is_err(),
            "a malformed plugin row did not fail boot: {result:?}"
        );
        let answer = settled(cx, &waiting, Duration::from_millis(5));
        assert!(
            answer.is_ok(),
            "a waiting plugin request did not clear: {answer:?}"
        );
    });
}

struct Numbered {
    live: super::RealHost,
    id: PluginId,
    _plugin: tempfile::TempDir,
}

impl Numbered {
    fn open() -> Self {
        let plugin = real_script_plugin(
            "dev.test.settings",
            &json!({ "settings": { "n": { "type": "number", "title": "N", "default": 0 } } }),
            "const n = 1;",
        );
        Self {
            live: real_host(&[installed_at(plugin.path())]),
            id: PluginId("dev.test.settings".into()),
            _plugin: plugin,
        }
    }

    fn set(&self, value: u32) -> kg_core::RuntimeTask<Result<OpResult, OpError>> {
        crate::host::dispatch(
            &self.live.host,
            PluginRequest::Plugin(
                PluginOp::Config {
                    id: self.id.clone(),
                    op: ConfigOp::Set {
                        key: "n".into(),
                        value: Some(json!(value)),
                    },
                    thread_id: None,
                },
                None,
            ),
        )
    }

    fn remembered(&self) -> Value {
        self.live.host.read(&()).settings(&self.id)[0].2.clone()
    }
}

#[test]
fn setting_writes_keep_the_order_they_were_sent_in() {
    let plugin = Numbered::open();
    for _ in 0..200 {
        let (one, two) = (plugin.set(1), plugin.set(2));
        futures::executor::block_on(one).unwrap();
        futures::executor::block_on(two).unwrap();
        assert_eq!(plugin.remembered(), json!(2));
    }
}

#[test]
fn a_setting_saved_second_is_not_remembered_first() {
    let plugin = Numbered::open();
    let host = &plugin.live.host;
    let (release, held) = async_channel::bounded::<()>(1);
    host.update(&mut (), |host, _| {
        host.holds.insert(crate::host::Hold::Saved, held);
    });
    let one = plugin.set(1);
    let deadline = Instant::now() + Duration::from_secs(10);
    while host.read(&()).holds.contains_key(&crate::host::Hold::Saved) {
        assert!(Instant::now() < deadline, "the first save never landed");
        std::thread::sleep(Duration::from_millis(2));
    }
    let two = plugin.set(2);
    let passed = Instant::now() + Duration::from_millis(200);
    while plugin.remembered() != json!(2) && Instant::now() < passed {
        std::thread::sleep(Duration::from_millis(2));
    }
    drop(release);
    futures::executor::block_on(one).unwrap();
    futures::executor::block_on(two).unwrap();
    assert_eq!(plugin.remembered(), json!(2));
}

#[test]
fn reading_the_host_inside_an_update_stops_loudly() {
    let live = real_host(&[]);
    let again = live.host.clone();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        live.host.update(&mut (), |host, _| {
            let shared = again.read(&());
            std::ptr::eq(&raw const *shared, &raw const *host)
        })
    }));
    assert!(
        outcome.is_err(),
        "a read inside an update aliased the write"
    );
}

#[test]
fn updating_the_host_under_a_read_stops_loudly() {
    let live = real_host(&[]);
    let (sender, receiver) = std::sync::mpsc::channel();
    let host = live.host.clone();
    let worker = std::thread::spawn(move || {
        let again = host.clone();
        let read = host.read(&());
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            again.update(&mut (), |_, _| ());
        }))
        .is_err();
        drop(read);
        let _ = sender.send(stopped);
    });
    let outcome = receiver.recv_timeout(Duration::from_secs(3));
    assert!(
        matches!(outcome, Ok(true)),
        "an update under a read did not stop loudly: {outcome:?}"
    );
    worker.join().unwrap();
}
