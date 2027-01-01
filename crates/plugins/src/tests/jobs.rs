use std::time::Duration;

use super::TestContext as TestAppContext;
use kg_domain::{
    EventKind, Op, OpError, OpResult, PluginId, PluginOp, ProjectId, ThreadId, ThreadOp,
};
use serde_json::json;

use crate::PluginHostGlobal;
use crate::jobs::{INSTRUCT_TIMEOUT, TOOL_TIMEOUT};

use super::{
    CLI_PROBE, COMMAND_PROBE, ID, THREAD, answered, ask_instruct, call, cli_plugin, hanging_calls,
    installed, installed_at, instruct_plugin, instruct_plugin_id, loaded, open, plugin_dir,
    probe_plugin, records, run, sample_manifest, thread, tool_names, write_plugin,
};

#[test]
fn tools_follow_scope_and_thread_metadata() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);

        let (instructions, names) = tool_names(cx);
        let instructions = instructions.unwrap();
        assert!(
            instructions.starts_with("Available skills"),
            "the skills come first, because an agent cuts the end of a long text: {instructions}"
        );
        assert!(instructions.contains("Plugin "));
        assert!(instructions.contains("Echo things back."));
        assert_eq!(names, ["echo", "broken", "hang", "peek", "skill_load"]);

        run(
            cx,
            Op::Thread(ThreadOp::SetMetadata {
                id: thread(),
                plugin_id: PluginId(ID.into()),
                value: json!({ "master": true }),
            }),
        )
        .unwrap();
        assert_eq!(
            tool_names(cx).1,
            ["echo", "broken", "hang", "secret", "peek", "skill_load"]
        );
        assert!(!loaded(cx), "listing tools runs no plugin code");
    });
}

#[test]
fn a_tool_name_two_plugins_share_is_a_note_naming_both() {
    TestAppContext::run(|cx| {
        let first = plugin_dir();
        let second = tempfile::tempdir().unwrap();
        let mut other = sample_manifest();
        other["id"] = json!("dev.test.echo.two");
        other["name"] = json!("Echo Two");
        write_plugin(second.path(), &other);
        open(cx, &[installed(first.path()), installed_at(second.path())]);
        let notes = cx.read(|cx| {
            cx.global::<PluginHostGlobal>()
                .0
                .read(cx)
                .status()
                .into_iter()
                .filter_map(|status| status.note.map(|note| (status.id.0, note)))
                .collect::<Vec<_>>()
        });
        let [(id, note)] = notes.as_slice() else {
            panic!("{notes:?}");
        };
        assert_eq!(id, "dev.test.echo.two");
        assert!(note.contains(ID), "{note}");
        assert!(note.contains("is also declared by plugin"), "{note}");
    });
}

#[test]
fn calls_run_plugin_jobs_and_refuse_unscoped_tools() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);

        assert!(!loaded(cx));
        assert!(matches!(
            call(cx, "secret", json!({})),
            Err(OpError::NotFound(_))
        ));

        assert_eq!(
            call(cx, "echo", json!({ "text": "hi" })).unwrap(),
            OpResult::ToolReply {
                text: format!("{ID} hi true"),
                is_error: false
            }
        );
        assert!(loaded(cx));
        assert_eq!(
            call(cx, "broken", json!({})).unwrap(),
            OpResult::ToolReply {
                text: "no luck".into(),
                is_error: true
            }
        );
    });
}

#[test]
fn unloading_fails_open_jobs_and_makes_tools_unavailable() {
    TestAppContext::run(|cx| {
        let plugin = plugin_dir();
        open(cx, &[installed(plugin.path())]);

        let pending = super::pending_tool(cx, "hang", json!({}));
        cx.run_until_parked();
        assert!(loaded(cx));

        run(
            cx,
            Op::Plugin(PluginOp::Disable {
                id: PluginId(ID.into()),
            }),
        )
        .unwrap();
        let error = cx.foreground_executor().block_test(pending).unwrap_err();
        assert!(error.to_string().contains("unloaded"), "{error}");
        assert!(matches!(
            call(cx, "echo", json!({ "text": "hi" })),
            Err(OpError::NotFound(_))
        ));
        assert_eq!(tool_names(cx).1, ["skill_load"]);
        assert!(!records(cx)[0].enabled);

        run(
            cx,
            Op::Plugin(PluginOp::Enable {
                id: PluginId(ID.into()),
            }),
        )
        .unwrap();
        assert_eq!(
            call(cx, "echo", json!({ "text": "back" })).unwrap(),
            OpResult::ToolReply {
                text: format!("{ID} back true"),
                is_error: false
            }
        );
    });
}

#[test]
fn an_unloaded_plugin_reports_the_same_reason_to_tools_and_cli() {
    TestAppContext::run(|cx| {
        let plugin = cli_plugin();
        open(cx, &[installed(plugin.path())]);
        let calls = hanging_calls(cx);
        cx.run_until_parked();
        run(
            cx,
            Op::Plugin(PluginOp::Disable {
                id: PluginId(ID.into()),
            }),
        )
        .unwrap();
        let expected = format!("plugin {ID} was unloaded before it answered hang");
        for call in calls {
            let error = cx.foreground_executor().block_test(call).unwrap_err();
            assert_eq!(error.to_string(), expected);
        }
    });
}

#[test]
fn a_hung_plugin_reports_the_same_timeout_to_tools_and_cli() {
    TestAppContext::run(|cx| {
        let plugin = cli_plugin();
        open(cx, &[installed(plugin.path())]);
        let calls = hanging_calls(cx);
        cx.run_until_parked();
        cx.executor()
            .advance_clock(TOOL_TIMEOUT + Duration::from_secs(1));
        cx.run_until_parked();
        let expected = format!(
            "plugin {ID} did not answer hang within {} s",
            TOOL_TIMEOUT.as_secs()
        );
        for call in calls {
            let error = cx.foreground_executor().block_test(call).unwrap_err();
            assert_eq!(error.to_string(), expected);
        }
    });
}

const LEAKING_COMMAND: &str = r#"
import { next, fail } from "kagan/jobs";
import { settings } from "kagan/host";
    (async () => {
      for (;;) {
        const job = await next();
        fail(job.id, `401 for ${settings().token}`);
      }
    })();

"#;

#[test]
fn a_failed_command_hides_the_plugin_secrets() {
    TestAppContext::run(|cx| {
        const SECRET: &str = "lin_api_7f3c9d1e";
        let plugin = probe_plugin(&[], LEAKING_COMMAND);
        let path = plugin.path().join(crate::manifest::FILE);
        let mut value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        value["settings"] = json!({ "token": { "type": "secret", "title": "Token" } });
        std::fs::write(path, value.to_string()).unwrap();
        open(cx, &[installed(plugin.path())]);
        run(
            cx,
            Op::Plugin(PluginOp::Config {
                id: PluginId(ID.into()),
                op: kg_domain::ConfigOp::Set {
                    key: "token".into(),
                    value: Some(json!(SECRET)),
                },
                thread_id: None,
            }),
        )
        .unwrap();
        let error = run(
            cx,
            Op::Plugin(PluginOp::Command {
                id: PluginId(ID.into()),
                command: "ping".into(),
                thread_id: Some(thread()),
                project_id: None,
            }),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("401 for [secret]"), "{error}");
        assert!(!error.contains(SECRET), "{error}");
    });
}

#[test]
fn commands_run_as_jobs_and_need_a_thread_when_they_are_asked_to() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], COMMAND_PROBE);
        open(cx, &[installed(plugin.path())]);
        let command = |thread_id| {
            Op::Plugin(PluginOp::Command {
                id: PluginId(ID.into()),
                command: "ping".into(),
                thread_id,
                project_id: None,
            })
        };
        assert!(run(cx, command(None)).is_err());
        assert_eq!(run(cx, command(Some(thread()))).unwrap(), OpResult::Done);
    });
}

#[test]
fn a_declared_cli_command_runs_as_a_cli_job() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], CLI_PROBE);
        let mut value = sample_manifest();
        value["cli"] = json!([{ "name": "probe", "commands": [{ "name": "say" }] }]);
        write_plugin(plugin.path(), &value);
        std::fs::write(plugin.path().join("main.js"), CLI_PROBE).unwrap();
        open(cx, &[installed(plugin.path())]);
        let cli = |name: &str, command: &str| {
            Op::Plugin(PluginOp::Cli {
                name: name.into(),
                command: command.into(),
                argv: vec!["a".into(), "b".into()],
                cwd: "/work".into(),
                thread_id: None,
                project_id: None,
            })
        };
        assert_eq!(
            answered(cx, cli("probe", "say")).unwrap(),
            OpResult::Cli {
                exit_code: 3,
                stdout: "say:a,b".into(),
                stderr: "/work".into()
            }
        );
        assert!(matches!(
            answered(cx, cli("probe", "other")),
            Err(OpError::NotFound(_))
        ));
        run(
            cx,
            Op::Plugin(PluginOp::Disable {
                id: PluginId(ID.into()),
            }),
        )
        .unwrap();
        assert!(matches!(
            answered(cx, cli("probe", "say")),
            Err(OpError::NotFound(_))
        ));
    });
}

#[test]
fn a_cli_subcommand_keeps_its_own_help_flag() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], CLI_PROBE);
        let mut value = sample_manifest();
        value["cli"] = json!([{ "name": "probe", "commands": [{ "name": "say" }] }]);
        write_plugin(plugin.path(), &value);
        std::fs::write(plugin.path().join("main.js"), CLI_PROBE).unwrap();
        open(cx, &[installed(plugin.path())]);
        assert_eq!(
            answered(
                cx,
                Op::Plugin(PluginOp::Cli {
                    name: "probe".into(),
                    command: "say".into(),
                    argv: vec!["--help".into()],
                    cwd: "/work".into(),
                    thread_id: None,
                    project_id: None,
                }),
            )
            .unwrap(),
            OpResult::Cli {
                exit_code: 3,
                stdout: "say:--help".into(),
                stderr: "/work".into(),
            }
        );
    });
}

#[test]
fn a_cli_help_lists_manifest_usage_without_loading_the_plugin() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], CLI_PROBE);
        let mut value = sample_manifest();
        value["cli"] = json!([{
            "name": "probe",
            "commands": [
                { "name": "say", "usage": "say <text>" },
                { "name": "ping" }
            ]
        }]);
        write_plugin(plugin.path(), &value);
        open(cx, &[installed(plugin.path())]);
        let expected = "Usage: kg probe <command> [args]\n\nCommands from Echo (dev.test.echo):\n  kg probe say <text>\n  kg probe ping\n";
        for command in ["--help", "-h", ""] {
            let result = answered(
                cx,
                Op::Plugin(PluginOp::Cli {
                    name: "probe".into(),
                    command: command.into(),
                    argv: vec![],
                    cwd: "/work".into(),
                    thread_id: None,
                    project_id: None,
                }),
            )
            .unwrap();
            assert_eq!(result, OpResult::Text(expected.into()), "{command:?}");
        }
        assert!(!loaded(cx), "help runs no plugin script");
    });
}

#[test]
fn a_cli_help_for_an_unknown_or_disabled_plugin_is_not_found() {
    TestAppContext::run(|cx| {
        let plugin = probe_plugin(&[], CLI_PROBE);
        let mut value = sample_manifest();
        value["cli"] = json!([{ "name": "probe", "commands": [{ "name": "say" }] }]);
        write_plugin(plugin.path(), &value);
        open(cx, &[installed(plugin.path())]);
        let help = |name: &str, command: &str| {
            Op::Plugin(PluginOp::Cli {
                name: name.into(),
                command: command.into(),
                argv: vec![],
                cwd: "/work".into(),
                thread_id: None,
                project_id: None,
            })
        };
        for command in ["--help", "-h"] {
            let error = answered(cx, help("nosuch", command)).unwrap_err();
            assert_eq!(
                error.to_string(),
                format!("no enabled plugin provides kg nosuch {command}")
            );
        }
        let error = answered(cx, help("nosuch", "")).unwrap_err();
        assert_eq!(error.to_string(), "no enabled plugin provides kg nosuch");
        run(
            cx,
            Op::Plugin(PluginOp::Disable {
                id: PluginId(ID.into()),
            }),
        )
        .unwrap();
        let error = answered(cx, help("probe", "--help")).unwrap_err();
        assert_eq!(
            error.to_string(),
            "no enabled plugin provides kg probe --help"
        );
    });
}

#[test]
fn a_cli_command_two_plugins_declare_is_refused() {
    TestAppContext::run(|cx| {
        let first = probe_plugin(&[], CLI_PROBE);
        let second = probe_plugin(&[], CLI_PROBE);
        let mut value = sample_manifest();
        value["cli"] = json!([{ "name": "probe", "commands": [{ "name": "say" }] }]);
        write_plugin(first.path(), &value);
        value["id"] = json!("dev.test.other");
        write_plugin(second.path(), &value);
        for dir in [&first, &second] {
            std::fs::write(dir.path().join("main.js"), CLI_PROBE).unwrap();
        }
        let other = installed_at(second.path());
        open(cx, &[installed(first.path()), other]);
        let error = answered(
            cx,
            Op::Plugin(PluginOp::Cli {
                name: "probe".into(),
                command: "say".into(),
                argv: vec![],
                cwd: "/work".into(),
                thread_id: None,
                project_id: None,
            }),
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("more than one plugin"),
            "{error}"
        );
        let help = answered(
            cx,
            Op::Plugin(PluginOp::Cli {
                name: "probe".into(),
                command: "--help".into(),
                argv: vec![],
                cwd: "/work".into(),
                thread_id: None,
                project_id: None,
            }),
        )
        .unwrap_err();
        assert!(help.to_string().contains("more than one plugin"), "{help}");
    });
}

fn instruct_script(reply: &str) -> String {
    format!(
        r#"
import {{ next, reply }} from "kagan/jobs";
    (async () => {{
      for (;;) {{
        const job = await next();
        if (job.kind === "instruct") {{
          reply(job.id, {reply});
        }}
      }}
    }})();

"#
    )
}

#[test]
fn an_instruct_plugin_appends_text_for_a_start() {
    TestAppContext::run(|cx| {
        let plugin = instruct_plugin(&instruct_script(
            "{ text: `persona for ${job.threadId} in ${job.projectId}` }",
        ));
        open(cx, &[installed_at(plugin.path())]);
        let text = ask_instruct(cx);
        assert_eq!(
            text,
            format!("Plugin dev.test.instruct:\npersona for {THREAD} in prj_test")
        );
    });
}

#[test]
fn an_instruct_timeout_contributes_nothing() {
    TestAppContext::run(|cx| {
        let plugin = instruct_plugin(
            r#"
import { next } from "kagan/jobs";
    (async () => {
      for (;;) {
        await next();
      }
    })();

"#,
        );
        open(cx, &[installed_at(plugin.path())]);
        let host = cx.update(|cx| cx.global::<PluginHostGlobal>().0.clone());
        let pending = cx.update(|cx| {
            cx.spawn(async move |_cx| {
                crate::host::instruct(&host, &thread(), &ProjectId("prj_test".into())).await
            })
        });
        cx.run_until_parked();
        cx.executor()
            .advance_clock(INSTRUCT_TIMEOUT + Duration::from_millis(100));
        cx.run_until_parked();
        match cx.foreground_executor().block_test(pending).unwrap() {
            OpResult::Output(Some(text)) => assert!(text.is_empty(), "{text}"),
            other => panic!("unexpected {other:?}"),
        }
    });
}

#[test]
fn instruct_text_is_capped_in_bytes() {
    TestAppContext::run(|cx| {
        let plugin = instruct_plugin(&instruct_script("\"é\".repeat(3000)"));
        open(cx, &[installed_at(plugin.path())]);
        let text = ask_instruct(cx);
        let prefix = "Plugin dev.test.instruct:\n";
        assert!(text.starts_with(prefix), "{text}");
        let body = &text[prefix.len()..];
        assert_eq!(body.len(), 4096);
        assert!(body.chars().all(|c| c == 'é'), "{body}");
    });
}

fn declared_event_types(declaration: &str) -> Vec<&str> {
    let start = declaration
        .find("export type EventJob =")
        .expect("EventJob declaration");
    let rest = &declaration[start..];
    let end = rest.find(";\n").expect("EventJob end");
    rest[..end]
        .split("type: \"")
        .skip(1)
        .map(|piece| piece.split('"').next().expect("closing quote"))
        .collect()
}

fn event_kinds() -> Vec<EventKind> {
    use std::collections::BTreeMap;

    use kg_domain::{
        NoticeSeverity, PlanEntry, PlanStatus, Role, ToolCall, ToolOutcome, TurnOutcome,
    };

    vec![
        EventKind::Answered {
            title: String::new(),
            option: String::new(),
            fields: BTreeMap::new(),
            text: String::new(),
        },
        EventKind::Rewound { before_seq: 1 },
        EventKind::Notice {
            severity: NoticeSeverity::Info,
            text: String::new(),
        },
        EventKind::ToolEnded {
            id: String::new(),
            status: ToolOutcome::Ok,
        },
        EventKind::ToolStarted {
            id: String::new(),
            name: String::new(),
        },
        EventKind::Tool(ToolCall::default()),
        EventKind::Commands {
            commands: Vec::new(),
        },
        EventKind::Options {
            options: Vec::new(),
        },
        EventKind::Usage { used: 1, size: 2 },
        EventKind::Plan {
            entries: vec![PlanEntry {
                text: String::new(),
                status: PlanStatus::Pending,
            }],
        },
        EventKind::Thought {
            text: String::new(),
            message_id: None,
        },
        EventKind::Message {
            role: Role::Agent,
            text: String::new(),
            message_id: None,
            attachments: Vec::new(),
            origin: None,
        },
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
        EventKind::TurnStarted,
        EventKind::Deleted,
        EventKind::Unarchived,
        EventKind::Archived,
        EventKind::Failed { error: None },
        EventKind::Waiting,
        EventKind::Idle,
        EventKind::Stopped,
        EventKind::Exited {
            code: None,
            signal: None,
        },
        EventKind::Started,
        EventKind::Created,
    ]
}

fn event_kinds_are_exhaustive(kinds: &[EventKind]) {
    for kind in kinds {
        match kind {
            EventKind::Created
            | EventKind::Started
            | EventKind::Exited { .. }
            | EventKind::Stopped
            | EventKind::Idle
            | EventKind::Waiting
            | EventKind::Failed { .. }
            | EventKind::Archived
            | EventKind::Unarchived
            | EventKind::Deleted
            | EventKind::TurnStarted
            | EventKind::TurnEnded { .. }
            | EventKind::Message { .. }
            | EventKind::Thought { .. }
            | EventKind::Plan { .. }
            | EventKind::Usage { .. }
            | EventKind::Options { .. }
            | EventKind::Commands { .. }
            | EventKind::Tool(_)
            | EventKind::ToolStarted { .. }
            | EventKind::ToolEnded { .. }
            | EventKind::Notice { .. }
            | EventKind::Rewound { .. }
            | EventKind::Answered { .. } => {}
        }
    }
}

#[test]
fn event_job_wire_names_match_event_kinds() {
    use std::collections::BTreeSet;

    let kinds = event_kinds();
    event_kinds_are_exhaustive(&kinds);
    let declaration = include_str!("../runtime/jobs.d.ts");
    let mut expected: BTreeSet<&str> = kinds.iter().map(EventKind::type_name).collect();
    assert!(expected.insert("panel.closed"));
    let declared_types = declared_event_types(declaration);
    let declared: BTreeSet<&str> = declared_types.iter().copied().collect();
    assert_eq!(
        declared, expected,
        "jobs.d.ts EventJob wire names drifted from EventKind::type_name() + panel.closed"
    );
    assert_eq!(
        declared_types.len(),
        declared.len(),
        "duplicate EventJob wire name in jobs.d.ts"
    );
}

#[test]
fn job_kinds_match_the_job_declaration() {
    use std::collections::BTreeSet;

    use serde_json::Value;

    let thread = ThreadId("thr_1".into());
    let project = ProjectId("prj_1".into());
    let none_thread: Option<ThreadId> = None;
    let none_project: Option<ProjectId> = None;
    let value = Value::Null;
    let argv = vec!["open".to_owned()];
    let jobs = [
        crate::jobs::Job::Schedule { name: "sync" },
        crate::jobs::Job::Tool {
            name: "echo",
            input: &value,
            thread_id: &thread,
        },
        crate::jobs::Job::Instruct {
            thread_id: &thread,
            project_id: &project,
        },
        crate::jobs::Job::Event {
            type_name: "usage",
            thread_id: Some(&thread),
            project_id: Some(&project),
            data: &value,
        },
        crate::jobs::Job::Command {
            command: "hello",
            thread_id: &none_thread,
            project_id: &none_project,
        },
        crate::jobs::Job::Cli {
            command: "demo",
            argv: &argv,
            cwd: ".".into(),
            thread_id: &none_thread,
            project_id: &none_project,
        },
        crate::jobs::Job::Page {
            panel_id: "board",
            message: &value,
        },
    ];
    for job in &jobs {
        match job {
            crate::jobs::Job::Schedule { .. }
            | crate::jobs::Job::Tool { .. }
            | crate::jobs::Job::Instruct { .. }
            | crate::jobs::Job::Event { .. }
            | crate::jobs::Job::Command { .. }
            | crate::jobs::Job::Cli { .. }
            | crate::jobs::Job::Page { .. } => {}
        }
    }
    let declaration = include_str!("../runtime/jobs.d.ts");
    let declared_kinds: BTreeSet<String> = jobs
        .iter()
        .map(|job| {
            job.fields()["kind"]
                .as_str()
                .expect("kind string")
                .to_owned()
        })
        .collect();
    let expected_kinds: BTreeSet<String> = [
        "cli", "command", "event", "instruct", "page", "schedule", "tool",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(declared_kinds, expected_kinds);
    assert!(declaration.contains(
        "export type Job = ScheduleJob | ToolJob | InstructJob | EventJob | CommandJob | CliJob | PageJob;"
    ));
    for kind in &expected_kinds {
        assert!(
            declaration.contains(&format!("kind: \"{kind}\";")),
            "jobs.d.ts has no job kind {kind}"
        );
    }
}

#[test]
fn instruct_joined_text_is_capped_across_plugins() {
    TestAppContext::run(|cx| {
        let plugins: Vec<_> = ["a", "b", "c", "d"]
            .into_iter()
            .map(|suffix| {
                instruct_plugin_id(
                    &format!("dev.test.instruct.{suffix}"),
                    &instruct_script(&format!("\"{suffix}\".repeat(5000)")),
                )
            })
            .collect();
        let installed: Vec<_> = plugins
            .iter()
            .map(|plugin| installed_at(plugin.path()))
            .collect();
        open(cx, &installed);
        let text = ask_instruct(cx);
        assert!(text.contains("Plugin dev.test.instruct.a:\n"));
        assert!(text.contains("Plugin dev.test.instruct.b:\n"));
        assert!(text.contains("Plugin dev.test.instruct.c:\n"));
        assert!(!text.contains("Plugin dev.test.instruct.d:\n"), "{text}");
        assert!(text.len() <= 16 * 1024, "{}", text.len());
    });
}
