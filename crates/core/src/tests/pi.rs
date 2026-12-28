use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};

use gpui::TestAppContext;
use kg_domain::*;
use serde_json::{Value, json};

use super::{
    Fixture, agent_said, ended, expect_thread, kinds_of, op, program, read_json, stop,
    stop_and_wait, thread, wait_for, wait_for_status,
};

struct PiAgent {
    dir: tempfile::TempDir,
}

impl PiAgent {
    fn new() -> Self {
        Self::configured(&json!({
            "model": {"id":"qwen4","name":"qwen4","provider":"llama.cpp","input":["text"],"contextWindow":65536},
            "models": [
                {"id":"qwen4","name":"qwen4","provider":"llama.cpp","input":["text"],"contextWindow":65536},
                {"id":"astra","name":"astra","provider":"litellm","input":["text","image"],"reasoning":true,"contextWindow":922_000}
            ],
            "levels": ["off","low","high"],
            "thinkingLevel": "off",
            "tokens": 120,
            "contextWindow": 65536,
            "commands": [{"name":"review","description":"Review the code","source":"prompt"}]
        }))
    }

    fn configured(config: &Value) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.json"), config.to_string()).unwrap();
        std::fs::write(dir.path().join("turns.ndjson"), "").unwrap();
        let program = dir.path().join("pi-fake");
        if std::fs::hard_link(std::env::current_exe().unwrap(), &program).is_err() {
            std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let wrapper = dir.path().join("pi");
        std::fs::write(
            &wrapper,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{dir}/args'\nexec env KG_FAKE_PI_DIR='{dir}' '{prog}' -q --exact tests::pi::fake_pi --nocapture\n",
                dir = dir.path().display(),
                prog = program.display(),
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self { dir }
    }

    fn bin(&self) -> &Path {
        self.dir.path()
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn turns(&self, turns: &[Value]) {
        let text: String = turns
            .iter()
            .map(Value::to_string)
            .map(|line| line + "\n")
            .collect();
        std::fs::write(self.path("turns.ndjson"), text).unwrap();
        let _ = std::fs::remove_file(self.path("turns-taken"));
    }

    fn line(args: &str) -> String {
        if args.is_empty() {
            "pi".into()
        } else {
            format!("pi {args}")
        }
    }
}

async fn start(
    fixture: &Fixture,
    agent: &PiAgent,
    args: &str,
    cx: &mut TestAppContext,
) -> ThreadId {
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(agent.bin(), Path::new(program()));
    });
    let started = expect_thread(fixture.run_acp(&PiAgent::line(args)), cx).await;
    wait_for_status(&started.id, ThreadStatus::Active, cx).await;
    started.id
}

async fn input(id: &ThreadId, text: &str, cx: &mut TestAppContext) {
    op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: text.into(),
            attachments: Vec::new(),
        }),
        cx,
    )
    .await
    .unwrap();
}

fn option_op(id: &ThreadId, option: &str, value: &str) -> Op {
    Op::Thread(ThreadOp::Option {
        id: id.clone(),
        option: option.into(),
        value: value.into(),
    })
}

fn option_value(kinds: &[EventKind], id: &str) -> Option<String> {
    kinds.iter().rev().find_map(|kind| match kind {
        EventKind::Options { options } => options
            .iter()
            .find(|option| option.id == id)
            .map(|option| option.value.clone()),
        _ => None,
    })
}

#[gpui::test]
async fn pi_chat_keeps_the_line_and_integration_args_and_streams_a_reply(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = PiAgent::new();
    agent.turns(&[json!({
        "thoughts": ["thinking "],
        "chunks": ["Hi", "!"],
        "tools": [{
            "id": "c1",
            "name": "read",
            "args": {"path": "src/lib.rs"},
            "partial": "part",
            "result": "the file",
            "is_error": false
        }],
        "commands": true
    })]);
    let id = start(&fixture, &agent, "--model llama.cpp/qwen4", cx).await;
    let record = thread(&id, cx).await;
    assert_eq!(record.provider, "pi --model llama.cpp/qwen4");
    assert_eq!(record.link, Link::Acp);
    let args = std::fs::read_to_string(agent.path("args")).unwrap();
    assert!(args.contains("--mode\nrpc"), "{args}");
    assert!(args.contains("--model\nllama.cpp/qwen4"), "{args}");
    assert!(args.contains("--skill"), "{args}");
    assert!(args.contains("--append-system-prompt"), "{args}");
    assert!(
        !args.contains("--session-id"),
        "a new chat has no session id yet: {args}"
    );

    input(&id, "hello", cx).await;
    let kinds = wait_for(
        &id,
        |kinds| {
            ended(kinds, TurnOutcome::Completed)
                && kinds.iter().any(|kind| {
                    matches!(
                        kind,
                        EventKind::Usage {
                            used: 120,
                            size: 65536
                        }
                    )
                })
        },
        cx,
    )
    .await;
    assert_eq!(agent_said(&kinds), "Hi!");
    assert!(
        kinds
            .iter()
            .any(|kind| matches!(kind, EventKind::Thought { text, .. } if text == "thinking ")),
        "{kinds:?}"
    );
    let mut tool = ToolCall::default();
    for call in kinds.iter().filter_map(|kind| match kind {
        EventKind::Tool(call) if call.id == "c1" => Some(call.clone()),
        _ => None,
    }) {
        tool.merge(call);
    }
    assert_eq!(tool.kind, Some(ToolKind::Read));
    assert_eq!(tool.status, Some(ToolStatus::Completed));
    assert_eq!(tool.output.as_deref(), Some("the file"));
    assert_eq!(tool.locations[0].path, "src/lib.rs");
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Usage {
                used: 120,
                size: 65536
            }
        )),
        "{kinds:?}"
    );
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Commands { commands }
                if commands.iter().any(|command| command.name == "review")
        )),
        "{kinds:?}"
    );
    stop(&id, cx).await;
}

async fn two_completed_turns(
    fixture: &Fixture,
    agent: &PiAgent,
    cx: &mut TestAppContext,
) -> (ThreadId, Vec<EventKind>) {
    let id = start(fixture, agent, "", cx).await;
    input(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    input(&id, "two", cx).await;
    let kinds = wait_for(
        &id,
        |kinds| {
            kinds
                .iter()
                .filter(|kind| matches!(kind, EventKind::TurnEnded { .. }))
                .count()
                >= 2
        },
        cx,
    )
    .await;
    (id, kinds)
}

#[gpui::test]
async fn pi_a_finished_tool_call_does_not_hide_the_same_partial_in_the_next_turn(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = PiAgent::new();
    let call = json!({
        "id": "c1",
        "name": "read",
        "args": {"path": "src/lib.rs"},
        "partial": "same",
        "result": "done",
        "is_error": false
    });
    agent.turns(&[json!({"tools": [call.clone()]}), json!({"tools": [call]})]);
    let (id, kinds) = two_completed_turns(&fixture, &agent, cx).await;
    let partials = kinds
        .iter()
        .filter(|kind| match kind {
            EventKind::Tool(call) => {
                call.id == "c1" && call.status.is_none() && call.output.as_deref() == Some("same")
            }
            _ => false,
        })
        .count();
    assert_eq!(partials, 2, "{kinds:?}");
    stop(&id, cx).await;
}

#[gpui::test]
async fn pi_an_open_tool_from_an_earlier_turn_is_not_failed_by_a_later_truncated_turn(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = PiAgent::new();
    agent.turns(&[
        json!({"tools": [{"id": "stale", "name": "read", "args": {}}]}),
        json!({
            "tools": [{"id": "fresh", "name": "read", "args": {}}],
            "events": [{
                "type": "tool_execution_update",
                "pad": "x".repeat(kg_domain::TEXT_MAX)
            }]
        }),
    ]);
    let (id, kinds) = two_completed_turns(&fixture, &agent, cx).await;
    let failed = |id: &str| {
        kinds.iter().any(|kind| {
            matches!(
                kind,
                EventKind::Tool(ToolCall {
                    id: got,
                    status: Some(ToolStatus::Failed),
                    output: Some(output),
                    ..
                }) if got == id && output == "output too long to read"
            )
        })
    };
    assert!(failed("fresh"), "{kinds:?}");
    assert!(
        !failed("stale"),
        "an earlier turn's open tool stays closed: {kinds:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn pi_start_again_passes_the_stored_session_id_and_reports_loaded(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = PiAgent::new();
    let id = start(&fixture, &agent, "", cx).await;
    let conversation = {
        let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
        store.conversation(&id).unwrap().unwrap().to_string()
    };
    assert!(!conversation.is_empty());
    stop_and_wait(&id, cx).await;
    let _ = std::fs::remove_file(agent.path("args"));
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    let args = std::fs::read_to_string(agent.path("args")).unwrap();
    assert!(
        args.contains(&format!("--session-id\n{conversation}")),
        "{args}"
    );
    let kinds = kinds_of(&id, cx).await;
    assert!(
        !kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Notice { text, .. } if text.contains("no saved session")
        )),
        "{kinds:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn pi_cancel_aborts_the_run_and_ends_the_turn_interrupted(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = PiAgent::new();
    agent.turns(&[json!({"chunks": ["working"], "hold": true})]);
    let id = start(&fixture, &agent, "", cx).await;
    input(&id, "go", cx).await;
    wait_for(&id, |kinds| !agent_said(kinds).is_empty(), cx).await;
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Interrupted), cx).await;
    assert!(
        agent.path("aborted").exists(),
        "Pi received abort: {kinds:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn pi_quit_mid_turn_fails_the_thread_with_the_stderr_tail(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = PiAgent::new();
    agent.turns(&[json!({"chunks": ["starting"], "stderr": ["pi: fatal failure"], "exit": 7})]);
    let id = start(&fixture, &agent, "", cx).await;
    input(&id, "go", cx).await;
    let kinds = wait_for(
        &id,
        |kinds| {
            kinds
                .iter()
                .any(|kind| matches!(kind, EventKind::Failed { .. }))
        },
        cx,
    )
    .await;
    assert!(
        kinds.iter().any(|kind| match kind {
            EventKind::Failed { error: Some(error) } => error.contains("pi: fatal failure"),
            _ => false,
        }),
        "{kinds:?}"
    );
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Error);
    stop(&id, cx).await;
}

#[gpui::test]
async fn pi_options_map_and_set_model_and_effort_and_read_them_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = PiAgent::new();
    agent.turns(&[json!({"chunks": ["ok"]})]);
    let id = start(&fixture, &agent, "", cx).await;
    let kinds = wait_for(
        &id,
        |kinds| option_value(kinds, "model").as_deref() == Some("llama.cpp/qwen4"),
        cx,
    )
    .await;
    assert_eq!(
        option_value(&kinds, "thought_level").as_deref(),
        Some("off")
    );

    op(option_op(&id, "model", "litellm/astra"), cx)
        .await
        .unwrap();
    let kinds = wait_for(
        &id,
        |kinds| option_value(kinds, "model").as_deref() == Some("litellm/astra"),
        cx,
    )
    .await;
    let set_model = read_json(&agent.path("set-model"), cx);
    assert_eq!(set_model["provider"], "litellm");
    assert_eq!(set_model["modelId"], "astra");
    assert_eq!(
        option_value(&kinds, "model").as_deref(),
        Some("litellm/astra")
    );

    op(option_op(&id, "thought_level", "high"), cx)
        .await
        .unwrap();
    wait_for(
        &id,
        |kinds| option_value(kinds, "thought_level").as_deref() == Some("high"),
        cx,
    )
    .await;
    let set_level = read_json(&agent.path("set-level"), cx);
    assert_eq!(set_level["level"], "high");
    stop(&id, cx).await;
}

#[gpui::test]
async fn pi_mode_offers_approve_all_and_keeps_it_across_model_change(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = PiAgent::new();
    let id = start(&fixture, &agent, "", cx).await;
    let kinds = wait_for(
        &id,
        |kinds| option_value(kinds, "mode").as_deref() == Some("default"),
        cx,
    )
    .await;
    let options = kinds
        .iter()
        .rev()
        .find_map(|kind| match kind {
            EventKind::Options { options } => Some(options.clone()),
            _ => None,
        })
        .expect("options");
    assert!(
        options
            .iter()
            .find(|option| option.id == "mode")
            .is_some_and(|mode| mode.offers(APPROVE_ALL_MODE)),
        "{options:?}"
    );

    op(option_op(&id, "mode", APPROVE_ALL_MODE), cx)
        .await
        .unwrap();
    wait_for(
        &id,
        |kinds| option_value(kinds, "mode").as_deref() == Some(APPROVE_ALL_MODE),
        cx,
    )
    .await;
    op(option_op(&id, "model", "litellm/astra"), cx)
        .await
        .unwrap();
    wait_for(
        &id,
        |kinds| {
            option_value(kinds, "model").as_deref() == Some("litellm/astra")
                && option_value(kinds, "mode").as_deref() == Some(APPROVE_ALL_MODE)
        },
        cx,
    )
    .await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn pi_pinned_model_and_effort_are_not_carried_or_reapplied(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = PiAgent::new();
    agent.turns(&[json!({"chunks": ["ok"]})]);
    let first = start(&fixture, &agent, "--model llama.cpp/qwen4:low", cx).await;
    wait_for(
        &first,
        |kinds| option_value(kinds, "model").as_deref() == Some("llama.cpp/qwen4"),
        cx,
    )
    .await;
    op(option_op(&first, "model", "litellm/astra"), cx)
        .await
        .unwrap();
    wait_for(
        &first,
        |kinds| option_value(kinds, "model").as_deref() == Some("litellm/astra"),
        cx,
    )
    .await;
    stop(&first, cx).await;
    let _ = std::fs::remove_file(agent.path("set-model"));

    let second = start(&fixture, &agent, "--model llama.cpp/qwen4:low", cx).await;
    let kinds = wait_for(
        &second,
        |kinds| option_value(kinds, "model").as_deref() == Some("llama.cpp/qwen4"),
        cx,
    )
    .await;
    cx.run_until_parked();
    assert!(
        !agent.path("set-model").exists(),
        "a pinned line starts on its own model: {kinds:?}"
    );
    assert_eq!(
        option_value(&kinds, "thought_level").as_deref(),
        Some("low")
    );
    stop(&second, cx).await;
}

#[gpui::test]
async fn pi_input_dialog_is_cancelled_with_a_notice(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = PiAgent::new();
    agent.turns(&[json!({
        "chunks": ["before"],
        "dialog": {"id":"d1","method":"input","title":"Name?","placeholder":"type"},
        "hold": false
    })]);
    let id = start(&fixture, &agent, "", cx).await;
    input(&id, "go", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let response = read_json(&agent.path("dialog-response"), cx);
    assert_eq!(response["type"], "extension_ui_response");
    assert_eq!(response["id"], "d1");
    assert_eq!(response["cancelled"], true);
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Notice { severity: NoticeSeverity::Warning, text }
                if text.contains("Pi extension asked for text")
        )),
        "{kinds:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn pi_refuses_a_line_that_picks_its_own_mode(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = PiAgent::new();
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(agent.bin(), Path::new(program()));
    });
    let result = op(fixture.run_acp("pi --mode text"), cx).await;
    let Err(OpError::Invalid(message)) = result else {
        panic!("refused: {result:?}");
    };
    assert!(
        message.contains("picks its own mode or session"),
        "{message}"
    );
}

// The fake Pi answers the RPC commands kagan sends from a scripted file, the way the ACP fake does.
#[test]
fn fake_pi() {
    let Ok(dir) = std::env::var("KG_FAKE_PI_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let config = read_json_file(&dir.join("config.json")).unwrap_or_else(|| json!({}));
    let args = std::fs::read_to_string(dir.join("args"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut fake = Fake::new(dir, config, &args);
    let mut out = std::io::stdout();
    let stdin = std::io::stdin();
    let stdin = stdin.lock();
    let mut lines = stdin.lines().map_while(Result::ok);
    while let Some(line) = lines.next() {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = message["id"].clone();
        let kind = message["type"].as_str().unwrap_or_default();
        if respond(&mut fake, kind, &id, &message, &line, &mut out) {
            continue;
        }
        match kind {
            "prompt" => handle_prompt(&mut fake, &id, &message, &line, &mut out, &mut lines),
            "abort" => {
                let _ = std::fs::write(fake.dir.join("aborted"), &line);
                reply(&mut out, &id, "abort", &Value::Null);
                if fake.active {
                    fake.active = false;
                    emit(&mut out, &json!({"type": "agent_settled", "aborted": true}));
                }
            }
            "extension_ui_response" => {
                let _ = std::fs::write(fake.dir.join("dialog-response"), &line);
            }
            _ => {}
        }
    }
}

struct Fake {
    dir: PathBuf,
    config: Value,
    models: Vec<Value>,
    levels: Vec<String>,
    model: Value,
    level: String,
    session: String,
    message_count: u32,
    active: bool,
}

impl Fake {
    fn new(dir: PathBuf, config: Value, args: &[String]) -> Self {
        let models = config["models"].as_array().cloned().unwrap_or_default();
        let levels: Vec<String> = config["levels"]
            .as_array()
            .cloned()
            .unwrap_or_else(|| vec![json!("off")])
            .into_iter()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect();
        let mut model = config["model"].clone();
        let mut level = config
            .get("thinkingLevel")
            .and_then(Value::as_str)
            .unwrap_or("off")
            .to_owned();
        if let Some(pattern) = flag(args, "--model") {
            let (provider, id, suffix) = model_pattern(pattern);
            if let Some(found) = models.iter().find(|candidate| {
                candidate["provider"].as_str() == Some(provider)
                    && candidate["id"].as_str() == Some(id)
            }) {
                model = found.clone();
            }
            if let Some(suffix) = suffix.filter(|level| levels.contains(&(*level).to_owned())) {
                level = suffix.to_owned();
            }
        }
        if let Some(thinking) = flag(args, "--thinking")
            && levels.iter().any(|known| known == thinking)
        {
            level = thinking.to_owned();
        }
        let session = flag(args, "--session-id").unwrap_or("pi_fresh_session");
        let message_count = u32::from(flag(args, "--session-id").is_some());
        Self {
            dir,
            config,
            models,
            levels,
            model,
            level,
            session: session.to_owned(),
            message_count,
            active: false,
        }
    }

    fn model_named(&self, provider: &str, id: &str) -> Option<&Value> {
        self.models.iter().find(|candidate| {
            candidate["provider"].as_str() == Some(provider) && candidate["id"].as_str() == Some(id)
        })
    }
}

fn respond(
    fake: &mut Fake,
    kind: &str,
    id: &Value,
    message: &Value,
    line: &str,
    out: &mut std::io::Stdout,
) -> bool {
    match kind {
        "get_state" => reply(
            out,
            id,
            "get_state",
            &json!({
                "model": fake.model,
                "thinkingLevel": fake.level,
                "isStreaming": fake.active,
                "isCompacting": false,
                "steeringMode": "one-at-a-time",
                "followUpMode": "one-at-a-time",
                "sessionId": fake.session,
                "autoCompactionEnabled": true,
                "messageCount": fake.message_count,
                "pendingMessageCount": 0
            }),
        ),
        "get_available_models" => reply(
            out,
            id,
            "get_available_models",
            &json!({"models": fake.models}),
        ),
        "get_available_thinking_levels" => reply(
            out,
            id,
            "get_available_thinking_levels",
            &json!({"levels": fake.levels}),
        ),
        "get_commands" => reply(
            out,
            id,
            "get_commands",
            &json!({"commands": fake.config["commands"].as_array().cloned().unwrap_or_default()}),
        ),
        "get_session_stats" => reply(
            out,
            id,
            "get_session_stats",
            &json!({
                "contextUsage": {
                    "tokens": fake.config["tokens"].as_u64().unwrap_or(0),
                    "contextWindow": fake.config["contextWindow"].as_u64().unwrap_or(0)
                }
            }),
        ),
        "set_model" => {
            let provider = message["provider"].as_str().unwrap_or_default();
            let model_id = message["modelId"].as_str().unwrap_or_default();
            if let Some(model) = fake.model_named(provider, model_id).cloned() {
                fake.model = model;
                let _ = std::fs::write(fake.dir.join("set-model"), line);
                reply(out, id, "set_model", &fake.model);
            } else {
                fail(out, id, "set_model", "Model not found");
            }
        }
        "set_thinking_level" => {
            let level = message["level"].as_str().unwrap_or_default();
            if fake.levels.iter().any(|known| known == level) {
                fake.level = level.to_owned();
                let _ = std::fs::write(fake.dir.join("set-level"), line);
                reply(out, id, "set_thinking_level", &Value::Null);
            } else {
                fail(out, id, "set_thinking_level", "Unknown thinking level");
            }
        }
        _ => return false,
    }
    true
}

fn handle_prompt(
    fake: &mut Fake,
    id: &Value,
    _message: &Value,
    line: &str,
    out: &mut std::io::Stdout,
    lines: &mut impl Iterator<Item = String>,
) {
    let _ = std::fs::write(fake.dir.join("prompt"), line);
    reply(out, id, "prompt", &json!({"disposition": "started"}));
    let record = take_turn(&fake.dir);
    if let Some(code) = record["exit"].as_i64() {
        for line in record["stderr"].as_array().cloned().unwrap_or_default() {
            let _ = writeln!(std::io::stderr(), "{}", line.as_str().unwrap_or_default());
        }
        let _ = out.flush();
        std::process::exit(i32::try_from(code).unwrap_or(1));
    }
    fake.active = play_turn(&fake.dir, out, lines, &record);
}

fn read_json_file(path: &Path) -> Option<Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().enumerate().find_map(|(index, arg)| {
        if arg == name {
            args.get(index + 1).map(String::as_str)
        } else {
            arg.strip_prefix(&format!("{name}="))
        }
    })
}

fn model_pattern(pattern: &str) -> (&str, &str, Option<&str>) {
    let (provider, rest) = pattern.split_once('/').unwrap_or(("", pattern));
    let (id, level) = match rest.rsplit_once(':') {
        Some((id, level)) => (id, Some(level)),
        None => (rest, None),
    };
    (provider, id, level)
}

fn emit(out: &mut std::io::Stdout, value: &Value) {
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

fn reply(out: &mut std::io::Stdout, id: &Value, command: &str, data: &Value) {
    emit(
        out,
        &json!({"id": id, "type": "response", "command": command, "success": true, "data": data}),
    );
}

fn fail(out: &mut std::io::Stdout, id: &Value, command: &str, error: &str) {
    emit(
        out,
        &json!({"id": id, "type": "response", "command": command, "success": false, "error": error}),
    );
}

fn take_turn(dir: &Path) -> Value {
    let at: usize = std::fs::read_to_string(dir.join("turns-taken"))
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or_default();
    let _ = std::fs::write(
        dir.join("turns-taken"),
        format!(
            "{}
",
            at + 1
        ),
    );
    std::fs::read_to_string(dir.join("turns.ndjson"))
        .unwrap_or_default()
        .lines()
        .nth(at)
        .and_then(|line| serde_json::from_str::<Value>(line).ok())
        .unwrap_or_else(|| json!({}))
}

fn play_turn(
    dir: &Path,
    out: &mut std::io::Stdout,
    lines: &mut impl Iterator<Item = String>,
    record: &Value,
) -> bool {
    play_updates(record, out);
    play_tools(record, out);
    play_dialog(dir, record, lines, out);
    if let Some(events) = record["events"].as_array() {
        for event in events {
            emit(out, event);
        }
    }
    if record["hold"].as_bool() == Some(true) {
        return true;
    }
    finish_turn(record, out);
    false
}

fn play_updates(record: &Value, out: &mut std::io::Stdout) {
    for thought in record["thoughts"].as_array().cloned().unwrap_or_default() {
        emit(
            out,
            &json!({
                "type": "message_update",
                "assistantMessageEvent": {
                    "type": "thinking_delta",
                    "contentIndex": 0,
                    "delta": thought.as_str().unwrap_or_default()
                }
            }),
        );
    }
    for chunk in record["chunks"].as_array().cloned().unwrap_or_default() {
        emit(
            out,
            &json!({
                "type": "message_update",
                "assistantMessageEvent": {
                    "type": "text_delta",
                    "contentIndex": 0,
                    "delta": chunk.as_str().unwrap_or_default()
                }
            }),
        );
    }
}

fn play_tools(record: &Value, out: &mut std::io::Stdout) {
    for tool in record["tools"].as_array().cloned().unwrap_or_default() {
        let id = tool["id"].as_str().unwrap_or_default();
        let name = tool["name"].as_str().unwrap_or_default();
        emit(
            out,
            &json!({
                "type": "tool_execution_start",
                "toolCallId": id,
                "toolName": name,
                "args": tool["args"]
            }),
        );
        if let Some(partial) = tool["partial"].as_str() {
            emit(
                out,
                &json!({
                    "type": "tool_execution_update",
                    "toolCallId": id,
                    "toolName": name,
                    "args": tool["args"],
                    "partialResult": {"content": [{"type": "text", "text": partial}]}
                }),
            );
        }
        if let Some(result) = tool["result"].as_str() {
            emit(
                out,
                &json!({
                    "type": "tool_execution_end",
                    "toolCallId": id,
                    "toolName": name,
                    "result": {"content": [{"type": "text", "text": result}]},
                    "isError": tool["is_error"].as_bool().unwrap_or(false)
                }),
            );
        }
    }
}

fn play_dialog(
    dir: &Path,
    record: &Value,
    lines: &mut impl Iterator<Item = String>,
    out: &mut std::io::Stdout,
) {
    let Some(dialog) = record.get("dialog") else {
        return;
    };
    emit(
        out,
        &json!({
            "type": "extension_ui_request",
            "id": dialog["id"],
            "method": dialog["method"],
            "title": dialog["title"],
            "placeholder": dialog["placeholder"]
        }),
    );
    let id = dialog["id"].as_str().unwrap_or_default();
    for line in lines.by_ref() {
        if let Ok(response) = serde_json::from_str::<Value>(&line)
            && response["type"].as_str() == Some("extension_ui_response")
            && response["id"].as_str() == Some(id)
        {
            let _ = std::fs::write(dir.join("dialog-response"), &line);
            break;
        }
    }
}

fn finish_turn(record: &Value, out: &mut std::io::Stdout) {
    emit(
        out,
        &json!({
            "type": "message_end",
            "message": {
                "role": "assistant",
                "content": [],
                "stopReason": record["stopReason"].as_str().unwrap_or("stop"),
                "errorMessage": record["errorMessage"],
                "usage": {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 0, "cost": {"input": 0.0, "output": 0.0, "cacheRead": 0.0, "cacheWrite": 0.0, "total": 0.0}}
            }
        }),
    );
    emit(
        out,
        &json!({"type": "agent_settled", "aborted": record["aborted"].as_bool().unwrap_or(false)}),
    );
}
