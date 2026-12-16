use std::time::Duration;

use gpui_kit::TestAppContext;
use kg_core::Workspace;
use kg_domain::{
    ConfigOp, EnvironmentSpec, KeymapOp, Op, OpError, OpResult, PluginId, PluginOp, ProjectId, Run,
    ThreadId, ThreadOp, ThreadStatus,
};
use serde_json::{Value, json};

use crate::PluginHostGlobal;

use super::{
    AREAS_PROBE, COMMAND_PROBE, ID, MAIN, RENAME_PROBE, THREAD, THREAD_OPS, THREADS_FORWARD,
    answered, call, call_and_approve, dispatched, example_roots, forward, forwarded,
    forwarded_reply, forwarding, hides_agent, installed, installed_example, loaded, open,
    pick_worker, plugin_dir, plugin_loaded, probe_plugin, real_call, run, sample_manifest, settled,
    shell, sleeping, thread, write_plugin,
};
#[cfg(unix)]
use super::{alive, start_tree};

#[gpui_kit::test]
fn a_stale_command_finish_does_not_clear_a_new_activation_run(cx: &mut TestAppContext) {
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
}

#[gpui_kit::test]
fn a_paused_activation_is_restored_unless_it_is_committed(cx: &mut TestAppContext) {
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
}

#[gpui_kit::test]
fn settings_are_typed_by_the_manifest(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let config = |op| {
        Op::Plugin(PluginOp::Config {
            id: PluginId(ID.into()),
            op,
            thread_id: None,
        })
    };

    assert_eq!(
        run(
            cx,
            config(ConfigOp::Get {
                key: "sounds".into()
            })
        )
        .unwrap(),
        OpResult::Setting(json!(true))
    );
    assert_eq!(
        run(
            cx,
            config(ConfigOp::Get {
                key: "retries".into()
            })
        )
        .unwrap(),
        OpResult::Setting(json!(3))
    );
    let error = run(
        cx,
        config(ConfigOp::Set {
            key: "sounds".into(),
            value: Some(json!("loud")),
        }),
    )
    .unwrap_err();
    assert!(error.to_string().contains("takes true or false"), "{error}");
    let number_error = run(
        cx,
        config(ConfigOp::Set {
            key: "retries".into(),
            value: Some(json!("three")),
        }),
    )
    .unwrap_err();
    assert!(
        number_error
            .to_string()
            .contains("takes a number, like 3 or 2.5"),
        "{number_error}"
    );
    assert!(matches!(
        run(
            cx,
            config(ConfigOp::Get {
                key: "missing".into()
            })
        ),
        Err(OpError::Invalid(_))
    ));
    run(
        cx,
        config(ConfigOp::Set {
            key: "sounds".into(),
            value: Some(json!(false)),
        }),
    )
    .unwrap();
    run(
        cx,
        config(ConfigOp::Set {
            key: "retries".into(),
            value: Some(json!(2.5)),
        }),
    )
    .unwrap();
    assert_eq!(
        run(
            cx,
            config(ConfigOp::Get {
                key: "retries".into()
            })
        )
        .unwrap(),
        OpResult::Setting(json!(2.5))
    );
    assert_eq!(
        call(cx, "echo", json!({ "text": "hi" })).unwrap(),
        OpResult::ToolReply {
            text: format!("{ID} hi false"),
            is_error: false
        }
    );
}

#[gpui_kit::test]
fn a_removed_project_keeps_its_stored_id(cx: &mut TestAppContext) {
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
    cx.update(|cx| {
        let data = Workspace::global(cx).read(cx).data_dir().to_owned();
        let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
        store
            .set_plugin_value(&id, "board", &json!("prj_gone"))
            .unwrap();
    });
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
}

#[gpui_kit::test]
fn a_stored_project_id_loads_only_as_text_or_null(cx: &mut TestAppContext) {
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
        cx.update(|cx| {
            let data = Workspace::global(cx).read(cx).data_dir().to_owned();
            let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
            store.set_plugin_value(&id, "board", &old).unwrap();
        });
        run(cx, reload.clone()).unwrap();
        assert_eq!(
            run(cx, get.clone()).unwrap(),
            OpResult::Setting(Value::Null)
        );
    }
    cx.update(|cx| {
        let data = Workspace::global(cx).read(cx).data_dir().to_owned();
        let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
        store
            .set_plugin_value(&id, "board", &json!("prj_gone"))
            .unwrap();
    });
    run(cx, reload).unwrap();
    assert_eq!(run(cx, get).unwrap(), OpResult::Setting(json!("prj_gone")));
}

#[gpui_kit::test]
fn a_stored_number_coerces_or_falls_back_on_load(cx: &mut TestAppContext) {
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
    cx.update(|cx| {
        let data = Workspace::global(cx).read(cx).data_dir().to_owned();
        let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
        store
            .set_plugin_value(&id, "retries", &json!("30"))
            .unwrap();
    });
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
}

#[gpui_kit::test]
fn native_modules_exist_only_when_their_areas_are_granted(cx: &mut TestAppContext) {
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
}

const BROWSER_FORWARD: &str = r#"
import { View } from "gpui-kit";
import { next, reply } from "kagan/jobs";
import * as browser from "kagan/browser";

const modules = { browser };
export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        try {
          const { module, call, args } = job.input;
          const value = await modules[module][call](...args);
          reply(job.id, { text: JSON.stringify(value ?? null) });
        } catch (error) { reply(job.id, { text: String(error), isError: true }); }
      }
    });
  }
  render() { return "forward"; }
}
"#;

#[gpui_kit::test]
fn a_plugin_reaches_the_browser_only_through_its_area(cx: &mut TestAppContext) {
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
}

#[gpui_kit::test]
fn a_plugin_rename_keeps_a_locked_title(cx: &mut TestAppContext) {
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
}

#[gpui_kit::test]
fn approved_areas_dispatch_core_and_keep_database_transactions(cx: &mut TestAppContext) {
    let plugin = probe_plugin(&["threads", "database"], AREAS_PROBE);
    open(cx, &[installed(plugin.path())]);
    assert_eq!(
        run(
            cx,
            Op::Keymap(KeymapOp::Set {
                action: format!("{ID}:ping"),
                key: "ctrl-alt-o".into(),
                reset: false,
                replace: false,
            })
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
}

#[gpui_kit::test]
fn a_plugin_calls_every_thread_operation(cx: &mut TestAppContext) {
    let plugin = probe_plugin(&["threads"], THREAD_OPS);
    let path = plugin.path().join(crate::manifest::FILE);
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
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
}

#[gpui_kit::test]
fn keymap_sets_removes_and_reads_plugin_keys_and_they_survive_reload(cx: &mut TestAppContext) {
    let plugin = probe_plugin(&[], COMMAND_PROBE);
    let path = plugin.path().join(crate::manifest::FILE);
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    value["commands"].as_array_mut().unwrap().extend([
        json!({ "id": "other", "title": "Other", "key": "alt-ctrl-o", "when": "always" }),
        json!({ "id": "third", "title": "Third", "key": "ctrl-alt-o", "when": "always" }),
    ]);
    std::fs::write(path, value.to_string()).unwrap();
    open(cx, &[installed(plugin.path())]);
    let set = |command: &str, key: &str| {
        Op::Keymap(KeymapOp::Set {
            action: format!("{ID}:{command}"),
            key: key.into(),
            reset: false,
            replace: false,
        })
    };
    let remove = |command: &str| {
        Op::Keymap(KeymapOp::Remove {
            action: format!("{ID}:{command}"),
        })
    };
    assert!(matches!(
        run(cx, set("missing", "ctrl-alt-o")),
        Err(OpError::NotFound(_))
    ));
    assert!(run(cx, set("ping", "")).is_err());
    assert!(run(cx, set("ping", "ctrl-alt-junk")).is_err());
    assert!(run(cx, remove("missing")).is_err());
    assert_eq!(
        run(cx, set("ping", "ctrl-alt-o")),
        Err(OpError::Conflict(format!("{ID}:other")))
    );
    run(cx, remove("other")).unwrap();
    run(cx, remove("third")).unwrap();
    assert_eq!(
        run(cx, set("ping", "ctrl-alt-o")).unwrap(),
        OpResult::Setting(json!({ "ok": true }))
    );
    run(
        cx,
        Op::Plugin(PluginOp::Disable {
            id: PluginId(ID.into()),
        }),
    )
    .unwrap();
    let OpResult::Setting(disabled) = run(cx, Op::Keymap(KeymapOp::Get)).unwrap() else {
        panic!("the keymap")
    };
    assert_eq!(disabled["plugins"], json!({}));
    run(
        cx,
        Op::Plugin(PluginOp::Enable {
            id: PluginId(ID.into()),
        }),
    )
    .unwrap();
    let OpResult::Setting(keys) = run(cx, Op::Keymap(KeymapOp::Get)).unwrap() else {
        panic!("the keymap")
    };
    assert_eq!(
        keys["plugins"],
        json!({
            format!("{ID}:ping"): "ctrl-alt-o",
            format!("{ID}:other"): null,
            format!("{ID}:third"): null,
        })
    );
    run(
        cx,
        Op::Keymap(KeymapOp::Set {
            action: format!("{ID}:other"),
            key: String::new(),
            reset: true,
            replace: false,
        }),
    )
    .unwrap();
    let OpResult::Setting(keys) = run(cx, Op::Keymap(KeymapOp::Get)).unwrap() else {
        panic!("the keymap")
    };
    assert_eq!(keys["plugins"][format!("{ID}:other")], "ctrl-alt-o");
}

#[test]
fn database_refuses_external_files_and_transaction_control_in_statements() {
    use gpui_shell::HostArguments;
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
    assert_eq!(
        call("query", vec![json!("SELECT * FROM notes"), json!([])]).unwrap(),
        json!([])
    );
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
    assert_eq!(
        call("query", vec![json!("SELECT * FROM notes"), json!([])]).unwrap(),
        json!([])
    );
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
    assert_eq!(
        call("query", vec![json!("SELECT * FROM notes"), json!([])]).unwrap(),
        json!([{ "text": "kept" }])
    );
}

#[gpui_kit::test]
fn a_plugin_can_mkdir_under_process_data_dir(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    // mkdir runs off the test executor, so wait on real time instead of the
    // test clock, which would fire the tool timeout first.
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::CallTool {
                id: thread(),
                name: "echo".into(),
                input: json!({"text":"data-dir"}),
            }),
            cx,
        )
    });
    let (sender, reply) = async_channel::bounded(1);
    cx.foreground_executor()
        .spawn(async move { sender.send(task.await).await })
        .detach();
    let result = (|| {
        for _ in 0..2000 {
            cx.run_until_parked();
            if let Ok(result) = reply.try_recv() {
                return result.unwrap();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("data-dir did not answer")
    })();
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
}

#[gpui_kit::test]
fn a_plugin_with_no_powers_sees_none_of_the_environment(cx: &mut TestAppContext) {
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
}

#[gpui_kit::test]
fn context_waiters_receive_changes_and_are_cancelled_on_unload(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let watch = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::CallTool {
                id: thread(),
                name: "echo".into(),
                input: json!({"text":"watch"}),
            }),
            cx,
        )
    });
    cx.run_until_parked();
    let window = cx.add_window(|_, _| gpui_kit::EmptyView);
    let id = window.window_id();
    cx.update(|cx| {
        let ui = crate::HostUi::global(cx).unwrap();
        ui.update(cx, |ui, cx| {
            ui.set_context(
                window.into(),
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
    assert!(context.get("overlay").is_none());
    let watch = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::CallTool {
                id: thread(),
                name: "echo".into(),
                input: json!({"text":"watch"}),
            }),
            cx,
        )
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let ui = crate::HostUi::global(cx).unwrap();
        ui.update(cx, |ui, _| {
            ui.set_overlay(id, gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(480.)));
        });
    });
    let OpResult::ToolReply { text, .. } = cx.foreground_executor().block_test(watch).unwrap()
    else {
        panic!("overlay");
    };
    let context: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(context["overlay"], json!({ "width": 640, "height": 480 }));
    let watch = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::CallTool {
                id: thread(),
                name: "echo".into(),
                input: json!({"text":"watch"}),
            }),
            cx,
        )
    });
    cx.run_until_parked();
    run(
        cx,
        Op::Plugin(PluginOp::Disable {
            id: PluginId(ID.into()),
        }),
    )
    .unwrap();
    assert!(cx.foreground_executor().block_test(watch).is_err());
}

#[gpui_kit::test]
fn the_workbench_theme_reaches_scripts_and_only_wakes_on_change(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;

    let _plugin = forwarding(cx, json!({}));
    let fallback = forward(cx, "host", "theme", &json!([])).unwrap();
    let mode = cx.read(|cx| {
        if cx.theme().is_dark() {
            "dark"
        } else {
            "light"
        }
    });
    assert_eq!(fallback["mode"], mode);
    assert!(fallback["cssVars"].is_object());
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
}

#[gpui_kit::test]
fn the_overlay_size_is_the_front_windows(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let back = cx.add_window(|_, _| gpui_kit::EmptyView);
    let front = cx.add_window(|_, _| gpui_kit::EmptyView);
    let size = cx.update(|cx| {
        let back_id = back.window_id();
        let front_id = front.window_id();
        let ui = crate::HostUi::global(cx).unwrap();
        ui.update(cx, |ui, cx| {
            ui.set_context(back.into(), None, None, false, &[], cx);
            ui.set_context(front.into(), None, None, true, &[], cx);
            ui.set_overlay(
                back_id,
                gpui_kit::size(gpui_kit::px(300.), gpui_kit::px(200.)),
            );
            ui.set_overlay(
                front_id,
                gpui_kit::size(gpui_kit::px(640.), gpui_kit::px(480.)),
            );
            crate::area::from_host(&ui.context_for(&PluginId(ID.into())))["overlay"].clone()
        })
    });
    assert_eq!(size, json!({ "width": 640, "height": 480 }));
}

#[gpui_kit::test]
fn a_right_panel_loads_without_a_skip_note(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let mut declared = sample_manifest();
    declared["ui"]["panels"] = json!([
        {"id":"side","title":"Side","view":"Side","placement":"right"},
        {"id":"tool","title":"Tool","view":"Side","placement":"left"}
    ]);
    write_plugin(plugin.path(), &declared);
    std::fs::write(
        plugin.path().join("main.js"),
        format!(
            "{MAIN}\nexport class Side extends View {{\n  render() {{ return \"side\"; }}\n}}\n"
        ),
    )
    .unwrap();
    open(cx, &[installed(plugin.path())]);
    let read = |cx: &mut TestAppContext| {
        cx.read(|cx| {
            let host = crate::PluginHost::global(cx).read(cx);
            let status = host
                .status()
                .into_iter()
                .find(|status| status.id.0 == ID)
                .expect("status");
            (
                status.error.clone(),
                status.note.as_deref().map(str::to_owned),
                host.failure(&PluginId(ID.into())),
            )
        })
    };
    let (error, note, failure) = read(cx);
    assert!(error.is_none(), "{error:?}");
    assert!(failure.is_none(), "{failure:?}");
    assert!(note.is_none(), "{note:?}");
    let handle = cx.add_window(|_, _| gpui_kit::EmptyView);
    let task = cx.update(|cx| {
        handle
            .update(cx, |_, window, cx| {
                let window = window.window_handle();
                crate::PluginHost::global(cx).update(cx, |host, cx| {
                    host.mount_panel(&PluginId(ID.into()), "side", window, cx)
                })
            })
            .unwrap()
    });
    cx.foreground_executor().block_test(task).unwrap();
    let (error, note, failure) = read(cx);
    assert!(error.is_none(), "{error:?}");
    assert!(failure.is_none(), "{failure:?}");
    assert!(note.is_none(), "{note:?}");
}

#[gpui_kit::test]
fn a_named_export_mounts_beside_the_default_view(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let mut declared = sample_manifest();
    declared["ui"]["panels"] = json!([
        {"id":"side","title":"Side","view":"Side","placement":"right"}
    ]);
    write_plugin(plugin.path(), &declared);
    open(cx, &[installed(plugin.path())]);
    let handle = cx.add_window(|_, _| gpui_kit::EmptyView);
    let window = cx.update(|cx| {
        handle
            .update(cx, |_, window, _cx| window.window_handle())
            .unwrap()
    });
    let task = cx.update(|cx| {
        let host = crate::PluginHost::global(cx);
        host.update(cx, |host, cx| {
            host.mount_panel(&PluginId(ID.into()), "missing", window, cx)
        })
    });
    let missing = cx.foreground_executor().block_test(task).unwrap_err();
    assert!(
        matches!(missing, crate::MountError::Missing(ref message) if message.contains("has no panel")),
        "{missing:?}"
    );
    let task = cx.update(|cx| {
        let host = crate::PluginHost::global(cx);
        host.update(cx, |host, cx| {
            host.mount_panel(&PluginId(ID.into()), "side", window, cx)
        })
    });
    let failed = cx.foreground_executor().block_test(task);
    let Err(crate::MountError::Failed(error)) = failed else {
        panic!("{failed:?}");
    };
    assert!(error.contains("export `Side`"), "{error}");
    assert!(cx.read(|cx| {
        crate::PluginHost::global(cx)
            .read(cx)
            .generation(&PluginId(ID.into()))
            .is_some()
    }));
    assert_eq!(
        call(cx, "echo", json!({ "text": "hi" })).unwrap(),
        OpResult::ToolReply {
            text: format!("{ID} hi true"),
            is_error: false
        }
    );

    let plugin = plugin_dir();
    write_plugin(plugin.path(), &declared);
    std::fs::write(
        plugin.path().join("main.js"),
        format!(
            "{MAIN}\nexport class Side extends View {{\n  render() {{ return \"side\"; }}\n}}\n"
        ),
    )
    .unwrap();
    open(cx, &[installed(plugin.path())]);
    let handle = cx.add_window(|_, _| gpui_kit::EmptyView);
    let window = cx.update(|cx| {
        handle
            .update(cx, |_, window, _cx| window.window_handle())
            .unwrap()
    });
    let task = cx.update(|cx| {
        let host = crate::PluginHost::global(cx);
        host.update(cx, |host, cx| {
            host.mount_panel(&PluginId(ID.into()), "side", window, cx)
        })
    });
    let side = cx.foreground_executor().block_test(task).unwrap();
    assert_eq!(
        call(cx, "echo", json!({ "text": "hi" })).unwrap(),
        OpResult::ToolReply {
            text: format!("{ID} hi true"),
            is_error: false
        }
    );
    drop(side);
}

#[gpui_kit::test]
fn a_named_mount_that_fails_to_construct_unloads_and_logs(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    let mut declared = sample_manifest();
    declared["ui"]["panels"] = json!([
        {"id":"side","title":"Side","view":"Side","placement":"right"}
    ]);
    write_plugin(plugin.path(), &declared);
    std::fs::write(
        plugin.path().join("main.js"),
        format!(
            "{MAIN}\nexport class Side extends View {{\n  init() {{ throw new Error(\"side broke: export `fake` pinned gpui-shell has no panel and does not export\"); }}\n  render() {{ return \"side\"; }}\n}}\n"
        ),
    )
    .unwrap();
    open(cx, &[installed(plugin.path())]);
    let handle = cx.add_window(|_, _| gpui_kit::EmptyView);
    let window = cx.update(|cx| {
        handle
            .update(cx, |_, window, _cx| window.window_handle())
            .unwrap()
    });
    let task = cx.update(|cx| {
        crate::PluginHost::global(cx).update(cx, |host, cx| {
            host.mount_named_view(&PluginId(ID.into()), "Side", window, cx)
        })
    });
    let failed = cx.foreground_executor().block_test(task);
    let Err(crate::MountError::Failed(error)) = failed else {
        panic!("{failed:?}");
    };
    assert!(error.contains("side broke"), "{error}");
    assert!(!loaded(cx));
    cx.run_until_parked();
    let log = cx.read(|cx| {
        let host = cx.global::<PluginHostGlobal>().0.read(cx);
        let path = host.data_dir.join("plugins").join(ID).join("logs.jsonl");
        std::fs::read_to_string(path).unwrap_or_default()
    });
    assert!(log.contains("side broke"), "{log}");
    assert!(log.contains("\"level\":\"error\""), "{log}");
}

#[gpui_kit::test]
fn open_panel_props_stay_on_the_plugin_that_sent_them(cx: &mut TestAppContext) {
    open(cx, &[]);
    let mine = PluginId(ID.into());
    let other = PluginId("dev.test.other".into());
    let (sender, receiver) = async_channel::bounded(1);
    let window = cx.add_window(|_, _| gpui_kit::EmptyView);
    cx.update(|cx| {
        let ui = crate::HostUi::global(cx).unwrap();
        ui.update(cx, |ui, cx| {
            let window: gpui_kit::AnyWindowHandle = window.into();
            ui.set_context(window, Some(thread()), None, true, &[], cx);
            ui.push_waiter(other.clone(), sender);
            ui.deliver(window.window_id(), &mine, json!({"panel": "side"}));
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
}

#[gpui_kit::test]
fn process_run_answers_inside_a_script_call(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (name, args) = shell();
    let _plugin = forwarding(cx, json!({ "run": [{ "program": name }] }));
    let output = forward(cx, "process", "run", &json!([name, args])).unwrap();
    assert_eq!(output["exitCode"], 0);
    assert_eq!(output["stdout"].as_str().unwrap().trim(), "hello");
    assert_eq!(output["stderr"].as_str().unwrap().trim(), "error");
    let refused = forward(cx, "process", "run", &json!(["unapproved", []])).unwrap_err();
    assert!(refused.contains("not granted"), "{refused}");
}

#[gpui_kit::test]
fn threads_output_reads_scrollback_plain_text(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let plugin = probe_plugin(&["threads"], THREADS_FORWARD);
    let mut value = sample_manifest();
    value["powers"] = json!({ "areas": ["threads"] });
    value["tools"].as_array_mut().unwrap().push(json!({
        "name": "probe",
        "description": "Forward a host call",
        "input": "schemas/any.json",
        "scope": "all"
    }));
    write_plugin(plugin.path(), &value);
    std::fs::write(plugin.path().join("main.js"), THREADS_FORWARD).unwrap();
    open(cx, &[installed(plugin.path())]);

    let program = if cfg!(windows) {
        "cmd.exe".into()
    } else {
        "/bin/sh".into()
    };
    let OpResult::Thread(started) = run(
        cx,
        Op::Thread(ThreadOp::Run(Box::new(Run {
            link: kg_domain::Link::Terminal,
            project_id: ProjectId("prj_test".into()),
            program,
            title: Some("Output".into()),
            environment: EnvironmentSpec::ProjectDefault,
            visibility: None,
            parent_thread_id: None,
            quiet: false,
            lifecycle_owner_thread_id: None,
            options: Vec::new(),
            prompt: None,
            prompt_file: None,
            metadata: None,
        }))),
    )
    .unwrap() else {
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
    let marker = "kagan-output-marker";
    let typed = if cfg!(windows) {
        format!("echo {marker}\r\n")
    } else {
        format!("printf '{marker}\\n'\n")
    };
    run(
        cx,
        Op::Thread(ThreadOp::Input {
            id: started.id.clone(),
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
        let value = forward(cx, "threads", "output", &json!([started.id.0])).unwrap();
        text = value["output"].as_str().unwrap_or("").to_owned();
        if text.contains(marker) {
            break;
        }
    }
    assert!(text.contains(marker), "output missing {marker}: {text:?}");
    let missing = forward(cx, "threads", "output", &json!(["thr_missing"])).unwrap_err();
    assert!(missing.contains("not found"), "{missing}");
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

#[gpui_kit::test]
fn spawn_and_start_again_match_the_command_line(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let plugin = probe_plugin(&["threads"], THREADS_FORWARD);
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
}

#[gpui_kit::test]
fn a_granted_program_runs_in_a_project_folder_and_not_outside(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (name, args) = shell();
    let _plugin = forwarding(cx, json!({ "run": [{ "program": name }] }));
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
    let refused = forward(cx, "process", "run", &json!([name, args, { "cwd": "/" }])).unwrap_err();
    assert!(
        refused.contains("not the plugin's folder or a project folder"),
        "{refused}"
    );
}

#[gpui_kit::test]
fn process_run_times_out(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (name, _) = shell();
    let _plugin = forwarding(cx, json!({ "run": [{ "program": name }] }));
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
}

const HOST_FORWARD: &str = r#"
import { View } from "gpui-kit";
import { next, reply } from "kagan/jobs";
import { pasteIntoThread } from "kagan/host";


const modules = { host: { pasteIntoThread } };
export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        try {
          const { module, call, args } = job.input;
          const value = await modules[module][call](...args);
          reply(job.id, { text: JSON.stringify(value ?? null) });
        } catch (error) { reply(job.id, { text: String(error), isError: true }); }
      }
    });
  }
  render() { return "forward"; }
}
"#;

const HOST_THREADS_FORWARD: &str = r#"
import { View } from "gpui-kit";
import { next, reply } from "kagan/jobs";
import { pasteIntoThread } from "kagan/host";
import * as threads from "kagan/threads";


const modules = { host: { pasteIntoThread }, threads };
export default class Plugin extends View {
  init(_props, cx) {
    cx.spawn(async () => {
      for (;;) {
        const job = await next();
        try {
          const { module, call, args } = job.input;
          const value = await modules[module][call](...args);
          reply(job.id, { text: JSON.stringify(value ?? null) });
        } catch (error) { reply(job.id, { text: String(error), isError: true }); }
      }
    });
  }
  render() { return "forward"; }
}
"#;

fn host_forwarding(cx: &mut TestAppContext, areas: &[&str], script: &str) -> tempfile::TempDir {
    let plugin = probe_plugin(areas, script);
    let mut value = sample_manifest();
    value["powers"] = json!({ "areas": areas });
    value["tools"].as_array_mut().unwrap().push(json!({
        "name": "probe", "description": "Forward a host call",
        "input": "schemas/any.json", "scope": "all"
    }));
    write_plugin(plugin.path(), &value);
    std::fs::write(plugin.path().join("main.js"), script).unwrap();
    open(cx, &[installed(plugin.path())]);
    plugin
}

#[gpui_kit::test]
fn paste_into_thread_needs_the_threads_area(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let _plugin = host_forwarding(cx, &[], HOST_FORWARD);
    let refused = forward(cx, "host", "pasteIntoThread", &json!([THREAD, "hello"])).unwrap_err();
    assert!(refused.contains("threads area"), "{refused}");
}

#[gpui_kit::test]
fn paste_into_thread_takes_one_line_on_a_shown_thread(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let _plugin = host_forwarding(cx, &["threads"], HOST_THREADS_FORWARD);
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
    let archived = forward(cx, "host", "pasteIntoThread", &json!([THREAD, "hello"])).unwrap_err();
    assert!(
        archived.contains("not in kagan's thread list"),
        "{archived}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn unloading_a_plugin_ends_its_running_command_and_kills_the_process_tree(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (name, _) = shell();
    let _plugin = forwarding(cx, json!({ "run": [{ "program": name }] }));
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
}

#[cfg(unix)]
#[gpui_kit::test]
fn quitting_the_app_ends_a_running_command_and_kills_the_process_tree(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (name, _) = shell();
    let _plugin = forwarding(cx, json!({ "run": [{ "program": name }] }));
    let (pids, _receive) = start_tree(cx, name);
    cx.quit();
    for _ in 0..2000 {
        if pids.iter().all(|pid| !alive(pid)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the process tree outlived the app: {pids:?}");
}

#[gpui_kit::test]
fn unloading_a_plugin_ends_a_running_command_with_an_unloaded_error(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (name, _) = shell();
    let _plugin = forwarding(cx, json!({ "run": [{ "program": name }] }));
    let receive = dispatched(cx, forwarded("process", "run", &json!([name, sleeping()])));
    cx.run_until_parked();
    run(
        cx,
        Op::Plugin(PluginOp::Disable {
            id: PluginId(ID.into()),
        }),
    )
    .unwrap();
    let error = settled(cx, &receive, Duration::ZERO).unwrap_err();
    assert!(error.to_string().contains("unloaded"), "{error}");
}

#[gpui_kit::test]
fn bundled_examples_run_through_the_host(cx: &mut TestAppContext) {
    let plugins: Vec<_> = example_roots()
        .iter()
        .map(|root| installed_example(root))
        .collect();
    assert!(plugins.len() >= 2, "{}", plugins.len());
    open(cx, &plugins);
    let handle = cx.add_window(|_, _| gpui_kit::EmptyView);
    let window = cx.update(|cx| {
        handle
            .update(cx, |_, window, _cx| window.window_handle())
            .unwrap()
    });
    let task = cx.update(|cx| {
        let host = crate::PluginHost::global(cx);
        host.update(cx, |host, cx| {
            host.mount_panel(&PluginId("dev.kagan.panel".into()), "hello", window, cx)
        })
    });
    let mounted = cx.foreground_executor().block_test(task).unwrap();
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
    drop(mounted);
}

#[gpui_kit::test]
fn a_disabled_plugin_keeps_its_name_and_version_from_its_manifest(cx: &mut TestAppContext) {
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
}

#[gpui_kit::test]
fn a_project_setting_takes_a_live_project_id(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let config = |op| {
        Op::Plugin(PluginOp::Config {
            id: PluginId(ID.into()),
            op,
            thread_id: None,
        })
    };
    assert_eq!(
        run(
            cx,
            config(ConfigOp::Get {
                key: "board".into()
            })
        )
        .unwrap(),
        OpResult::Setting(Value::Null)
    );
    let gone = run(
        cx,
        config(ConfigOp::Set {
            key: "board".into(),
            value: Some(json!("prj_gone")),
        }),
    )
    .unwrap_err();
    assert!(gone.to_string().contains("no project prj_gone"), "{gone}");
    run(
        cx,
        config(ConfigOp::Set {
            key: "board".into(),
            value: Some(json!("prj_test")),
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
        OpResult::Setting(json!("prj_test"))
    );
    run(
        cx,
        config(ConfigOp::Clear {
            key: "board".into(),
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
        OpResult::Setting(Value::Null)
    );
}

// Two loads started before either awaits share the one in-flight open: one hidden window, one
// `Rc<Jobs>`.
#[gpui_kit::test]
fn concurrent_loads_share_one_hidden_window_and_jobs(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let id = PluginId(ID.into());
    let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
    let first = host.update(cx, |host, cx| host.load(&id, cx));
    let second = host.update(cx, |host, cx| host.load(&id, cx));
    let first = cx.foreground_executor().block_test(first).unwrap();
    let second = cx.foreground_executor().block_test(second).unwrap();
    assert!(
        std::rc::Rc::ptr_eq(&first, &second),
        "concurrent loads share the one in-flight load"
    );
    assert!(plugin_loaded(cx, ID));
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

// An unload between the load's start and its hidden-window open closes that window and rejects
// every waiter with unloaded instead of leaking the window or hanging the waiters.
#[gpui_kit::test]
fn unload_during_load_rejects_every_waiter_and_closes_the_window(cx: &mut TestAppContext) {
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
}

// The generation a mount refreshes past the load's synchronous bump stays current while that
// load is in flight; the pre-bump value does not, and would tear the slot down mid-load.
#[gpui_kit::test]
fn the_refreshed_generation_is_not_stale_while_loading(cx: &mut TestAppContext) {
    let plugin = plugin_dir();
    open(cx, &[installed(plugin.path())]);
    let id = PluginId(ID.into());
    let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
    let before = cx.read(|cx| host.read(cx).load_generation(&id));
    let load = host.update(cx, |host, cx| host.load(&id, cx));
    let refreshed = cx.read(|cx| host.read(cx).load_generation(&id));
    assert_ne!(before, refreshed);
    assert!(cx.read(|cx| host.read(cx).mount_stale(&id, before.unwrap(), false)));
    assert!(!cx.read(|cx| host.read(cx).mount_stale(&id, refreshed.unwrap(), false)));
    cx.foreground_executor().block_test(load).unwrap();
    assert!(!cx.read(|cx| host.read(cx).mount_stale(&id, refreshed.unwrap(), false)));
}
