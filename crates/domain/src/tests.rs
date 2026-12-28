use crate::{
    ANNOTATION_BODY_MAX, AgentTool, AnnotationKind, ApprovalDetail, Attachment, ConfigOp, Cursor,
    DiffAnnotation, DiffNote, DiffOp, DiffScope, DiffSide, EnvironmentSpec, Event, EventKind,
    ForkSource, Forks, InstructionsOp, InteractionOption, Op, OpError, OpResult,
    PendingInteraction, PendingInteractionId, PluginId, PluginOp, ProjectBranch, Thread, ThreadId,
    ThreadOp, ThreadStatus, Timestamp, ToolCall, TurnOutcome, UpdateState, Visibility, WaitOutcome,
    branch_slug, format_notes, invalid_json,
};
use serde_json::{Value, json};

fn round_trip<T>(value: &T, wire: &Value)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    assert_eq!(&serde_json::to_value(value).unwrap(), wire);
    assert_eq!(&serde_json::from_value::<T>(wire.clone()).unwrap(), value);
}

// Every `type` tag an old log may hold.
const TYPES: [&str; 24] = [
    "created",
    "started",
    "exited",
    "stopped",
    "idle",
    "waiting",
    "failed",
    "archived",
    "unarchived",
    "deleted",
    "turn.started",
    "turn.ended",
    "message",
    "thought",
    "plan",
    "usage",
    "options",
    "commands",
    "tool",
    "tool.started",
    "tool.ended",
    "notice",
    "answered",
    "rewound",
];

fn run_request(link: crate::Link, program: &str) -> crate::Run {
    crate::Run {
        link,
        project_id: crate::ProjectId("project".into()),
        program: program.into(),
        title: None,
        environment: EnvironmentSpec::Worktree {
            base_branch: None,
            branch: None,
        },
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    }
}

fn automation_add(project_id: crate::ProjectId, name: &str, body: &str) -> Op {
    Op::Automation(crate::AutomationOp::Add {
        name: name.into(),
        body: body.into(),
        project_id,
        program: "claude".into(),
        link: crate::Link::Terminal,
        time: crate::TimeFlags {
            every: Some(5),
            ..crate::TimeFlags::default()
        },
        environment: crate::EnvironmentSpec::ProjectDefault,
        options: Vec::new(),
    })
}

#[test]
fn an_automation_op_keeps_its_time_flags_beside_its_other_fields() {
    let op = automation_add(crate::ProjectId("prj_1".into()), "Morning", "ping");
    let mut wire = serde_json::to_value(&op).unwrap();
    let fields = wire.pointer_mut("/automation/add").unwrap();
    assert_eq!(fields["every"], 5);
    assert!(
        fields
            .get("inMinutes")
            .is_some_and(serde_json::Value::is_null)
    );
    let fields = fields.as_object_mut().unwrap();
    fields.retain(|_, value| !value.is_null());
    assert_eq!(serde_json::from_value::<Op>(wire).unwrap(), op);
}

#[test]
fn time_flags_name_exactly_one_time() {
    let now = crate::Timestamp(1_000);
    let every = crate::TimeFlags {
        every: Some(5),
        ..crate::TimeFlags::default()
    };
    let twice = crate::TimeFlags {
        in_minutes: Some(5),
        ..every.clone()
    };
    assert_eq!(
        every.time(now),
        Ok(crate::AutomationTime::Every { minutes: 5 })
    );
    assert!(twice.time(now).is_err());
    assert!(crate::TimeFlags::default().time(now).is_err());
}

fn default_off_macos_keys(mut check: impl FnMut(&str, crate::KeyPlatform, &str, &str)) {
    use crate::{FIXED_KEYS, KeyPlatform, SHORTCUTS, default_chord};
    for platform in [KeyPlatform::Windows, KeyPlatform::Linux] {
        let built_in = SHORTCUTS
            .iter()
            .filter_map(|shortcut| Some((shortcut.name, default_chord(shortcut.name, platform)?)));
        let fixed = FIXED_KEYS
            .iter()
            .map(|key| (key.name, key.chord(platform).to_owned()));
        for (name, chord) in built_in.chain(fixed) {
            for key in chord.split_whitespace() {
                check(name, platform, &chord, key);
            }
        }
    }
}

#[test]
fn run_op() {
    let op = Op::Thread(ThreadOp::Run(Box::new(crate::Run {
        project_id: crate::ProjectId("proj".into()),
        ..run_request(crate::Link::Terminal, "claude")
    })));
    let wire = serde_json::to_value(&op).unwrap();
    assert_eq!(wire["thread"]["run"]["program"], "claude");
    assert_eq!(serde_json::from_value::<Op>(wire).unwrap(), op);
}

#[test]
fn discover_programs_round_trips() {
    round_trip(
        &Op::Program(crate::ProgramOp::Discover { project_id: None }),
        &json!({"program": {"discover": {}}}),
    );
}

#[test]
fn unit_op() {
    round_trip(&Op::Sidebar, &json!("sidebar"));
}

#[test]
fn omitted_options_read_as_none() {
    let op: Op = serde_json::from_value(json!({ "thread": { "list": {} } })).unwrap();
    assert_eq!(
        op,
        Op::Thread(ThreadOp::List {
            project_id: None,
            archived: None,
            limit: None,
            before: None,
        })
    );
}

#[test]
fn environment_spec() {
    round_trip(
        &EnvironmentSpec::Worktree {
            base_branch: Some("build".into()),
            branch: None,
        },
        &json!({ "kind": "worktree", "baseBranch": "build" }),
    );
    round_trip(
        &EnvironmentSpec::ProjectDefault,
        &json!({ "kind": "project-default" }),
    );
    round_trip(
        &EnvironmentSpec::ProjectOn {
            branch: ProjectBranch::Checkout {
                name: "topic".into(),
            },
        },
        &json!({ "kind": "project-on", "branch": { "kind": "checkout", "name": "topic" } }),
    );
    round_trip(
        &EnvironmentSpec::ProjectOn {
            branch: ProjectBranch::New {
                base: "main".into(),
            },
        },
        &json!({ "kind": "project-on", "branch": { "kind": "new", "base": "main" } }),
    );
}

#[test]
fn turn_ended_event() {
    round_trip(
        &Event {
            thread_id: ThreadId("thr_1".into()),
            seq: 7,
            at: Timestamp(1_000),
            kind: EventKind::TurnEnded {
                outcome: TurnOutcome::Interrupted,
                error: None,
            },
        },
        &json!({
            "threadId": "thr_1",
            "seq": 7,
            "at": 1000,
            "type": "turn.ended",
            "data": { "outcome": "interrupted", "error": null },
        }),
    );
}

#[test]
fn bare_event_has_no_data() {
    round_trip(
        &Event {
            thread_id: ThreadId("thr_1".into()),
            seq: 1,
            at: Timestamp(0),
            kind: EventKind::Idle,
        },
        &json!({ "threadId": "thr_1", "seq": 1, "at": 0, "type": "idle" }),
    );
}

#[test]
fn a_branch_slug_comes_from_the_title() {
    assert_eq!(branch_slug("Review PR #1936"), "review-pr-1936");
    assert_eq!(branch_slug("..."), "");
}

#[test]
fn thread_unread_when_attention_is_newer_than_read() {
    let wire = json!({
        "id": "thr_1", "projectId": "prj_1", "environmentId": null, "title": "t", "titleLocked": false, "quiet": false, "notify": "default",
        "provider": "claude-code", "link": "terminal", "status": "idle", "visibility": "visible",
        "parentThreadId": null, "lifecycleOwnerThreadId": null, "sectionId": null,
        "pinned": false, "lastReadAt": 5, "latestAttentionAt": 5, "mark": "none", "archivedAt": null,
        "createdAt": 1, "updatedAt": 5,
    });
    let mut thread: Thread = serde_json::from_value(wire.clone()).unwrap();
    round_trip(&thread, &wire);
    assert!(!thread.unread());
    thread.latest_attention_at = Timestamp(6);
    assert!(thread.unread());
    thread.last_read_at = None;
    assert!(thread.unread());
}

#[test]
fn wait_event_op() {
    round_trip(
        &Op::Thread(ThreadOp::WaitEvent {
            id: ThreadId("thr_1".into()),
            kind: "turn.ended".into(),
            after_seq: Some(3),
            timeout_ms: 5_000,
        }),
        &json!({ "thread": { "wait-event": {
            "id": "thr_1", "kind": "turn.ended", "afterSeq": 3,             "timeoutMs": 5000,
        }}}),
    );
}

#[test]
fn ask_op() {
    round_trip(
        &Op::Thread(ThreadOp::Ask {
            id: ThreadId("thr_1".into()),
            title: "Ship it?".into(),
            options: vec![
                InteractionOption {
                    id: "yes".into(),
                    label: "Yes".into(),
                    description: None,
                    role: None,
                },
                InteractionOption {
                    id: "no".into(),
                    label: "No".into(),
                    description: None,
                    role: None,
                },
            ],
            describe: Vec::new(),
            other: false,
            fields: None,
        }),
        &json!({ "thread": { "ask": {
            "id": "thr_1",
            "title": "Ship it?",
            "options": [
                { "id": "yes", "label": "Yes" },
                { "id": "no", "label": "No" },
            ],
            "describe": [],
            "other": false,
        }}}),
    );
}

#[test]
fn wait_op() {
    round_trip(
        &Op::Thread(ThreadOp::Wait {
            id: ThreadId("thr_1".into()),
            timeout_ms: 5_000,
        }),
        &json!({ "thread": { "wait": {
            "id": "thr_1", "timeoutMs": 5000,
        }}}),
    );
}

#[test]
fn error_wire() {
    let error = OpError::NotFound("thread thr_1 not found".into());
    let wire = json!({ "error": { "kind": "not-found", "message": "thread thr_1 not found" } });
    assert_eq!(serde_json::to_value(&error).unwrap(), wire);
    assert_eq!(serde_json::from_value::<OpError>(wire).unwrap(), error);
    let hinted = json!({ "error": {
        "kind": "not-found",
        "message": "thread thr_1 not found",
        "hint": "set KG_THREAD_ID, or pass the id",
    }});
    assert_eq!(serde_json::from_value::<OpError>(hinted).unwrap(), error);
    let stale = OpError::Changed("the rules changed".into());
    assert_eq!(
        serde_json::to_value(&stale).unwrap(),
        json!({ "error": { "kind": "changed", "message": "the rules changed" } })
    );
    assert_eq!(
        serde_json::from_value::<OpError>(serde_json::to_value(&stale).unwrap()).unwrap(),
        stale
    );
    let changed = OpError::SetupChanged("script changed".into());
    let changed_wire = json!({ "error": { "kind": "setup-changed", "message": "script changed" } });
    assert_eq!(serde_json::to_value(&changed).unwrap(), changed_wire);
    assert_eq!(
        serde_json::from_value::<OpError>(changed_wire).unwrap(),
        changed
    );
    let full = OpError::Full("the program is not reading its input".into());
    let full_wire =
        json!({ "error": { "kind": "full", "message": "the program is not reading its input" } });
    assert_eq!(serde_json::to_value(&full).unwrap(), full_wire);
    assert_eq!(serde_json::from_value::<OpError>(full_wire).unwrap(), full);
    let conflict = OpError::Conflict("NewThread".into());
    let conflict_wire = json!({ "error": { "kind": "conflict", "message": "NewThread" } });
    assert_eq!(serde_json::to_value(&conflict).unwrap(), conflict_wire);
    assert_eq!(
        serde_json::from_value::<OpError>(conflict_wire).unwrap(),
        conflict
    );
    assert!(
        serde_json::from_value::<OpError>(json!({ "error": { "kind": "odd", "message": "" } }))
            .is_err()
    );
    let plain = serde_json::to_value(OpError::Invalid("nope".into())).unwrap();
    assert!(plain["error"].get("hint").is_none());
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&invalid_json("nope", "")).unwrap(),
        plain
    );
    let with_hint = serde_json::from_str::<serde_json::Value>(&invalid_json(
        "nope",
        "set KG_THREAD_ID, or pass the id",
    ))
    .unwrap();
    assert_eq!(
        with_hint["error"]["hint"],
        "set KG_THREAD_ID, or pass the id"
    );
    assert!(with_hint.get("ok").is_none());
    let done = serde_json::to_value(OpResult::Done).unwrap();
    assert!(done.get("ok").is_none());
    assert!(done.get("hint").is_none());
}

#[test]
fn wait_outcome_wire() {
    for (outcome, wire) in [
        (WaitOutcome::Waiting, "waiting"),
        (WaitOutcome::Exited, "exited"),
        (WaitOutcome::Failed, "failed"),
        (WaitOutcome::NotBusy, "not-busy"),
        (WaitOutcome::Timeout, "timeout"),
    ] {
        round_trip(&outcome, &json!(wire));
        assert_eq!(outcome.to_string(), wire);
    }
    let wait = OpResult::Wait(WaitOutcome::NotBusy);
    assert_eq!(
        serde_json::to_value(&wait).unwrap(),
        json!({ "wait": "not-busy" })
    );
    assert_eq!(
        serde_json::from_value::<OpResult>(json!({ "wait": "not-busy" })).unwrap(),
        wait
    );
}

#[test]
fn plugin_use_op() {
    round_trip(
        &Op::Plugin(PluginOp::Use {
            slot: crate::Slot::Review,
            id: crate::SlotChoice::Kagan,
            thread_id: None,
        }),
        &json!({ "plugin": { "use": { "slot": "review", "id": "kagan", "threadId": null }}}),
    );
}

#[test]
fn a_slot_choice_is_kagan_or_a_plugin_id() {
    use crate::SlotChoice;
    assert_eq!("kagan".parse::<SlotChoice>(), Ok(SlotChoice::Kagan));
    assert_eq!(
        "dev.example.list".parse::<SlotChoice>(),
        Ok(SlotChoice::Plugin(PluginId("dev.example.list".into())))
    );
    for bad in ["../../outside", "a.b-", "single", "Dev.Example", ""] {
        assert!(bad.parse::<SlotChoice>().is_err(), "{bad}");
    }
}

#[test]
fn a_config_value_never_shows_in_a_debug_print() {
    let op = Op::Plugin(PluginOp::Config {
        id: PluginId("dev.kagan.linear".into()),
        op: ConfigOp::Set {
            key: "token".into(),
            value: Some(json!("lin_api_debug")),
        },
        thread_id: None,
    });
    let printed = format!("{op:?}");
    assert!(
        printed.contains("token") && printed.contains("<hidden>"),
        "{printed}"
    );
    assert!(!printed.contains("lin_api_debug"), "{printed}");
}

#[test]
fn plugin_config_op() {
    round_trip(
        &Op::Plugin(PluginOp::Config {
            id: PluginId("dev.kagan.vocodr".into()),
            op: ConfigOp::Set {
                key: "sounds".into(),
                value: Some(json!(false)),
            },
            thread_id: Some(ThreadId("thr_1".into())),
        }),
        &json!({ "plugin": { "config": {
            "id": "dev.kagan.vocodr", "op": { "set": { "key": "sounds", "value": false } },
            "threadId": "thr_1",
        }}}),
    );
}

#[test]
fn tool_results() {
    round_trip(
        &OpResult::Tools {
            instructions: None,
            tools: vec![AgentTool {
                name: "editor_open".into(),
                description: "Open a file".into(),
                input_schema: json!({ "type": "object" }),
            }],
        },
        &json!({ "tools": { "instructions": null, "tools": [
            { "name": "editor_open", "description": "Open a file", "inputSchema": { "type": "object" } },
        ]}}),
    );
    round_trip(
        &OpResult::ToolReply {
            text: "opened".into(),
            is_error: false,
        },
        &json!({ "tool-reply": { "text": "opened", "isError": false } }),
    );
}

#[test]
fn answers_are_not_operations() {
    let value = json!({ "thread": { "answer": {
        "id": "thr_1", "interactionId": "int_1", "optionId": "allow",
    }}});
    assert!(serde_json::from_value::<Op>(value).is_err());
}

#[test]
fn an_approval_detail_from_before_the_command_still_reads() {
    round_trip(
        &ApprovalDetail {
            source: Some("From a folder on this computer.".into()),
            path: Some("/private/tmp/kagan-demo/demo".into()),
            powers: vec!["writes to your clipboard".into()],
            caution: Some("No index you added lives at github.com/acme.".into()),
            command: None,
        },
        &json!({
            "source": "From a folder on this computer.",
            "path": "/private/tmp/kagan-demo/demo",
            "powers": ["writes to your clipboard"],
            "caution": "No index you added lives at github.com/acme.",
        }),
    );
}

#[test]
fn interactions_result() {
    round_trip(
        &OpResult::Interactions(vec![PendingInteraction {
            id: PendingInteractionId("int_1".into()),
            thread_id: ThreadId("thr_1".into()),
            title: "Run cargo test?".into(),
            options: vec![InteractionOption {
                id: "allow-once".into(),
                label: "Allow once".into(),
                description: None,
                role: None,
            }],
            fields: None,
            detail: None,
            other: false,
            created_at: Timestamp(5),
        }]),
        &json!({ "interactions": [{
            "id": "int_1",
            "threadId": "thr_1",
            "title": "Run cargo test?",
            "options": [{ "id": "allow-once", "label": "Allow once" }],
            "createdAt": 5,
        }]}),
    );
}

#[test]
fn a_fresh_theme_setting_is_night_engraving_in_system_mode() {
    use crate::{Appearance, ThemeSettings};
    assert_eq!(
        ThemeSettings::default(),
        ThemeSettings {
            theme: "night".into(),
            mode: Appearance::System,
        }
    );
}

#[test]
fn theme_settings_are_typed_and_theme_ids_cannot_escape_the_catalog() {
    use crate::{Appearance, ThemeOp, ThemeSettings, valid_theme_id};
    round_trip(
        &Op::Theme(ThemeOp::Set {
            theme: "ocean".into(),
            mode: Appearance::Light,
        }),
        &json!({ "theme": { "set": { "theme": "ocean", "mode": "light" } } }),
    );
    round_trip(
        &OpResult::Theme(ThemeSettings {
            theme: "fjord".into(),
            mode: Appearance::Dark,
        }),
        &json!({ "theme": { "theme": "fjord", "mode": "dark" } }),
    );
    assert!(valid_theme_id("ocean-2"));
    for id in ["", "../ocean", "a/b", "a\\b", "Ocean", ".", "ocean.json"] {
        assert!(!valid_theme_id(id), "{id}");
    }
    assert!(
        serde_json::from_value::<ThemeSettings>(json!({"theme":"fjord","mode":"sepia"})).is_err()
    );
}

#[test]
fn theme_cli_parses_modes_and_rejects_paths() {
    use clap::Parser;
    #[derive(Parser)]
    struct Cli {
        #[command(subcommand)]
        op: Op,
    }
    assert_eq!(
        Cli::try_parse_from(["kg", "theme", "set", "ocean", "light"])
            .unwrap()
            .op,
        Op::Theme(crate::ThemeOp::Set {
            theme: "ocean".into(),
            mode: crate::Appearance::Light
        })
    );
    assert!(Cli::try_parse_from(["kg", "theme", "set", "../ocean", "light"]).is_err());
    assert!(Cli::try_parse_from(["kg", "theme", "set", "ocean", "sepia"]).is_err());
    assert_eq!(
        Cli::try_parse_from(["kg", "theme", "set", "dev.kagan.example/midnight", "dark"])
            .unwrap()
            .op,
        Op::Theme(crate::ThemeOp::Set {
            theme: "dev.kagan.example/midnight".into(),
            mode: crate::Appearance::Dark
        })
    );
    assert_eq!(
        Cli::try_parse_from([
            "kg",
            "theme",
            "new",
            "mine",
            "--from",
            "dev.kagan.example/midnight"
        ])
        .unwrap()
        .op,
        Op::Theme(crate::ThemeOp::New {
            id: "mine".into(),
            from: Some("dev.kagan.example/midnight".into()),
        })
    );
    assert!(Cli::try_parse_from(["kg", "theme", "new", "dev.kagan.example/mine"]).is_err());
}

#[test]
fn a_theme_without_a_look_keeps_the_default_density_and_type() {
    let file = crate::ThemeFile::parse(theme_file("").as_bytes()).unwrap();
    let look = file.look;
    assert_eq!(look, crate::Look::default());
    assert_eq!(
        [
            look.type_sizes.caption,
            look.type_sizes.body,
            look.type_sizes.title,
            look.type_sizes.display,
            look.type_sizes.mono,
        ],
        [11, 13, 15, 28, 12]
    );
    assert_eq!(look.radius.radius, 8);
    assert_eq!(
        [
            look.space.xs,
            look.space.sm,
            look.space.md,
            look.space.lg,
            look.space.xl,
            look.space.xxl,
        ],
        [4, 8, 12, 16, 24, 32]
    );
    assert_eq!((look.row, look.control), (28, 24));
}

#[test]
fn a_theme_can_set_its_own_density_and_type() {
    let look = r#","look":{
        "space":{"xs":2,"sm":6,"md":10,"lg":14,"xl":20,"xxl":28},
        "radius":{"radius":2},
        "type":{"caption":10,"body":12,"title":14,"display":24,"mono":11},
        "row":24,"control":20
    }"#;
    let file = crate::ThemeFile::parse(theme_file(look).as_bytes()).unwrap();
    assert_eq!(
        [
            file.look.type_sizes.caption,
            file.look.type_sizes.body,
            file.look.type_sizes.title,
            file.look.type_sizes.display,
            file.look.type_sizes.mono,
        ],
        [10, 12, 14, 24, 11]
    );
    assert_eq!(file.look.radius.radius, 2);
    assert_eq!(file.look.space.sm, 6);
    assert_eq!((file.look.row, file.look.control), (24, 20));
    assert_eq!(
        serde_json::to_value(&file).unwrap()["look"]["type"]["body"],
        12
    );
}

#[test]
fn a_partial_look_keeps_every_other_default() {
    let file = crate::ThemeFile::parse(theme_file(r#","look":{"row":24}"#).as_bytes()).unwrap();
    let look = file.look;
    assert_eq!(look.row, 24);
    assert_eq!(look.control, crate::Look::default().control);
    assert_eq!(look.space, crate::Space::default());
    assert_eq!(look.radius, crate::Radius::default());
    assert_eq!(look.type_sizes, crate::TypeSizes::default());
    assert_eq!(serde_json::to_value(&file).unwrap()["look"]["row"], 24);
}

#[test]
fn an_unknown_field_inside_a_look_group_is_refused() {
    for field in [
        r#""space":{"tiny":2}"#,
        r#""radius":{"xl":8}"#,
        r#""type":{"link":12}"#,
    ] {
        let error =
            crate::ThemeFile::parse(theme_file(&format!(r#","look":{{{field}}}"#)).as_bytes())
                .unwrap_err()
                .to_string();
        assert!(error.contains("unknown field"), "{field}: {error}");
    }
}

#[test]
fn a_look_value_that_is_not_a_whole_number_is_refused() {
    for (group, value) in [("row", "24.5"), ("row", "-1"), ("type", r#"{"body":null}"#)] {
        let look = format!(r#","look":{{"{group}":{value}}}"#);
        let error = crate::ThemeFile::parse(theme_file(&look).as_bytes())
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("invalid type") || error.contains("invalid value"),
            "{value}: {error}"
        );
    }
}

#[test]
fn a_look_value_outside_its_range_is_refused_with_its_field() {
    for (look, field, min, max) in [
        (r#","look":{"row":0}"#, "look.row", 16, 64),
        (r#","look":{"control":65535}"#, "look.control", 16, 64),
        (r#","look":{"type":{"body":7}}"#, "look.type.body", 8, 48),
        (r#","look":{"type":{"title":49}}"#, "look.type.title", 8, 48),
        (r#","look":{"space":{"xs":65}}"#, "look.space.xs", 0, 64),
        (
            r#","look":{"radius":{"radius":33}}"#,
            "look.radius.radius",
            0,
            32,
        ),
    ] {
        let error = crate::ThemeFile::parse(theme_file(look).as_bytes())
            .unwrap_err()
            .to_string();
        assert!(
            error.contains(field)
                && error.contains(&min.to_string())
                && error.contains(&max.to_string()),
            "{look}: {error}"
        );
    }
    for look in [
        r#","look":{"row":16}"#,
        r#","look":{"control":64}"#,
        r#","look":{"space":{"xs":0}}"#,
        r#","look":{"radius":{"radius":32}}"#,
        r#","look":{"type":{"body":8}}"#,
        r#","look":{"type":{"title":48}}"#,
    ] {
        assert!(
            crate::ThemeFile::parse(theme_file(look).as_bytes()).is_ok(),
            "{look} is on the edge of its range"
        );
    }
}

#[test]
fn a_look_field_this_version_does_not_know_is_refused() {
    let error = crate::ThemeFile::parse(theme_file(r#","look":{"shadow":4}"#).as_bytes())
        .unwrap_err()
        .to_string();
    assert!(error.contains("unknown field"), "{error}");
}

#[test]
fn selection_defaults_to_the_accent_and_input_to_the_line_color() {
    let file = crate::ThemeFile::parse(theme_file("").as_bytes()).unwrap();
    assert_eq!(file.light.selection(), file.light.accent);
    assert_eq!(file.light.input(), file.light.line);
    assert_eq!(file.light.selection, None);
    assert_eq!(file.light.input, None);

    let palette = r##"{
        "bg": "#ffffff", "surface": "#eeeeee", "raised": "#dddddd",
        "ink": "#111111", "muted": "#555555", "line": "#cccccc",
        "accent": "#aa0000", "primaryForeground": "#ffffff",
        "working": "#0000aa", "needs": "#aa8800", "failed": "#aa0000",
        "idle": "#777777", "selection": "#112233", "input": "#445566"
    }"##;
    let text = format!(r#"{{"name":"Test","light":{palette},"dark":{palette}}}"#);
    let file = crate::ThemeFile::parse(text.as_bytes()).unwrap();
    assert_eq!(file.light.selection(), crate::Color::new(0x11_2233));
    assert_eq!(file.light.input(), crate::Color::new(0x44_5566));
}

#[test]
fn a_theme_color_holds_only_rgb() {
    let color = crate::Color::new(0x1ff_ffff);
    assert_eq!(color.rgb(), 0xff_ffff);
    assert_eq!(color.hex(), "#ffffff");
}

fn theme_file(highlight: &str) -> String {
    let palette = r##"{
        "bg": "#ffffff", "surface": "#eeeeee", "raised": "#dddddd",
        "ink": "#111111", "muted": "#555555", "line": "#cccccc",
        "accent": "#aa0000", "primaryForeground": "#ffffff",
        "working": "#0000aa", "needs": "#aa8800", "failed": "#aa0000",
        "idle": "#777777"
    }"##;
    format!(r#"{{"name":"Test","light":{palette},"dark":{palette}{highlight}}}"#)
}

#[test]
fn a_theme_can_carry_syntax_colors_per_mode() {
    let light = r##"{"name":"Light ink","appearance":"light","style":{
        "syntax":{"keyword":{"color":"#112233"},"comment":{"color":"#445566","font_style":"italic","font_weight":700}},
        "editor.background":"#ffffff","warning":"#aa8800"}}"##;
    let dark = r##"{"name":"Dark ink","style":{"syntax":{"keyword":{"color":"#aabbcc"}}}}"##;
    let text = theme_file(&format!(
        r#","highlight":{{"light":{light},"dark":{dark}}}"#
    ));
    let file = crate::ThemeFile::parse(text.as_bytes()).unwrap();
    let highlight = file.highlight.as_ref().unwrap();
    assert_eq!(highlight.light.as_ref().unwrap()["name"], "Light ink");
    assert_eq!(highlight.dark.as_ref().unwrap()["name"], "Dark ink");
    assert_eq!(
        serde_json::to_value(&file).unwrap()["highlight"]["dark"]["name"],
        "Dark ink"
    );
}

#[test]
fn a_zed_theme_with_null_fields_parses() {
    let light = r##"{"name":"Zed one light","appearance":"light","style":{
        "syntax":{"attribute":{"color":"#74ade8","font_style":null,"font_weight":null},
                  "keyword":{"color":null}},
        "panel.focused_border":null,"editor.background":"#ffffff"}}"##;
    let text = theme_file(&format!(r#","highlight":{{"light":{light}}}"#));
    let file = crate::ThemeFile::parse(text.as_bytes()).unwrap();
    assert_eq!(
        file.highlight.as_ref().unwrap().light.as_ref().unwrap()["name"],
        "Zed one light"
    );
}

#[test]
fn a_bad_highlight_is_refused_with_its_field() {
    for (highlight, want) in [
        (
            r#","highlight":{"dark":7}"#,
            "highlight.dark must be an object",
        ),
        (
            r#","highlight":{"light":{"style":{"syntax":{}}}}"#,
            "highlight.light.name must be a string",
        ),
        (
            r#","highlight":{"dark":{"name":"d","appearance":"sepia","style":{"syntax":{}}}}"#,
            "highlight.dark.appearance",
        ),
        (
            r#","highlight":{"dark":{"name":"d","style":{}}}"#,
            "highlight.dark.style.syntax must be an object",
        ),
        (
            r#","highlight":{"dark":{"name":"d","style":{"syntax":{"keyword":{"color":"nope"}}}}}"#,
            "highlight.dark.style.syntax.keyword.color",
        ),
        (
            r#","highlight":{"dark":{"name":"d","style":{"syntax":{"keyword":{"font_weight":750}}}}}"#,
            "highlight.dark.style.syntax.keyword.font_weight",
        ),
        (
            r#","highlight":{"dark":{"name":"d","style":{"syntax":{},"error":4}}}"#,
            "highlight.dark.style.error",
        ),
        (
            r#","highlight":{"dark":{"name":"d","style":{"syntax":{}}},"other":1}"#,
            "unknown field",
        ),
    ] {
        let error = crate::ThemeFile::parse(theme_file(highlight).as_bytes())
            .unwrap_err()
            .to_string();
        assert!(error.contains(want), "{highlight}: {error}");
    }
}

#[test]
fn a_plugin_theme_is_named_by_its_plugin() {
    for id in ["ocean", "dev.kagan.example/midnight", "a.b/c-2"] {
        assert!(crate::valid_theme_choice(id), "{id}");
    }
    for id in [
        "",
        "example/midnight",
        "dev.kagan.example/",
        "/midnight",
        "dev..x/m",
        "a.b/c/d",
        "a.b/../c",
        "Dev.x/m",
        "-a.b-/x",
    ] {
        assert!(!crate::valid_theme_choice(id), "{id}");
    }
}

#[test]
fn event_type_names_match_the_wire_tag() {
    use crate::Role;
    let kinds = [
        EventKind::Created,
        EventKind::Started,
        EventKind::Exited {
            code: None,
            signal: None,
        },
        EventKind::Stopped,
        EventKind::Idle,
        EventKind::Waiting,
        EventKind::Failed { error: None },
        EventKind::Archived,
        EventKind::Unarchived,
        EventKind::Deleted,
        EventKind::TurnStarted,
        EventKind::TurnEnded {
            outcome: TurnOutcome::Completed,
            error: None,
        },
        EventKind::Message {
            role: Role::Agent,
            text: String::new(),
            message_id: None,
            origin: None,
            attachments: Vec::new(),
        },
        EventKind::Thought {
            text: String::new(),
            message_id: None,
        },
        EventKind::Plan {
            entries: Vec::new(),
        },
        EventKind::Usage { used: 1, size: 2 },
        EventKind::Options {
            options: Vec::new(),
        },
        EventKind::Commands {
            commands: Vec::new(),
        },
        EventKind::Tool(ToolCall {
            id: String::new(),
            name: None,
            kind: None,
            title: None,
            status: None,
            input: None,
            output: None,
            diff: Vec::new(),
            locations: Vec::new(),
            approval: None,
        }),
        EventKind::ToolStarted {
            id: String::new(),
            name: String::new(),
        },
        EventKind::ToolEnded {
            id: String::new(),
            status: crate::ToolOutcome::Ok,
        },
        EventKind::Notice {
            severity: crate::NoticeSeverity::Warning,
            text: String::new(),
        },
        EventKind::Answered {
            title: String::new(),
            option: String::new(),
            fields: std::collections::BTreeMap::new(),
            text: String::new(),
        },
        EventKind::Rewound { before_seq: 1 },
    ];
    for (kind, name) in kinds.iter().zip(TYPES) {
        assert_eq!(kind.type_name(), name);
        assert_eq!(serde_json::to_value(kind).unwrap()["type"], name);
    }
    assert_eq!(kinds.len(), TYPES.len());
}

#[test]
fn live_event_types_are_all_known_types() {
    for live in EventKind::LIVE_TYPES {
        assert!(TYPES.contains(&live), "{live}");
    }
    assert_eq!(EventKind::LIVE_TYPES.len(), TYPES.len());
}

#[test]
fn a_tool_delta_plan_and_usage_read_from_the_wire() {
    round_trip(
        &EventKind::Tool(ToolCall {
            id: "call-1".into(),
            name: Some("read_file".into()),
            kind: Some(crate::ToolKind::Read),
            title: Some("Read file auth.spec.ts".into()),
            status: Some(crate::ToolStatus::Completed),
            input: Some(json!({ "file_path": "auth.spec.ts" })),
            output: Some("line one\nline two".into()),
            diff: vec![crate::ToolDiff {
                path: "auth.spec.ts".into(),
                old: None,
                new: "+ one".into(),
            }],
            locations: vec![crate::ToolLocation {
                path: "auth.spec.ts".into(),
                line: Some(41),
            }],
            approval: None,
        }),
        &json!({"type": "tool", "data": {
            "id": "call-1",
            "name": "read_file",
            "kind": "read",
            "title": "Read file auth.spec.ts",
            "status": "completed",
            "input": { "file_path": "auth.spec.ts" },
            "output": "line one\nline two",
            "diff": [{ "path": "auth.spec.ts", "old": null, "new": "+ one" }],
            "locations": [{ "path": "auth.spec.ts", "line": 41 }]
        }}),
    );
    round_trip(
        &EventKind::Thought {
            text: "look first".into(),
            message_id: Some("m1".into()),
        },
        &json!({"type": "thought", "data": { "text": "look first", "messageId": "m1" }}),
    );
    round_trip(
        &EventKind::Plan {
            entries: vec![
                crate::PlanEntry {
                    text: "Read the test".into(),
                    status: crate::PlanStatus::Completed,
                },
                crate::PlanEntry {
                    text: "Find the race".into(),
                    status: crate::PlanStatus::InProgress,
                },
                crate::PlanEntry {
                    text: "Fix it".into(),
                    status: crate::PlanStatus::Pending,
                },
            ],
        },
        &json!({"type": "plan", "data": { "entries": [
            { "text": "Read the test", "status": "completed" },
            { "text": "Find the race", "status": "in_progress" },
            { "text": "Fix it", "status": "pending" }
        ]}}),
    );
    round_trip(
        &EventKind::Usage {
            used: 12_000,
            size: 200_000,
        },
        &json!({"type": "usage", "data": { "used": 12000, "size": 200_000 }}),
    );
}

#[test]
fn a_tool_delta_writes_only_the_field_it_names() {
    let wire = serde_json::to_value(EventKind::Tool(ToolCall {
        id: "call-1".into(),
        name: None,
        kind: None,
        title: None,
        status: Some(crate::ToolStatus::InProgress),
        input: None,
        output: None,
        diff: Vec::new(),
        locations: Vec::new(),
        approval: None,
    }))
    .unwrap();
    assert_eq!(
        wire,
        json!({"type": "tool", "data": { "id": "call-1", "status": "in_progress" }})
    );
}

#[test]
fn tool_events_are_live_and_an_old_tool_row_still_reads() {
    for live in ["tool", "tool.started", "tool.ended"] {
        assert!(EventKind::LIVE_TYPES.contains(&live), "{live}");
    }
    let old: EventKind = serde_json::from_value(json!({
        "type": "tool",
        "data": { "id": "tool_1", "status": "completed" }
    }))
    .unwrap();
    assert_eq!(
        old,
        EventKind::Tool(ToolCall {
            id: "tool_1".into(),
            name: None,
            kind: None,
            title: None,
            status: Some(crate::ToolStatus::Completed),
            input: None,
            output: None,
            diff: Vec::new(),
            locations: Vec::new(),
            approval: None,
        })
    );
    let started: EventKind = serde_json::from_value(json!({
        "type": "tool.started",
        "data": { "id": "tool_1", "name": "editor_open" }
    }))
    .unwrap();
    assert_eq!(
        started,
        EventKind::ToolStarted {
            id: "tool_1".into(),
            name: "editor_open".into(),
        }
    );
    let ended: EventKind = serde_json::from_value(json!({
        "type": "tool.ended",
        "data": { "id": "tool_1", "status": "error" }
    }))
    .unwrap();
    assert_eq!(
        ended,
        EventKind::ToolEnded {
            id: "tool_1".into(),
            status: crate::ToolOutcome::Error,
        }
    );
}

#[test]
fn every_platform_keeps_the_same_effective_bindings() {
    use crate::{KeyPlatform, SHORTCUTS, default_chord};
    let chord = |name, platform| default_chord(name, platform).expect("a built-in shortcut");
    for shortcut in SHORTCUTS {
        assert_eq!(
            chord(shortcut.name, KeyPlatform::Windows),
            chord(shortcut.name, KeyPlatform::Linux),
            "{}",
            shortcut.name
        );
    }
    for (name, mac, other) in [
        ("NewThread", "secondary-n", "ctrl-shift-n"),
        (
            "ArchiveThread",
            "secondary-shift-backspace",
            "ctrl-shift-backspace",
        ),
        ("NextThreadNeedingYou", "secondary-shift-j", "ctrl-shift-j"),
        (
            "PreviousThreadNeedingYou",
            "secondary-shift-k",
            "ctrl-shift-h",
        ),
        ("NextThread", "ctrl-tab", "ctrl-tab"),
        ("PreviousThread", "ctrl-shift-tab", "ctrl-shift-tab"),
        ("NextTerminal", "secondary-shift-]", "ctrl-pagedown"),
        ("PreviousTerminal", "secondary-shift-[", "ctrl-pageup"),
        ("OpenCommandList", "secondary-shift-p", "ctrl-shift-p"),
        ("TogglePinned", "secondary-shift-d", "ctrl-shift-d"),
        ("SearchThreads", "secondary-shift-f", "ctrl-shift-f"),
        ("ToggleActivityLog", "secondary-shift-y", "ctrl-shift-y"),
        ("AddProject", "secondary-shift-a", "ctrl-shift-a"),
        ("PrevMatch", "secondary-shift-g", "ctrl-shift-g"),
        ("RenameThread", "f2", "f2"),
        ("FocusTerminal", "ctrl-`", "ctrl-`"),
        ("SendChat", "secondary-enter", "ctrl-enter"),
        ("SendReview", "secondary-enter", "ctrl-enter"),
        ("NextHunk", "alt-]", "f8"),
        ("PrevHunk", "alt-[", "shift-f8"),
        ("OpenSkills", "secondary-alt-k", "ctrl-shift-k k"),
        ("OpenSettings", "secondary-,", "ctrl-,"),
        ("StopThread", "secondary-.", "ctrl-."),
        ("Thread3", "secondary-3", "ctrl-3"),
        ("Bigger", "secondary-=", "ctrl-shift-up"),
        ("Smaller", "secondary--", "ctrl-shift-down"),
    ] {
        assert_eq!(chord(name, KeyPlatform::Mac), mac, "{name}");
        assert_eq!(chord(name, KeyPlatform::Windows), other, "{name}");
    }
}

// The modifier words a chord starts with, in order, so a test can judge one keystroke.
fn modifiers_of(key: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = key;
    while let Some((head, tail)) = rest.split_once('-')
        && matches!(
            head,
            "primary" | "secondary" | "ctrl" | "shift" | "alt" | "cmd"
        )
    {
        found.push(head);
        rest = tail;
    }
    found
}

fn key_of(chord: &str) -> &str {
    let modifiers = modifiers_of(chord);
    let mut rest = chord;
    for _ in &modifiers {
        rest = rest.split_once('-').map_or(rest, |(_, tail)| tail);
    }
    rest
}

#[test]
fn no_default_off_macos_needs_three_modifiers() {
    default_off_macos_keys(|name, platform, chord, key| {
        let modifiers = modifiers_of(key);
        assert!(
            !(modifiers.contains(&"ctrl")
                && modifiers.contains(&"shift")
                && modifiers.contains(&"alt")),
            "{name} needs three modifiers on {platform:?}: {chord}"
        );
    });
}

#[test]
fn no_default_off_macos_is_a_windows_or_super_chord() {
    default_off_macos_keys(|name, platform, chord, key| {
        assert!(
            !modifiers_of(key).contains(&"cmd"),
            "{name} is a platform key on {platform:?}: {chord}"
        );
    });
}

#[test]
fn no_default_off_macos_needs_layout_dependent_punctuation() {
    default_off_macos_keys(|name, platform, chord, key| {
        let key = key_of(key);
        assert!(
            !matches!(key, "[" | "]" | "="),
            "{name} needs a layout key on {platform:?}: {chord}"
        );
        // The right sidebar keeps the backslash: it is macOS's own chord, and the F6 /
        // section keys reach the panel where a layout needs AltGr to type it.
        assert!(
            key != "\\" || name == "ToggleRightSidebar",
            "{name} takes the backslash on {platform:?}: {chord}"
        );
    });
}

#[test]
fn the_bare_control_window_keys_are_the_ones_a_terminal_ignores() {
    use crate::{KeyPlatform, SHORTCUTS, ShortcutScope, default_chord};
    let mut bare: Vec<String> = SHORTCUTS
        .iter()
        .filter(|shortcut| shortcut.scope == ShortcutScope::Window)
        .filter_map(|shortcut| default_chord(shortcut.name, KeyPlatform::Linux))
        .filter_map(|chord| chord.split_whitespace().next().map(str::to_owned))
        .filter(|key| {
            let modifiers = modifiers_of(key);
            modifiers.contains(&"ctrl")
                && !modifiers.contains(&"shift")
                && !modifiers.contains(&"alt")
        })
        .collect();
    bare.sort_unstable();
    bare.dedup();
    assert_eq!(
        bare,
        [
            "ctrl-,",
            "ctrl-.",
            "ctrl-1",
            "ctrl-2",
            "ctrl-3",
            "ctrl-4",
            "ctrl-5",
            "ctrl-6",
            "ctrl-7",
            "ctrl-8",
            "ctrl-9",
            "ctrl-`",
            "ctrl-pagedown",
            "ctrl-pageup",
            "ctrl-tab"
        ],
        "a window default takes a key the terminal program may read"
    );
}

#[test]
fn no_two_default_shortcuts_share_a_key_on_any_platform() {
    use crate::{FIXED_KEYS, KeyPlatform, SHORTCUTS, default_chord};
    fn keys(chord: &str) -> (Vec<&str>, &str) {
        let mut modifiers = Vec::new();
        let mut rest = chord;
        while let Some((modifier, key)) = rest.split_once('-')
            && !key.is_empty()
            && ["secondary", "ctrl", "shift", "alt", "cmd"].contains(&modifier)
        {
            modifiers.push(modifier);
            rest = key;
        }
        modifiers.sort_unstable();
        (modifiers, rest)
    }
    for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
        let chords: Vec<_> = SHORTCUTS
            .iter()
            .filter_map(|shortcut| {
                let chord = default_chord(shortcut.name, platform)?;
                (!chord.is_empty()).then_some((shortcut.name, chord, shortcut.scope))
            })
            .chain(FIXED_KEYS.iter().filter_map(|key| {
                let chord = key.chord(platform);
                (!chord.is_empty()).then_some((
                    key.name,
                    chord.to_owned(),
                    crate::ShortcutScope::Window,
                ))
            }))
            .collect();
        let duplicate = chords
            .iter()
            .enumerate()
            .find_map(|(at, (name, chord, scope))| {
                chords[at + 1..]
                    .iter()
                    .find_map(|(other, other_chord, other_scope)| {
                        (name != other
                            && scope.context() == other_scope.context()
                            && keys(chord) == keys(other_chord))
                        .then_some(((*name, *scope), (*other, *other_scope)))
                    })
            });
        assert!(
            duplicate.is_none(),
            "duplicate shortcut on {platform:?}: {duplicate:?}"
        );
    }
}

#[test]
fn archive_span_counts_the_visible_unarchived_threads_that_leave() {
    use crate::archive_span;
    let owner = sample("thr_owner", None, Visibility::Visible, None);
    let dependent = sample(
        "thr_dep",
        Some(ThreadId("thr_owner".into())),
        Visibility::Visible,
        None,
    );
    let hidden = sample(
        "thr_hidden",
        Some(ThreadId("thr_owner".into())),
        Visibility::Hidden,
        None,
    );
    let under_hidden = sample(
        "thr_under_hidden",
        Some(ThreadId("thr_hidden".into())),
        Visibility::Visible,
        None,
    );
    let archived = sample(
        "thr_archived",
        Some(ThreadId("thr_owner".into())),
        Visibility::Visible,
        Some(Timestamp(1)),
    );
    let under_archived = sample(
        "thr_under_archived",
        Some(ThreadId("thr_archived".into())),
        Visibility::Visible,
        None,
    );
    let child = {
        let mut thread = sample("thr_child", None, Visibility::Visible, None);
        thread.parent_thread_id = Some(ThreadId("thr_owner".into()));
        thread
    };
    let threads = [
        owner,
        dependent,
        hidden,
        under_hidden,
        archived,
        under_archived,
        child,
    ];
    assert_eq!(archive_span(&threads, &ThreadId("thr_owner".into())), 4);
}

fn sample(
    id: &str,
    owner: Option<ThreadId>,
    visibility: Visibility,
    archived_at: Option<Timestamp>,
) -> Thread {
    Thread {
        link: crate::Link::Terminal,
        id: ThreadId(id.into()),
        project_id: crate::ProjectId("proj".into()),
        environment_id: None,
        title: id.into(),
        title_locked: false,
        provider: String::new(),
        status: ThreadStatus::Idle,
        visibility,
        parent_thread_id: None,
        quiet: false,
        notify: crate::ThreadNotify::Default,
        lifecycle_owner_thread_id: owner,
        section_id: None,
        pinned: false,
        last_read_at: None,
        latest_attention_at: Timestamp(0),
        mark: crate::ThreadMark::None,
        archived_at,
        created_at: Timestamp(0),
        updated_at: Timestamp(0),
    }
}

#[test]
fn a_stop_rejects_a_thread_id_with_a_space_and_a_run_has_none() {
    let stop = Op::Thread(ThreadOp::Stop {
        id: ThreadId("not plain".into()),
    });
    assert_eq!(
        crate::check(&stop),
        Err("thread id must be a plain identifier".into())
    );
    let run = Op::Thread(ThreadOp::Run(Box::new(run_request(
        crate::Link::Terminal,
        "sh",
    ))));
    assert_eq!(crate::check(&run), Ok(()));
}

#[test]
fn a_run_prompt_reaches_only_a_chat_thread() {
    let run = |link: crate::Link, prompt: Option<&str>, file: Option<&str>| {
        Op::Thread(ThreadOp::Run(Box::new(crate::Run {
            program: if link == crate::Link::Acp {
                "opencode".into()
            } else {
                "sh".into()
            },
            prompt: prompt.map(Into::into),
            prompt_file: file.map(Into::into),
            ..run_request(link, "")
        })))
    };
    assert_eq!(crate::check(&run(crate::Link::Acp, None, None)), Ok(()));
    assert_eq!(
        crate::check(&run(crate::Link::Acp, Some("hi"), None)),
        Ok(())
    );
    assert_eq!(
        crate::check(&run(crate::Link::Terminal, Some("hi"), None)),
        Err("a prompt needs a chat thread; run with --link acp".into())
    );
    assert_eq!(
        crate::check(&run(crate::Link::Acp, Some("hi"), Some("notes.txt"))),
        Err("pass the prompt or --prompt-file, not both".into())
    );
    assert_eq!(
        crate::check(&run(crate::Link::Acp, None, Some("notes.txt"))),
        Err("send the text, not a path".into())
    );
    assert_eq!(
        crate::check(&run(crate::Link::Acp, Some("  "), None)),
        Err("a prompt needs text".into())
    );
    assert_eq!(
        crate::check(&run(
            crate::Link::Acp,
            Some(&"x".repeat(crate::TEXT_MAX + 1)),
            None
        )),
        Err(format!("text is over {} MiB", crate::TEXT_MAX >> 20).into())
    );
}

#[test]
fn a_run_names_each_of_its_own_options_once_and_only_on_a_chat_thread() {
    let run = |link: crate::Link, options: Vec<crate::OptionChoice>| {
        Op::Thread(ThreadOp::Run(Box::new(crate::Run {
            program: if link == crate::Link::Acp {
                "opencode".into()
            } else {
                "sh".into()
            },
            options,
            ..run_request(link, "")
        })))
    };
    let choice = |id: &str, value: &str| crate::OptionChoice {
        id: id.into(),
        value: value.into(),
    };
    assert_eq!(
        crate::check(&run(
            crate::Link::Acp,
            vec![choice("model", "opus"), choice("effort", "high")]
        )),
        Ok(())
    );
    assert_eq!(
        crate::check(&run(crate::Link::Terminal, vec![choice("model", "opus")])),
        Err(
            "options belong to a chat agent; a terminal thread sets them in its program line"
                .into()
        )
    );
    assert_eq!(
        crate::check(&run(
            crate::Link::Acp,
            vec![choice("model", "opus"), choice("model", "sonnet")]
        )),
        Err("--option model is set twice".into())
    );
    assert_eq!(
        crate::check(&run(crate::Link::Acp, vec![choice("model", " ")])),
        Err("an option needs a name and a value".into())
    );
}

#[test]
fn an_acp_run_accepts_any_program_and_core_resolves_it() {
    let acp = |program: &str| {
        Op::Thread(ThreadOp::Run(Box::new(run_request(
            crate::Link::Acp,
            program,
        ))))
    };
    assert_eq!(crate::check(&acp("opencode")), Ok(()));
    assert_eq!(crate::check(&acp("/opt/bin/opencode --model fast")), Ok(()));
    assert_eq!(
        crate::check(&acp("agy --model gemini-4-neon-medium")),
        Ok(())
    );
    assert_eq!(crate::check(&acp("bash")), Ok(()));
    let command = |line: &str| crate::chat_command(line).map(|command| command.program);
    let args = |line: &str| crate::chat_command(line).map(|command| command.args);
    let protocol = |line: &str| crate::chat_command(line).map(|command| command.protocol);
    assert_eq!(command("opencode"), Some("opencode"));
    assert_eq!(args("opencode"), Some(&["acp"][..]));
    assert_eq!(
        command("/usr/local/bin/opencode --model x"),
        Some("opencode")
    );
    assert_eq!(command("claude --model sonnet"), Some("npx"));
    assert_eq!(
        args("claude --model sonnet"),
        Some(&["-y", "@agentclientprotocol/claude-agent-acp@0.119.0"][..])
    );
    assert_eq!(command("agy"), Some("agy"));
    assert_eq!(args("agy"), Some(&["acp"][..]));
    assert_eq!(
        command("/Users/me/.local/bin/agy --effort medium"),
        Some("agy")
    );
    assert_eq!(command("kimi"), Some("kimi"));
    assert_eq!(command("pi --model llama.cpp/qwen4:low"), Some("pi"));
    assert_eq!(
        args("pi --model llama.cpp/qwen4:low"),
        Some(&["--mode", "rpc"][..])
    );
    assert_eq!(
        protocol("pi --model llama.cpp/qwen4:low"),
        Some(crate::ChatProtocol::PiRpc)
    );
    assert_eq!(command("/opt/bin/pi.exe"), Some("pi"));
    assert_eq!(
        protocol("/opt/bin/pi.exe"),
        Some(crate::ChatProtocol::PiRpc)
    );
    assert_eq!(protocol("opencode"), Some(crate::ChatProtocol::Acp));
    assert_eq!(command("bash"), None);
    assert_eq!(command("'opencode"), None);
}

#[test]
fn gemini_is_not_an_acp_agent() {
    assert_eq!(crate::chat_command("gemini"), None);
    assert_eq!(crate::chat_command("/usr/local/bin/gemini --acp"), None);
}

#[test]
fn every_agent_that_answers_acp_is_a_known_program() {
    assert!(crate::CHAT_COMMANDS.iter().all(|(agent, _)| {
        crate::KNOWN_PROGRAMS
            .iter()
            .any(|(known, _)| known == agent)
    }));
}

#[test]
fn a_thread_and_a_run_carry_their_link_on_the_wire() {
    let thread = crate::Thread {
        link: crate::Link::Acp,
        ..sample("thr_1", None, Visibility::Visible, None)
    };
    let wire = serde_json::to_value(&thread).unwrap();
    assert_eq!(wire["link"], "acp");
    assert_eq!(
        serde_json::from_value::<crate::Thread>(wire).unwrap(),
        thread
    );
    let run = crate::Run {
        project_id: crate::ProjectId("proj".into()),
        environment: EnvironmentSpec::Personal,
        ..run_request(crate::Link::Acp, "opencode")
    };
    round_trip(
        &run,
        &json!({
            "projectId": "proj",
            "program": "opencode",
            "link": "acp",
            "title": null,
            "environment": {"kind": "personal"},
            "visibility": null,
            "parentThreadId": null,
            "quiet": false,
            "lifecycleOwnerThreadId": null,
            "metadata": null,
        }),
    );
}

#[test]
fn input_and_report_stop_at_the_text_cap() {
    let id = ThreadId("thread".into());
    let input = |text: String| {
        crate::check(&Op::Thread(ThreadOp::Input {
            id: id.clone(),
            text,
            terminal: None,
            attachments: Vec::new(),
        }))
    };
    let report = |bytes: usize| {
        crate::check(&Op::Thread(ThreadOp::Report {
            id: id.clone(),
            terminal: None,
            bytes: vec![0; bytes],
        }))
    };
    assert_eq!(input("x".repeat(crate::TEXT_MAX)), Ok(()));
    assert!(input("x".repeat(crate::TEXT_MAX + 1)).is_err());
    assert_eq!(report(crate::TEXT_MAX), Ok(()));
    assert!(report(crate::TEXT_MAX + 1).is_err());
}

#[test]
fn an_attachment_at_the_cap_rides_and_one_past_it_is_refused() {
    let id = ThreadId("thread".into());
    let files = |attachment| {
        crate::check(&Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "look".into(),
            attachments: vec![attachment],
        }))
    };
    let at_cap = Attachment::Image {
        name: "big.png".into(),
        mime_type: "image/png".into(),
        // 35 MiB of bytes, padded once; the cap counts the bytes and not the base64 padding.
        data: format!("{}=", "A".repeat(48_933_547)),
        uri: None,
        size: 0,
    };
    assert_eq!(files(at_cap), Ok(()));
    let over = Attachment::File {
        name: "big.bin".into(),
        uri: "/tmp/big.bin".into(),
        mime_type: Some("application/octet-stream".into()),
        size: crate::ATTACHMENT_MAX_BYTES + 1,
    };
    assert!(
        files(over).is_err_and(|error| error.to_string().contains("big.bin")),
        "the over-cap file is named"
    );
}

#[test]
fn a_uri_backed_image_counts_its_size_and_needs_a_source() {
    let check = |data: &str, uri: Option<&str>, size: u64| {
        crate::check(&Op::Thread(ThreadOp::Input {
            id: ThreadId("thread".into()),
            terminal: None,
            text: "look".into(),
            attachments: vec![Attachment::Image {
                name: "big.png".into(),
                mime_type: "image/png".into(),
                data: data.into(),
                uri: uri.map(str::to_owned),
                size,
            }],
        }))
    };
    assert_eq!(
        check("", Some("/tmp/big.png"), crate::ATTACHMENT_MAX_BYTES),
        Ok(())
    );
    assert!(
        check("", Some("/tmp/big.png"), crate::ATTACHMENT_MAX_BYTES + 1)
            .is_err_and(|error| error.to_string().contains("big.png")),
        "a URI-backed image over the cap is named"
    );
    assert!(
        check("", None, 0).is_err(),
        "an image with neither data nor a path is refused"
    );
    assert!(
        check("", Some("   "), 0).is_err(),
        "an image with a blank path is refused"
    );
}

#[test]
fn a_legacy_image_without_size_still_deserializes() {
    let stored = json!({
        "kind": "image",
        "name": "a.png",
        "mimeType": "image/png",
        "data": "AA=="
    });
    assert_eq!(
        serde_json::from_value::<Attachment>(stored).unwrap(),
        Attachment::Image {
            name: "a.png".into(),
            mime_type: "image/png".into(),
            data: "AA==".into(),
            uri: None,
            size: 0,
        }
    );
}

#[test]
fn a_message_takes_ten_files_and_refuses_an_eleventh() {
    let id = ThreadId("thread".into());
    let files = |count: usize| {
        crate::check(&Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "look".into(),
            attachments: (0..count)
                .map(|index| Attachment::File {
                    name: format!("{index}.txt"),
                    uri: format!("/tmp/{index}.txt"),
                    mime_type: Some("text/plain".into()),
                    size: 1,
                })
                .collect(),
        }))
    };
    assert_eq!(files(crate::ATTACHMENT_LIMIT), Ok(()));
    assert!(
        files(crate::ATTACHMENT_LIMIT + 1)
            .is_err_and(|error| error.to_string().contains("at most 10 files")),
        "the eleventh file is refused"
    );
}

#[test]
fn a_steer_names_its_text_or_a_waiting_message_and_nothing_else() {
    let id = ThreadId("thread".into());
    let steer = |text: Option<String>, message: Option<u64>| {
        crate::check(&Op::Thread(ThreadOp::Steer {
            id: id.clone(),
            text,
            message,
            attachments: Vec::new(),
        }))
    };
    assert_eq!(steer(Some("now".into()), None), Ok(()));
    assert_eq!(steer(None, Some(3)), Ok(()));
    assert_eq!(
        steer(Some("now".into()), Some(3)),
        Err("pass the text or --message, not both".into())
    );
    assert_eq!(
        steer(None, None),
        Err("pass the text or a --message to steer".into())
    );
    let with_files = crate::check(&Op::Thread(ThreadOp::Steer {
        id: id.clone(),
        text: None,
        message: Some(3),
        attachments: vec![Attachment::File {
            name: "note.txt".into(),
            uri: "/tmp/note.txt".into(),
            mime_type: Some("text/plain".into()),
            size: 6,
        }],
    }));
    assert!(
        with_files.is_err_and(|error| error.to_string().contains("files ride new text")),
        "files with a waiting message are refused rather than dropped"
    );
    assert_eq!(
        steer(Some("  ".into()), None),
        Err("a queued message needs text".into())
    );
    assert_eq!(
        steer(Some("x".repeat(crate::TEXT_MAX + 1)), None),
        Err(format!("text is over {} MiB", crate::TEXT_MAX >> 20).into())
    );
    let edit = |text: String| {
        crate::check(&Op::Thread(ThreadOp::EditQueued {
            id: id.clone(),
            message: 1,
            text,
        }))
    };
    assert_eq!(edit("kept".into()), Ok(()));
    // An empty edit is allowed only when the row keeps a file; the queue enforces that, not check.
    assert_eq!(edit(" ".into()), Ok(()));
    assert!(edit("x".repeat(crate::TEXT_MAX + 1)).is_err());
}

#[test]
fn a_setup_revision_may_not_start_with_a_dash() {
    let setup = |rev: &str| {
        crate::check(&Op::Environment(crate::EnvironmentOp::Setup {
            project_id: crate::ProjectId("project".into()),
            rev: rev.into(),
        }))
    };
    assert_eq!(setup("main"), Ok(()));
    assert_eq!(setup("-x"), Err("a revision cannot start with -".into()));
}

#[test]
fn surface_ids_and_window_indexes_match_the_documented_checks() {
    use crate::{SurfaceOp, WindowOp};
    let open = |id: &str| {
        crate::check(&Op::Surface(SurfaceOp::Open {
            plugin: PluginId("dev.example".into()),
            id: id.into(),
        }))
    };
    assert_eq!(open(""), Err("surface id must be a plain name".into()));
    assert_eq!(open("a\nb"), Err("surface id must be a plain name".into()));
    assert_eq!(open("notes"), Ok(()));
    assert_eq!(
        crate::check(&Op::Window(WindowOp::Thread { index: 0 })),
        Err("thread index must be between 1 and 9".into())
    );
    assert_eq!(
        crate::check(&Op::Window(WindowOp::Thread { index: 10 })),
        Err("thread index must be between 1 and 9".into())
    );
    assert_eq!(
        crate::check(&Op::Window(WindowOp::Thread { index: 9 })),
        Ok(())
    );
}

#[test]
fn a_surface_page_verb_names_its_panel_and_checks_its_text() {
    use crate::{PageAction, SurfaceOp};
    let plugin = PluginId("dev.example".into());
    let click = SurfaceOp::Click {
        plugin: plugin.clone(),
        id: "notes".into(),
        ref_id: 7,
    };
    assert_eq!(crate::check(&Op::Surface(click.clone())), Ok(()));
    assert_eq!(
        click.act(),
        Some(crate::SurfaceAct {
            plugin: &plugin,
            id: "notes",
            action: Some(PageAction::Click { ref_id: 7 }),
        })
    );
    assert_eq!(
        crate::check(&Op::Surface(SurfaceOp::Click {
            plugin: plugin.clone(),
            id: String::new(),
            ref_id: 1,
        })),
        Err("surface id must be a plain name".into())
    );
    assert_eq!(
        crate::check(&Op::Surface(SurfaceOp::Type {
            plugin: plugin.clone(),
            id: "notes".into(),
            text: String::new(),
        })),
        Err("text must not be empty".into())
    );
    assert_eq!(
        crate::check(&Op::Surface(SurfaceOp::Fill {
            plugin: plugin.clone(),
            id: "notes".into(),
            ref_id: 1,
            text: "x".repeat(crate::TEXT_MAX + 1),
        })),
        Err(format!("text is over {} MiB", crate::TEXT_MAX >> 20).into())
    );
    assert_eq!(
        crate::check(&Op::Surface(SurfaceOp::Press {
            plugin: plugin.clone(),
            id: "notes".into(),
            key: " ".into(),
        })),
        Err("key must not be empty".into())
    );
    assert_eq!(
        crate::check(&Op::Surface(SurfaceOp::Scroll {
            plugin,
            id: "notes".into(),
            dy: f32::INFINITY,
        })),
        Err("scroll must be a number".into())
    );
}

#[test]
fn a_browser_op_needs_a_plain_thread_and_a_web_address() {
    use crate::BrowserOp;
    let open = |url: &str| {
        crate::check(&Op::Browser(BrowserOp::Open {
            url: url.into(),
            thread_id: ThreadId("thr_1".into()),
            tab: None,
        }))
    };
    assert_eq!(
        open("  "),
        Err("type a web address, such as example.com".into())
    );
    assert_eq!(open("example.com"), Ok(()));
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Goto {
            url: "example.com".into(),
            thread_id: ThreadId("not plain".into()),
            tab: None,
        })),
        Err("thread id must be a plain identifier".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Snapshot {
            thread_id: ThreadId("thr_1".into()),
            tab: None,
        })),
        Ok(())
    );
}

#[test]
fn browser_acting_ops_are_checked_and_named_on_the_wire() {
    use crate::BrowserOp;
    let thread_id = || ThreadId("thr_1".into());
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Type {
            text: String::new(),
            thread_id: thread_id(),
            tab: None,
        })),
        Err("text must not be empty".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Type {
            text: "x".repeat(1024 * 1024 + 1),
            thread_id: thread_id(),
            tab: None,
        })),
        Err("text is over 1 MiB".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Fill {
            ref_id: 1,
            text: Some("x".into()),
            file: Some("a".into()),
            thread_id: thread_id(),
            tab: None,
        })),
        Err("pass the text or --file, not both".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Fill {
            ref_id: 1,
            text: None,
            file: None,
            thread_id: thread_id(),
            tab: None,
        })),
        Err("pass the text or --file".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Fill {
            ref_id: 1,
            text: Some("x".repeat(1024 * 1024 + 1)),
            file: None,
            thread_id: thread_id(),
            tab: None,
        })),
        Err("text is over 1 MiB".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Fill {
            ref_id: 1,
            text: Some("ada@example.com".into()),
            file: None,
            thread_id: thread_id(),
            tab: None,
        })),
        Ok(())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Press {
            key: " ".into(),
            thread_id: thread_id(),
            tab: None,
        })),
        Err("key must not be empty".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Scroll {
            dy: f32::NAN,
            thread_id: thread_id(),
            tab: None,
        })),
        Err("scroll must be a number".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Scroll {
            dy: f32::INFINITY,
            thread_id: thread_id(),
            tab: None,
        })),
        Err("scroll must be a number".into())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Click {
            ref_id: 2,
            thread_id: thread_id(),
            tab: None,
        })),
        Ok(())
    );
    let fill = serde_json::to_value(Op::Browser(BrowserOp::Fill {
        ref_id: 2,
        text: Some("ada".into()),
        file: None,
        thread_id: thread_id(),
        tab: None,
    }))
    .unwrap();
    assert_eq!(fill["browser"]["fill"]["ref"], 2);
    assert!(fill["browser"]["fill"].get("refId").is_none());
}

#[test]
fn browser_input_at_the_edges_is_accepted() {
    use crate::BrowserOp;
    let thread_id = || ThreadId("thr_1".into());
    let press = |key: &str| {
        Op::Browser(BrowserOp::Press {
            key: key.into(),
            thread_id: thread_id(),
            tab: None,
        })
    };
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Type {
            text: "x".repeat(1024 * 1024),
            thread_id: thread_id(),
            tab: None,
        })),
        Ok(())
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Type {
            text: "a".into(),
            thread_id: thread_id(),
            tab: None,
        })),
        Ok(())
    );
    assert_eq!(crate::check(&press("Enter")), Ok(()));
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Scroll {
            dy: 120.0,
            thread_id: thread_id(),
            tab: None,
        })),
        Ok(())
    );
}

#[test]
fn browser_hover_wait_console_and_eval_round_trip_and_check() {
    use crate::BrowserOp;
    let thread_id = || ThreadId("thr_1".into());
    let hover = BrowserOp::Hover {
        ref_id: 3,
        tab: Some(2),
        thread_id: thread_id(),
    };
    assert_eq!(hover.action(), Some(crate::PageAction::Hover { ref_id: 3 }));
    assert_eq!(hover.thread(), &thread_id());
    assert_eq!(hover.tab(), Some(2));
    round_trip(
        &Op::Browser(hover),
        &json!({"browser":{"hover":{"ref":3,"tab":2,"threadId":"thr_1"}}}),
    );

    let wait = BrowserOp::Wait {
        text: Some("Ready".into()),
        selector: None,
        timeout_ms: 10_000,
        tab: None,
        thread_id: thread_id(),
    };
    round_trip(
        &Op::Browser(wait),
        &json!({"browser":{"wait":{"text":"Ready","timeoutMs":10000,"threadId":"thr_1"}}}),
    );
    let defaulted: Op =
        serde_json::from_value(json!({"browser":{"wait":{"threadId":"thr_1"}}})).unwrap();
    assert_eq!(
        defaulted,
        Op::Browser(BrowserOp::Wait {
            text: None,
            selector: None,
            timeout_ms: 10_000,
            tab: None,
            thread_id: thread_id(),
        })
    );
    let Op::Browser(wait) = &defaulted else {
        panic!("a browser wait");
    };
    assert_eq!(wait.thread(), &thread_id());

    let console = BrowserOp::Console {
        clear: true,
        tab: Some(4),
        thread_id: thread_id(),
    };
    assert_eq!(console.action(), None);
    assert_eq!(console.tab(), Some(4));
    round_trip(
        &Op::Browser(console),
        &json!({"browser":{"console":{"clear":true,"tab":4,"threadId":"thr_1"}}}),
    );
    assert_eq!(
        serde_json::from_value::<Op>(json!({"browser":{"console":{"threadId":"thr_1"}}})).unwrap(),
        Op::Browser(BrowserOp::Console {
            clear: false,
            tab: None,
            thread_id: thread_id(),
        })
    );

    let eval = BrowserOp::Eval {
        js: "document.title".into(),
        tab: None,
        thread_id: thread_id(),
    };
    assert_eq!(eval.action(), None);
    round_trip(
        &Op::Browser(eval),
        &json!({"browser":{"eval":{"js":"document.title","threadId":"thr_1"}}}),
    );
    assert_eq!(
        crate::check(&Op::Browser(BrowserOp::Eval {
            js: "x".repeat(1024 * 1024 + 1),
            tab: None,
            thread_id: thread_id(),
        })),
        Err("text is over 1 MiB".into())
    );
    let result = OpResult::BrowserConsole(vec![crate::BrowserConsoleEntry {
        level: "log".into(),
        message: "hi".into(),
    }]);
    round_trip(
        &result,
        &json!({"browser-console":[{"level":"log","message":"hi"}]}),
    );
    round_trip(
        &OpResult::BrowserEval(json!({"ok":true})),
        &json!({"browser-eval":{"ok":true}}),
    );
}

#[test]
fn a_paste_carries_text_or_a_file_not_both() {
    let paste = |text: Option<&str>, file: Option<&str>| {
        Op::Thread(ThreadOp::Paste {
            id: ThreadId("thr_1".into()),
            terminal: None,
            text: text.map(Into::into),
            file: file.map(Into::into),
        })
    };
    assert_eq!(crate::check(&paste(Some("hi"), None)), Ok(()));
    assert_eq!(
        crate::check(&paste(Some("hi"), Some("notes.txt"))),
        Err("pass the text or --file, not both".into())
    );
}

#[test]
fn a_send_carries_text_or_a_file_not_both() {
    let send = |text: Option<&str>, file: Option<&str>| {
        Op::Thread(ThreadOp::Send {
            id: ThreadId("thr_1".into()),
            text: text.map(Into::into),
            file: file.map(Into::into),
        })
    };
    assert_eq!(crate::check(&send(Some("hi"), None)), Ok(()));
    assert_eq!(
        crate::check(&send(Some("hi"), Some("notes.txt"))),
        Err("pass the text or --file, not both".into())
    );
    assert_eq!(
        crate::check(&send(None, None)),
        Err("pass the text or --file".into())
    );
    assert_eq!(
        crate::check(&send(None, Some("notes.txt"))),
        Err("send the text, not a path".into())
    );
}

#[test]
fn a_stopping_thread_runs_but_is_not_live() {
    assert!(ThreadStatus::Active.running() && ThreadStatus::Active.live());
    assert!(ThreadStatus::Stopping.running() && !ThreadStatus::Stopping.live());
    assert!(!ThreadStatus::Idle.running() && !ThreadStatus::Idle.live());
}

#[test]
fn a_git_plugin_source_starts_with_git_colon() {
    assert!(crate::is_git_source("git:https://example.com/p.git@main"));
    assert!(!crate::is_git_source("./plugins/mine"));
}

#[test]
fn op_fields_are_camel_case_on_the_wire() {
    let op = Op::Status {
        thread_id: Some(ThreadId("thr_1".into())),
        project_id: None,
        environment_id: None,
    };
    let wire = serde_json::to_value(&op).unwrap();
    assert_eq!(wire["status"]["threadId"], "thr_1");
    assert!(wire["status"].get("thread_id").is_none());
    assert_eq!(serde_json::from_value::<Op>(wire).unwrap(), op);
    let delete = Op::Thread(ThreadOp::Delete {
        id: ThreadId("thr_1".into()),
        approval_thread_id: Some(ThreadId("thr_2".into())),
    });
    let wire = serde_json::to_value(&delete).unwrap();
    assert_eq!(wire["thread"]["delete"]["approvalThreadId"], "thr_2");
    let branches = Op::Environment(crate::EnvironmentOp::Branches {
        project_id: crate::ProjectId("prj_1".into()),
    });
    let wire = serde_json::to_value(&branches).unwrap();
    assert_eq!(wire["environment"]["branches"]["projectId"], "prj_1");
}

#[test]
fn event_kind_fields_are_camel_case_on_the_wire() {
    let kind = EventKind::Message {
        role: crate::Role::Agent,
        text: "hi".into(),
        message_id: Some("turn-1".into()),
        origin: None,
        attachments: Vec::new(),
    };
    let wire = serde_json::to_value(&kind).unwrap();
    assert_eq!(wire["data"]["messageId"], "turn-1");
    assert!(wire["data"].get("message_id").is_none());
    assert!(wire["data"].get("origin").is_none());
    assert_eq!(serde_json::from_value::<EventKind>(wire).unwrap(), kind);
    let plugin = EventKind::Message {
        role: crate::Role::User,
        text: "hi".into(),
        message_id: None,
        origin: Some(crate::MessageOrigin::Plugin {
            plugin_id: PluginId("dev.test.panel".into()),
            user_gesture: false,
        }),
        attachments: Vec::new(),
    };
    let wire = serde_json::to_value(&plugin).unwrap();
    assert_eq!(
        wire["data"]["origin"],
        json!({"kind": "plugin", "pluginId": "dev.test.panel", "userGesture": false})
    );
    assert_eq!(serde_json::from_value::<EventKind>(wire).unwrap(), plugin);
    let rewound = serde_json::to_value(EventKind::Rewound { before_seq: 7 }).unwrap();
    assert_eq!(rewound["data"]["beforeSeq"], 7);
}

#[test]
fn attachment_fields_are_camel_case_on_the_wire() {
    let image = Attachment::Image {
        name: "a.png".into(),
        mime_type: "image/png".into(),
        data: "AA==".into(),
        uri: None,
        size: 2,
    };
    let wire = serde_json::to_value(&image).unwrap();
    assert_eq!(wire["kind"], "image");
    assert_eq!(wire["mimeType"], "image/png");
    assert_eq!(wire["size"], 2);
    assert_eq!(serde_json::from_value::<Attachment>(wire).unwrap(), image);
    let uri_backed = Attachment::Image {
        name: "big.png".into(),
        mime_type: "image/png".into(),
        data: String::new(),
        uri: Some("/tmp/big.png".into()),
        size: 4,
    };
    let wire = serde_json::to_value(&uri_backed).unwrap();
    assert!(
        wire.get("data").is_none(),
        "a URI-backed image omits its empty inline data"
    );
    assert_eq!(wire["uri"], "/tmp/big.png");
    assert_eq!(
        serde_json::from_value::<Attachment>(wire).unwrap(),
        uri_backed
    );
    let stored = json!({
        "kind": "file",
        "name": "a",
        "uri": "file:///a",
        "mime_type": "text/plain"
    });
    assert_eq!(
        serde_json::from_value::<Attachment>(stored).unwrap(),
        Attachment::File {
            name: "a".into(),
            uri: "file:///a".into(),
            mime_type: Some("text/plain".into()),
            size: 0,
        }
    );
}

#[test]
fn update_state_fields_are_camel_case_on_the_wire() {
    let ready = UpdateState::Ready {
        version: "2".into(),
        notes: "notes".into(),
        notes_markdown: Some("### New\n\n- Faster.".into()),
        at_quit: true,
    };
    let wire = serde_json::to_value(&ready).unwrap();
    assert_eq!(wire["ready"]["atQuit"], true);
    assert_eq!(wire["ready"]["notesMarkdown"], "### New\n\n- Faster.");
    assert_eq!(serde_json::from_value::<UpdateState>(wire).unwrap(), ready);
    let older = serde_json::json!({
        "available": { "version": "2", "notes": "notes" }
    });
    assert_eq!(
        serde_json::from_value::<UpdateState>(older).unwrap(),
        UpdateState::Available {
            version: "2".into(),
            notes: "notes".into(),
            notes_markdown: None,
        }
    );
}

#[test]
fn notes_format_as_one_message() {
    let notes = vec![
        DiffNote {
            scope: DiffScope::Commit,
            rev: Some("abc123".into()),
            path: "src/a.rs".into(),
            side: DiffSide::New,
            start: 12,
            end: 14,
            text: "Please rename this.\nIt is the public name.".into(),
        },
        DiffNote {
            scope: DiffScope::Uncommitted,
            rev: None,
            path: "src/b.rs".into(),
            side: DiffSide::New,
            start: 3,
            end: 3,
            text: "Why?".into(),
        },
        DiffNote {
            scope: DiffScope::Branch,
            rev: None,
            path: "src/c.rs".into(),
            side: DiffSide::Old,
            start: 1,
            end: 2,
            text: "On the branch.".into(),
        },
    ];
    assert_eq!(
        format_notes(&notes),
        "Review notes\n\nscope: commit abc123\nfile: src/a.rs\nside: new\nlines: 12-14\n  \
         Please rename this.\n  It is the public name.\n\nscope: uncommitted\nfile: src/b.rs\n\
         side: new\nlines: 3\n  Why?\n\nscope: branch\nfile: src/c.rs\nside: old\nlines: 1-2\n  \
         On the branch.\n"
    );
}

#[test]
fn a_resize_outside_the_terminal_limits_is_refused() {
    let resize = |cols, rows| {
        Op::Thread(ThreadOp::Resize {
            id: ThreadId("thr_1".into()),
            cols,
            rows,
            terminal: None,
        })
    };
    let refused: Result<(), crate::CheckError> =
        Err("terminal size must be 2 to 1000 columns and 1 to 500 rows".into());
    for (cols, rows) in [
        (0, 24),
        (1, 24),
        (80, 0),
        (1001, 24),
        (80, 501),
        (65535, 65535),
    ] {
        assert_eq!(crate::check(&resize(cols, rows)), refused, "{cols}x{rows}");
    }
    for (cols, rows) in [(2, 1), (80, 24), (1000, 500)] {
        assert_eq!(crate::check(&resize(cols, rows)), Ok(()), "{cols}x{rows}");
    }
}

#[test]
fn search_refusals_name_their_limits() {
    use crate::{SEARCH_LIMIT, SEARCH_TEXT_MAX};
    let search = |text: String, limit| {
        crate::check(&Op::Thread(ThreadOp::Search {
            text,
            limit,
            archived: false,
        }))
    };
    assert_eq!(
        search("x".repeat(SEARCH_TEXT_MAX + 1), None)
            .unwrap_err()
            .to_string(),
        format!("search text is longer than {SEARCH_TEXT_MAX} characters")
    );
    assert!(search("x".repeat(SEARCH_TEXT_MAX), None).is_ok());
    assert_eq!(
        search("x".into(), Some(SEARCH_LIMIT + 1))
            .unwrap_err()
            .to_string(),
        format!("--limit must be from 1 to {SEARCH_LIMIT}")
    );
    assert!(search("x".into(), Some(SEARCH_LIMIT)).is_ok());
}

#[test]
fn an_update_status_survives_the_socket() {
    let status = OpResult::Update(crate::UpdateStatus {
        version: "0.1.90".into(),
        install: crate::InstallKind::App,
        automatic: false,
        state: crate::UpdateState::Available {
            version: "0.1.91".into(),
            notes: "https://github.com/kagan-sh/kagan/releases/tag/v0.1.91".into(),
            notes_markdown: None,
        },
    });
    let text = serde_json::to_string(&status).unwrap();
    assert_eq!(serde_json::from_str::<OpResult>(&text).unwrap(), status);
}

#[test]
fn terminal_ops_keep_their_exact_json() {
    let wires = [
        r#"{"input":{"id":"thr_1","text":"ls"}}"#,
        r#"{"input":{"id":"thr_1","terminal":2,"text":"ls"}}"#,
        r#"{"resize":{"id":"thr_1","cols":100,"rows":40}}"#,
        r#"{"resize":{"id":"thr_1","terminal":2,"cols":100,"rows":40}}"#,
        r#"{"screen":{"id":"thr_1","scrollback":false}}"#,
        r#"{"screen":{"id":"thr_1","terminal":2,"scrollback":true,"lines":20}}"#,
        r#"{"scroll":{"id":"thr_1","lines":-3}}"#,
        r#"{"scroll":{"id":"thr_1","terminal":2,"lines":5}}"#,
        r#"{"select":{"id":"thr_1","mode":"word","column":4,"row":1,"right":false}}"#,
        r#"{"select":{"id":"thr_1","terminal":2,"mode":"extend","column":4,"row":1,"right":true}}"#,
        r#"{"copy":{"id":"thr_1"}}"#,
        r#"{"copy":{"id":"thr_1","terminal":2}}"#,
        r#"{"report":{"id":"thr_1","bytes":[27,91,77]}}"#,
        r#"{"report":{"id":"thr_1","terminal":2,"bytes":[27,91,77]}}"#,
        r#"{"paste":{"id":"thr_1","text":"hi"}}"#,
        r#"{"paste":{"id":"thr_1","terminal":2,"file":"-"}}"#,
    ];
    for wire in wires {
        let op: ThreadOp = serde_json::from_str(wire).unwrap();
        assert_eq!(serde_json::to_string(&op).unwrap(), wire);
    }
}

#[test]
fn rules_refuse_a_control_character_but_keep_line_breaks_and_tabs() {
    let set = |text: &str| {
        crate::check(&Op::Instructions(InstructionsOp::Set {
            text: Some(text.into()),
            file: None,
            project: None,
            expected: None,
        }))
    };
    assert_eq!(set("first line\n\tindented"), Ok(()));
    assert_eq!(set("first line\r\nsecond line"), Ok(()));
    assert!(set("a\0b").is_err());
}

#[test]
fn an_automation_name_with_a_control_character_says_so() {
    let add = |name: &str| {
        crate::check(&automation_add(
            crate::ProjectId("prj_1".into()),
            name,
            "text",
        ))
    };
    assert_eq!(add("nightly"), Ok(()));
    assert_eq!(
        add("night\tly"),
        Err("an automation name cannot hold a control or bidi character".into())
    );
}

#[test]
fn bidi_overrides_are_refused_in_names_like_control_characters() {
    use crate::{ProjectId, SavedPromptOp, SectionId, SectionOp};
    for mark in ['\u{202A}', '\u{202E}', '\u{2066}', '\u{2069}'] {
        let reversed = format!("live {mark}evil");
        assert!(crate::saved_name(&reversed).is_err(), "{mark:?}");
        assert!(!crate::prefs::valid_font_name(&reversed), "{mark:?}");
        assert!(
            crate::check(&Op::SavedPrompt(SavedPromptOp::Add {
                title: reversed.clone(),
                body: Some("body".into()),
                file: None,
            }))
            .is_err(),
            "{mark:?}"
        );
        assert!(
            crate::check(&automation_add(ProjectId::personal(), &reversed, "body")).is_err(),
            "{mark:?}"
        );
        assert!(
            crate::check(&Op::Section(SectionOp::Create {
                name: reversed.clone(),
                thread_id: None,
            }))
            .is_err(),
            "section create {mark:?}"
        );
        assert!(
            crate::check(&Op::Section(SectionOp::Rename {
                id: SectionId("sec_1".into()),
                name: reversed,
            }))
            .is_err(),
            "section rename {mark:?}"
        );
    }
    assert!(crate::unsafe_char('\u{2069}'));
    assert!(!crate::unsafe_char('é'));
}

#[test]
fn a_reset_reads_in_days_hours_or_minutes() {
    let now = 1_000;
    assert_eq!(crate::resets_in(now + 3 * 86_400 + 4 * 3_600, now), "3d 4h");
    assert_eq!(crate::resets_in(now + 2 * 3_600 + 10 * 60, now), "2h 10m");
    assert_eq!(crate::resets_in(now + 5 * 60, now), "5m");
    assert_eq!(crate::resets_in(now - 60, now), "0m");
}

#[test]
fn a_conversation_is_a_bounded_plain_string() {
    let fresh = crate::Conversation::fresh();
    assert_eq!(
        fresh.to_string().parse::<crate::Conversation>(),
        Ok(fresh.clone())
    );
    assert_eq!(fresh.as_str().len(), 36);
    let agent = "ses_df2cebee2fferjx3uhBjrWUUjk";
    assert_eq!(
        agent.parse::<crate::Conversation>().unwrap().as_str(),
        agent
    );
    for (text, error) in [
        ("", crate::ConversationError::Empty),
        ("a\tb", crate::ConversationError::Control),
        ("-x", crate::ConversationError::Flag),
        ("a/b", crate::ConversationError::Path),
        (r"a\b", crate::ConversationError::Path),
        ("../a", crate::ConversationError::Path),
    ] {
        assert_eq!(text.parse::<crate::Conversation>(), Err(error), "{text:?}");
    }
    let long = "x".repeat(crate::CONVERSATION_MAX + 1);
    assert_eq!(
        long.parse::<crate::Conversation>(),
        Err(crate::ConversationError::TooLong)
    );
    assert!(
        serde_json::from_value::<crate::Conversation>(json!("")).is_err(),
        "a stored empty id is refused"
    );
}

#[test]
fn a_mode_that_asks_nothing_is_risky() {
    for (id, name) in [
        ("bypassPermissions", "Bypass permissions"),
        ("agent-full-access", "Full access"),
        ("yolo", "YOLO"),
        ("danger", "Dangerous"),
        ("skip_permissions", "Skip permissions"),
        ("none", "No approval"),
    ] {
        assert!(crate::ModeRisk::of(id, name), "{id} / {name}");
    }
    for (id, name) in [
        ("default", "Manual"),
        ("acceptEdits", "Accept edits"),
        ("plan", "Plan"),
        ("workspace-write", "Workspace access"),
        ("agent", "Auto review"),
        ("read-only", "Read-only"),
    ] {
        assert!(!crate::ModeRisk::of(id, name), "{id} / {name}");
    }
}

#[test]
fn approve_all_is_recognised_in_its_forms_and_is_risky() {
    for value in ["approve_all", "approve-all", "approve all", "APPROVE_ALL"] {
        assert!(crate::is_approve_all_mode(value), "{value}");
    }
    for value in ["approval all", "approve", "approved_all", ""] {
        assert!(!crate::is_approve_all_mode(value), "{value}");
    }
    for value in ["approve_all", "approve-all", "approve all", "Approve all"] {
        assert!(crate::ModeRisk::of(value, ""), "{value}");
        assert!(crate::ModeRisk::of("", value), "{value}");
    }
    assert!(crate::ModeRisk::of(crate::APPROVE_ALL_MODE, "Approve all"));
}

#[test]
fn ensure_approve_all_mode_appends_to_a_native_mode_list_once() {
    let mut options = vec![crate::ThreadOption {
        id: crate::MODE_CATEGORY.into(),
        name: "Mode".into(),
        category: Some(crate::MODE_CATEGORY.into()),
        description: None,
        value: "default".into(),
        values: vec![crate::ThreadOptionValue {
            value: "default".into(),
            name: "Default".into(),
            description: None,
        }],
    }];
    crate::ensure_approve_all_mode(&mut options);
    crate::ensure_approve_all_mode(&mut options);
    assert_eq!(options.len(), 1);
    let values = &options[0].values;
    assert_eq!(values.len(), 2);
    assert_eq!(values[1].value, crate::APPROVE_ALL_MODE);
    assert_eq!(values[1].name, "Approve all");
    assert_eq!(
        values[1].description.as_deref(),
        Some("Force-bypass all approvals and sandbox prompts for this agent.")
    );
}

#[test]
fn ensure_approve_all_mode_adds_a_synthetic_mode_without_one() {
    let mut options = vec![crate::ThreadOption {
        id: "model".into(),
        name: "Model".into(),
        category: Some("model".into()),
        description: None,
        value: "sonnet".into(),
        values: vec![crate::ThreadOptionValue {
            value: "sonnet".into(),
            name: "Sonnet".into(),
            description: None,
        }],
    }];
    crate::ensure_approve_all_mode(&mut options);
    assert_eq!(options.len(), 2);
    let mode = &options[0];
    assert_eq!(mode.id, crate::MODE_CATEGORY);
    assert_eq!(mode.name, "Mode");
    assert_eq!(mode.category.as_deref(), Some(crate::MODE_CATEGORY));
    assert_eq!(
        mode.description.as_deref(),
        Some("Permission mode for this agent.")
    );
    assert_eq!(mode.value, "default");
    let values: Vec<(&str, &str)> = mode
        .values
        .iter()
        .map(|value| (value.value.as_str(), value.name.as_str()))
        .collect();
    assert_eq!(
        values,
        [("default", "Default"), ("approve_all", "Approve all")]
    );
    assert_eq!(
        mode.values[0].description.as_deref(),
        Some("Ask before edits and commands, per your permission settings.")
    );
    assert_eq!(mode.values[1], crate::approve_all_option_value());
}

#[test]
fn cursor_ids_are_short_plain_text() {
    assert_eq!(
        "c_1".parse::<Cursor>().unwrap().as_str(),
        "c_1",
        "an agent's opaque position reads back"
    );
    assert_eq!("c_1".parse::<Cursor>().unwrap().to_string(), "c_1");
    assert_eq!("".parse::<Cursor>(), Err(crate::CursorError::Empty));
    assert_eq!(
        "x".repeat(crate::CURSOR_MAX)
            .parse::<Cursor>()
            .unwrap()
            .as_str()
            .len(),
        crate::CURSOR_MAX,
        "a cursor of exactly CURSOR_MAX bytes is accepted"
    );
    assert_eq!(
        "x".repeat(crate::CURSOR_MAX + 1).parse::<Cursor>(),
        Err(crate::CursorError::TooLong)
    );
    assert_eq!("a\nb".parse::<Cursor>(), Err(crate::CursorError::Control));
    assert!(
        serde_json::from_value::<Cursor>(json!("")).is_err(),
        "a stored empty id is refused"
    );
    round_trip(&"c_1".parse::<Cursor>().unwrap(), &json!("c_1"));
}

#[test]
fn forks_default_to_none() {
    assert_eq!(Forks::default(), Forks::None);
    let mut before = std::collections::BTreeSet::new();
    before.insert(3u64);
    assert_eq!(
        Forks::Session { before },
        Forks::Session {
            before: [3u64].into_iter().collect()
        }
    );
}

#[test]
fn a_fork_source_names_the_session_and_its_cursor() {
    round_trip(
        &ForkSource {
            thread: ThreadId("thr_1".into()),
            conversation: "conv_1".parse().unwrap(),
            cursor: Some("c_1".parse().unwrap()),
        },
        &json!({ "thread": "thr_1", "conversation": "conv_1", "cursor": "c_1" }),
    );
    round_trip(
        &ForkSource {
            thread: ThreadId("thr_1".into()),
            conversation: "conv_1".parse().unwrap(),
            cursor: None,
        },
        &json!({ "thread": "thr_1", "conversation": "conv_1", "cursor": null }),
    );
}

#[test]
fn edit_sent_and_continue_round_trip() {
    use clap::Parser;
    #[derive(Parser)]
    struct Cli {
        #[command(subcommand)]
        op: Op,
    }
    round_trip(
        &Op::Thread(ThreadOp::EditSent {
            id: ThreadId("thr_1".into()),
            seq: 3,
            text: "again".into(),
        }),
        &json!({ "thread": { "edit-sent": { "id": "thr_1", "seq": 3, "text": "again" } } }),
    );
    round_trip(
        &Op::Thread(ThreadOp::Continue {
            id: ThreadId("thr_1".into()),
            after: Some(5),
            title: Some("Onward".into()),
        }),
        &json!({ "thread": { "continue": { "id": "thr_1", "after": 5, "title": "Onward" } } }),
    );
    round_trip(
        &Op::Thread(ThreadOp::Continue {
            id: ThreadId("thr_1".into()),
            after: None,
            title: None,
        }),
        &json!({ "thread": { "continue": { "id": "thr_1" } } }),
    );
    assert_eq!(
        Cli::try_parse_from(["kg", "thread", "edit-sent", "thr_1", "3", "again"])
            .unwrap()
            .op,
        Op::Thread(ThreadOp::EditSent {
            id: ThreadId("thr_1".into()),
            seq: 3,
            text: "again".into(),
        })
    );
    assert_eq!(
        Cli::try_parse_from([
            "kg", "thread", "continue", "thr_1", "--after", "5", "--title", "Onward"
        ])
        .unwrap()
        .op,
        Op::Thread(ThreadOp::Continue {
            id: ThreadId("thr_1".into()),
            after: Some(5),
            title: Some("Onward".into()),
        })
    );
    assert_eq!(
        Cli::try_parse_from(["kg", "thread", "continue", "thr_1"])
            .unwrap()
            .op,
        Op::Thread(ThreadOp::Continue {
            id: ThreadId("thr_1".into()),
            after: None,
            title: None,
        })
    );
}

fn indicator_thread() -> Thread {
    Thread {
        id: ThreadId("thr_1".into()),
        project_id: crate::ProjectId("prj_1".into()),
        environment_id: None,
        title: "Thread".into(),
        title_locked: false,
        provider: "sh".into(),
        link: crate::Link::Terminal,
        status: ThreadStatus::Idle,
        visibility: Visibility::Visible,
        parent_thread_id: None,
        quiet: false,
        notify: crate::ThreadNotify::Default,
        lifecycle_owner_thread_id: None,
        section_id: None,
        pinned: false,
        last_read_at: Some(Timestamp(1)),
        latest_attention_at: Timestamp(1),
        mark: crate::ThreadMark::None,
        archived_at: None,
        created_at: Timestamp(0),
        updated_at: Timestamp(0),
    }
}

#[test]
fn thread_indicator_precedence_matches_the_built_in_sidebar() {
    let mut base = indicator_thread();
    let cases = [
        (
            (true, true, true),
            ThreadStatus::Error,
            crate::ThreadMark::Done,
            None,
            crate::ThreadIndicator::Needs,
        ),
        (
            (true, false, false),
            ThreadStatus::Error,
            crate::ThreadMark::None,
            None,
            crate::ThreadIndicator::Failed,
        ),
        (
            (true, false, false),
            ThreadStatus::Active,
            crate::ThreadMark::None,
            None,
            crate::ThreadIndicator::Working,
        ),
        (
            (false, true, false),
            ThreadStatus::Idle,
            crate::ThreadMark::Done,
            Some(1),
            crate::ThreadIndicator::Ended,
        ),
        (
            (false, false, false),
            ThreadStatus::Idle,
            crate::ThreadMark::Done,
            Some(1),
            crate::ThreadIndicator::Unread,
        ),
        (
            (false, false, false),
            ThreadStatus::Idle,
            crate::ThreadMark::None,
            None,
            crate::ThreadIndicator::Unread,
        ),
        (
            (false, false, false),
            ThreadStatus::Stopping,
            crate::ThreadMark::None,
            Some(1),
            crate::ThreadIndicator::Working,
        ),
        (
            (true, false, false),
            ThreadStatus::Starting,
            crate::ThreadMark::None,
            Some(1),
            crate::ThreadIndicator::Working,
        ),
        (
            (false, false, false),
            ThreadStatus::Active,
            crate::ThreadMark::None,
            Some(1),
            crate::ThreadIndicator::Idle,
        ),
        (
            (false, false, false),
            ThreadStatus::Idle,
            crate::ThreadMark::None,
            Some(1),
            crate::ThreadIndicator::Idle,
        ),
    ];
    for ((busy, ended, asked), status, mark, read, expected) in cases {
        base.status = status;
        base.mark = mark;
        base.last_read_at = read.map(Timestamp);
        base.latest_attention_at = Timestamp(1);
        assert_eq!(
            crate::ThreadIndicator::of(&base, crate::ThreadActivity { busy, ended, asked }),
            expected
        );
    }
}

#[test]
fn thread_indicator_labels_match_the_built_in_sidebar() {
    let labels = [
        (crate::ThreadIndicator::Needs, "needs you"),
        (crate::ThreadIndicator::Failed, "failed"),
        (crate::ThreadIndicator::Working, "busy"),
        (crate::ThreadIndicator::Ended, "ended"),
        (crate::ThreadIndicator::Unread, "done"),
        (crate::ThreadIndicator::Idle, "idle"),
    ];
    for (indicator, label) in labels {
        assert_eq!(indicator.label(), label);
    }
}

#[test]
fn a_continue_title_is_plain_text_and_an_edit_is_bounded() {
    let titled = |title: Option<&str>| {
        crate::check(&Op::Thread(ThreadOp::Continue {
            id: ThreadId("thr_1".into()),
            after: None,
            title: title.map(str::to_owned),
        }))
    };
    assert_eq!(titled(None), Ok(()));
    assert_eq!(titled(Some("Onward")), Ok(()));
    assert_eq!(titled(Some("   ")), Err("a thread needs a title".into()));
    assert_eq!(
        titled(Some(&"x".repeat(crate::TITLE_MAX + 1))),
        Err(format!(
            "a thread title is longer than {} characters",
            crate::TITLE_MAX
        )
        .into())
    );
    let edited = |text: &str| {
        crate::check(&Op::Thread(ThreadOp::EditSent {
            id: ThreadId("thr_1".into()),
            seq: 3,
            text: text.into(),
        }))
    };
    assert_eq!(
        edited(""),
        Ok(()),
        "an empty edit may carry the message's files"
    );
    assert_eq!(edited("again"), Ok(()));
    assert!(edited(&"x".repeat(crate::TEXT_MAX + 1)).is_err());
}

#[test]
fn diff_annotation_round_trips_and_defaults_to_note() {
    let annotation = DiffAnnotation {
        id: "ann_1".into(),
        scope: DiffScope::Uncommitted,
        path: "src/lib.rs".into(),
        side: DiffSide::Old,
        start: 4,
        end: 6,
        kind: AnnotationKind::Warn,
        body: "check this".into(),
    };
    round_trip(
        &annotation,
        &json!({
            "id": "ann_1",
            "scope": "uncommitted",
            "path": "src/lib.rs",
            "side": "old",
            "start": 4,
            "end": 6,
            "kind": "warn",
            "body": "check this",
        }),
    );
    let mut wire = serde_json::to_value(&annotation).unwrap();
    wire.as_object_mut().unwrap().remove("kind");
    let parsed: DiffAnnotation = serde_json::from_value(wire).unwrap();
    assert_eq!(parsed.kind, AnnotationKind::Note);
}

#[test]
fn diff_annotation_ops_are_checked() {
    let thread = ThreadId("thr_1".into());
    let open = |line| {
        crate::check(&Op::Diff(DiffOp::Open {
            thread_id: thread.clone(),
            scope: None,
            base: None,
            rev: None,
            worktree: None,
            path: Some("notes.txt".into()),
            line,
            side: Some(DiffSide::New),
        }))
    };
    assert_eq!(open(None), Ok(()));
    assert_eq!(open(Some(1)), Ok(()));
    assert!(open(Some(0)).is_err());

    let annotate = |path: &str, line, end, body: String| {
        crate::check(&Op::Diff(DiffOp::Annotate {
            thread_id: thread.clone(),
            scope: DiffScope::Uncommitted,
            path: path.into(),
            line,
            end,
            side: DiffSide::New,
            kind: AnnotationKind::Note,
            body,
        }))
    };
    assert_eq!(annotate("notes.txt", 2, None, "ok".into()), Ok(()));
    assert_eq!(annotate("notes.txt", 2, Some(4), "ok".into()), Ok(()));
    assert!(annotate("", 2, None, "ok".into()).is_err());
    assert!(annotate("notes.txt", 2, None, "   ".into()).is_err());
    assert!(annotate("notes.txt", 0, None, "ok".into()).is_err());
    assert!(annotate("notes.txt", 3, Some(2), "ok".into()).is_err());
    assert!(annotate("notes.txt", 1, None, "x".repeat(ANNOTATION_BODY_MAX + 1)).is_err());
    assert_eq!(
        annotate("notes.txt", 1, None, "x".repeat(ANNOTATION_BODY_MAX)),
        Ok(())
    );

    let list = |thread: ThreadId| {
        crate::check(&Op::Diff(DiffOp::Annotations {
            thread_id: thread,
            scope: Some(DiffScope::Branch),
            path: Some("notes.txt".into()),
        }))
    };
    assert_eq!(list(thread.clone()), Ok(()));
    assert!(list(ThreadId("bad id".into())).is_err());

    let clear = |id: Option<&str>, path: Option<&str>, all| {
        crate::check(&Op::Diff(DiffOp::Clear {
            thread_id: thread.clone(),
            id: id.map(str::to_owned),
            path: path.map(str::to_owned),
            all,
        }))
    };
    assert!(clear(None, None, false).is_err());
    assert_eq!(clear(Some("ann_1"), None, false), Ok(()));
    assert_eq!(clear(None, Some("notes.txt"), false), Ok(()));
    assert_eq!(clear(None, None, true), Ok(()));
}

#[test]
fn a_diff_clear_refuses_a_blank_id_or_path() {
    let clear = |id: Option<&str>, path: Option<&str>| {
        crate::check(&Op::Diff(DiffOp::Clear {
            thread_id: ThreadId("thr_1".into()),
            id: id.map(str::to_owned),
            path: path.map(str::to_owned),
            all: false,
        }))
    };
    assert!(clear(Some(""), None).is_err());
    assert!(clear(Some("   "), None).is_err());
    assert!(clear(None, Some("")).is_err());
    assert!(clear(None, Some("  \t")).is_err());
    assert_eq!(clear(Some("ann_1"), None), Ok(()));
    assert_eq!(clear(None, Some("notes.txt")), Ok(()));
}

#[test]
fn a_thread_runtime_summary_serializes_every_runtime_field() {
    let runtime = crate::ThreadRuntime {
        busy: true,
        resting: true,
        ended: true,
        recovery: Some("Older scrollback was not kept.".into()),
        end_line: Some("Stopped.".into()),
        stopped_line: Some("stopped.".into()),
        queued: 2,
        extras: vec![1, 3],
        forks: 4,
    };
    let wire = json!({
        "busy": true,
        "resting": true,
        "ended": true,
        "recovery": "Older scrollback was not kept.",
        "endLine": "Stopped.",
        "stoppedLine": "stopped.",
        "queued": 2,
        "extras": [1, 3],
        "forks": 4,
    });
    round_trip(&runtime, &wire);
}

#[cfg(unix)]
#[test]
fn an_unreadable_icon_file_is_reported_as_unreadable() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("icon.svg");
    std::fs::write(&path, "<svg/>").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let loaded = crate::svg::load(&path);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(loaded, Err(crate::svg::Error::Unreadable));
}
