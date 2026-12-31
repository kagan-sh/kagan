use crate::{
    APPROVE_ALL_MODE, AgentTool, AnnotationKind, ApprovalDetail, Attachment, ConfigOp, Cursor,
    DiffAnnotation, DiffNote, DiffScope, DiffSide, EnvironmentSpec, Event, EventKind, ForkSource,
    Forks, HostProjection, InteractionOption, MODE_CATEGORY, Op, OpError, OpResult,
    PendingInteraction, PendingInteractionId, PluginId, PluginOp, ProjectBranch, Thread, ThreadId,
    ThreadIndicator, ThreadOp, ThreadOption, ThreadOptionValue, ThreadRuntime, ThreadStatus,
    Timestamp, ToolCall, TurnOutcome, UpdateState, Visibility, WaitOutcome, branch_slug,
    ensure_approve_all_mode, format_notes, invalid_json,
};
use serde_json::{Value, json};

#[test]
fn ensure_approve_all_mode_appends_to_a_native_mode_list_once() {
    let mut options = vec![ThreadOption {
        id: MODE_CATEGORY.into(),
        name: "Mode".into(),
        category: Some(MODE_CATEGORY.into()),
        description: None,
        value: "default".into(),
        values: vec![ThreadOptionValue {
            value: "default".into(),
            name: "Default".into(),
            description: None,
        }],
    }];
    ensure_approve_all_mode(&mut options);
    ensure_approve_all_mode(&mut options);
    assert_eq!(options.len(), 1);
    let values = &options[0].values;
    assert_eq!(values.len(), 2);
    assert_eq!(values[1].value, APPROVE_ALL_MODE);
    assert_eq!(values[1].name, "Approve all");
    assert_eq!(
        values[1].description.as_deref(),
        Some("Force-bypass all approvals and sandbox prompts for this agent.")
    );
}

fn round_trip<T>(value: &T, wire: &Value)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    assert_eq!(&serde_json::to_value(value).unwrap(), wire);
    assert_eq!(&serde_json::from_value::<T>(wire.clone()).unwrap(), value);
}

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
        title: None,
        project_id: crate::ProjectId("project".into()),
        program: program.into(),
        environment: EnvironmentSpec::Worktree {
            base_branch: None,
            branch: None,
        },
        visibility: None,
        quiet: false,
        parent_thread_id: None,
        lifecycle_owner_thread_id: None,
        prompt: None,
        prompt_file: None,
        options: Vec::new(),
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
    let opt = |id: &str, label: &str| InteractionOption {
        id: id.into(),
        label: label.into(),
        description: None,
        role: None,
    };
    round_trip(
        &Op::Thread(ThreadOp::Ask {
            id: ThreadId("thr_1".into()),
            title: "Ship it?".into(),
            options: vec![opt("yes", "Yes"), opt("no", "No")],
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
fn snapshot_diff_flags_keep_the_old_wire_shape_when_unset() {
    for old in [
        json!({"browser":{"snapshot":{"threadId":"thr_1"}}}),
        json!({"surface":{"snapshot":{"plugin":"dev.test","id":"board"}}}),
    ] {
        let op: Op = serde_json::from_value(old.clone()).unwrap();
        assert_eq!(serde_json::to_value(&op).unwrap(), old, "{op:?}");
    }
    let browser: Op =
        serde_json::from_value(json!({"browser":{"snapshot":{"diff":true,"threadId":"thr_1"}}}))
            .unwrap();
    assert_eq!(
        browser,
        Op::Browser(crate::BrowserOp::Snapshot {
            diff: true,
            tab: None,
            thread_id: ThreadId("thr_1".into()),
        })
    );
    let surface: Op = serde_json::from_value(
        json!({"surface":{"snapshot":{"diff":true,"plugin":"dev.test","id":"board"}}}),
    )
    .unwrap();
    assert_eq!(
        surface,
        Op::Surface(crate::SurfaceOp::Snapshot {
            diff: true,
            plugin: PluginId("dev.test".into()),
            id: "board".into(),
        })
    );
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
    for value in [
        "approve_all",
        "approve-all",
        "approve all",
        "APPROVE_ALL",
        " approve_all ",
        "approve__all",
        "  APPROVE-ALL\n",
    ] {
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

fn pending(thread: &str, title: &str) -> PendingInteraction {
    PendingInteraction {
        id: PendingInteractionId(format!("int_{title}")),
        thread_id: ThreadId(thread.into()),
        title: title.into(),
        options: Vec::new(),
        fields: None,
        detail: None,
        other: false,
        created_at: Timestamp(1),
    }
}

#[test]
fn host_projection_reads_pending_questions_and_interaction_titles() {
    let thread = pending("thr_1", "Run?");
    let standalone = pending("", "Install?");
    let mut projection = HostProjection {
        pending_interactions: vec![thread.clone()],
        standalone_approvals: vec![standalone.clone()],
        ..HostProjection::default()
    };
    assert_eq!(
        projection.pending(),
        vec![thread.clone(), standalone.clone()]
    );
    assert_eq!(
        projection.interaction_title(Some(&ThreadId("thr_1".into())), &thread.id),
        Some("Run?")
    );
    assert_eq!(projection.interaction_title(None, &thread.id), None);
    assert_eq!(
        projection.interaction_title(None, &standalone.id),
        Some("Install?")
    );
    assert_eq!(
        projection.interaction_title(Some(&ThreadId("thr_2".into())), &thread.id),
        None
    );
    let asked: Vec<&ThreadId> = projection.asked_threads().into_iter().collect();
    assert_eq!(asked, [&ThreadId("thr_1".into())]);
    projection.pending = vec![standalone.clone()];
    assert_eq!(projection.pending(), vec![standalone.clone()]);
    projection.pending_interactions.clear();
    assert!(projection.asked_threads().is_empty());
}

#[test]
fn host_projection_counts_only_visible_unarchived_needs() {
    let mut visible = sample_host("thr_visible", Visibility::Visible);
    visible.status = ThreadStatus::Idle;
    let hidden = sample_host("thr_hidden", Visibility::Hidden);
    let archived = sample(
        "thr_archived",
        None,
        Visibility::Visible,
        Some(Timestamp(2)),
    );
    let question = pending("thr_visible", "Run?");
    let mut projection = HostProjection {
        threads: vec![visible, hidden, archived],
        pending_interactions: vec![question],
        ..HostProjection::default()
    };
    assert_eq!(
        projection.visible_needs(),
        vec![ThreadId("thr_visible".into())]
    );
    assert_eq!(projection.needs_count(), 1);
    assert!(
        projection
            .sidebar()
            .threads
            .iter()
            .any(|thread| thread.id.0 == "thr_visible")
    );
    assert!(
        projection
            .sidebar()
            .threads
            .iter()
            .all(|thread| thread.visibility == Visibility::Visible && thread.archived_at.is_none())
    );
    projection
        .threads
        .push(sample_host("thr_hidden_needs", Visibility::Hidden));
    projection
        .pending
        .push(pending("thr_hidden_needs", "Hidden?"));
    assert_eq!(
        projection.visible_needs(),
        vec![ThreadId("thr_visible".into())]
    );
}

#[test]
fn host_projection_indicators_follow_work_rest_and_questions() {
    let visible = sample_host("thr_visible", Visibility::Visible);
    let mut busy = sample_host("thr_busy", Visibility::Visible);
    busy.status = ThreadStatus::Active;
    let projection = HostProjection {
        threads: vec![visible.clone(), busy.clone()],
        pending_interactions: vec![pending("thr_visible", "Run?")],
        thread_runtimes: [
            (
                ThreadId("thr_busy".into()),
                ThreadRuntime {
                    busy: true,
                    ..ThreadRuntime::default()
                },
            ),
            (
                ThreadId("thr_visible".into()),
                ThreadRuntime {
                    resting: true,
                    busy: true,
                    ..ThreadRuntime::default()
                },
            ),
        ]
        .into_iter()
        .collect(),
        ..HostProjection::default()
    };
    assert_eq!(projection.busy_threads(), 2);
    assert_eq!(
        projection.thread_indicator(&visible),
        ThreadIndicator::Needs
    );
    assert_eq!(
        projection.thread_indicator_with(&busy, false),
        ThreadIndicator::Working
    );
    assert_eq!(
        projection.thread_indicator_with(&busy, true),
        ThreadIndicator::Needs
    );
    assert_eq!(
        projection
            .thread_indicators()
            .get(&ThreadId("thr_visible".into())),
        Some(&ThreadIndicator::Needs)
    );
    let mut resting = busy.clone();
    resting.id = ThreadId("thr_rest".into());
    let mut with_rest = projection.clone();
    with_rest.thread_runtimes.insert(
        resting.id.clone(),
        ThreadRuntime {
            resting: true,
            busy: true,
            ..ThreadRuntime::default()
        },
    );
    assert_eq!(with_rest.thread_indicator(&resting), ThreadIndicator::Idle);
    assert_eq!(
        with_rest.thread_indicator_with(&resting, true),
        ThreadIndicator::Needs
    );
}

fn sample_host(id: &str, visibility: Visibility) -> Thread {
    let mut thread = sample(id, None, visibility, None);
    thread.last_read_at = Some(Timestamp(1));
    thread.latest_attention_at = Timestamp(1);
    thread
}

#[test]
fn branch_and_preference_validators_refuse_what_git_or_settings_refuse() {
    for name in ["main", "feat/x-1", "release-2.0"] {
        assert!(crate::valid_branch(name), "{name}");
    }
    for name in [
        "", "HEAD", "@", "-x", "/x", "x/", "x.", "a..b", "a//b", ".x", "x.lock", "a b", "a~b",
        "a:b", "a?b", "a*b", "a[b", "a@{b",
    ] {
        assert!(!crate::valid_branch(name), "{name}");
    }
    assert!(crate::prefs::valid_branch_prefix(""));
    assert!(crate::prefs::valid_branch_prefix("feat/"));
    assert!(crate::prefs::valid_branch_prefix("fix-"));
    for prefix in ["feat", "refs/heads/", "bad space/", "-x/"] {
        assert!(!crate::prefs::valid_branch_prefix(prefix), "{prefix}");
    }
    assert!(crate::prefs::valid_branch_prefix(&format!(
        "{}/",
        "a".repeat(39)
    )));
    assert!(!crate::prefs::valid_branch_prefix(&format!(
        "{}/",
        "a".repeat(40)
    )));

    assert!(crate::prefs::valid_font_name(""));
    assert!(crate::prefs::valid_font_name("Inter"));
    assert!(crate::prefs::valid_font_name(&"a".repeat(80)));
    assert!(!crate::prefs::valid_font_name(&"a".repeat(81)));
    assert!(!crate::prefs::valid_font_name("a\u{202e}b"));
    assert_eq!(crate::prefs::delete_archived_days(0), None);
    assert_eq!(crate::prefs::delete_archived_days(1), Some(1));
    assert_eq!(crate::prefs::delete_archived_days(3650), Some(3650));
    assert_eq!(crate::prefs::delete_archived_days(3651), None);
    assert_eq!(crate::prefs::delete_archived_days(u64::MAX), None);
}

#[test]
fn plugin_and_thread_ids_are_plain_and_reverse_dns() {
    for id in ["dev.kagan.example", "a.b-c", "dev.example-2"] {
        assert!(PluginId(id.into()).valid(), "{id}");
    }
    for id in [
        "dev", "", "Dev.x", "dev..x", "-a.b", "a.b-", "a_b.c", "a.b/c",
    ] {
        assert!(!PluginId(id.into()).valid(), "{id}");
    }
    for id in ["thr_1", "a-b_C9"] {
        assert!(ThreadId(id.into()).plain(), "{id}");
    }
    for id in ["", "-x", "a b", "a/b", "a\u{202e}b"] {
        assert!(!ThreadId(id.into()).plain(), "{id}");
    }
    assert!(ThreadId("a".repeat(128)).plain());
    assert!(!ThreadId("a".repeat(129)).plain());
}

#[test]
fn skill_disable_model_invocation_defaults_false_and_is_omitted_when_false() {
    let old = json!({
        "name": "demo",
        "description": "Demo",
        "hint": null,
        "source": "bundled",
        "path": null
    });
    let skill: crate::Skill = serde_json::from_value(old.clone()).unwrap();
    assert!(!skill.disable_model_invocation);
    assert_eq!(serde_json::to_value(&skill).unwrap(), old);
    let enabled = crate::Skill {
        disable_model_invocation: true,
        ..skill
    };
    let value = serde_json::to_value(&enabled).unwrap();
    assert_eq!(value["disableModelInvocation"], json!(true));
    let back: crate::Skill = serde_json::from_value(value).unwrap();
    assert_eq!(back, enabled);
}
