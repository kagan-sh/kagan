//! One agent that answers over its own pipes, and the thread that talks to it. Slice 1 speaks
//! text only: a prompt in, message chunks and a stop reason out.
#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]

use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};

use gpui::TestAppContext;
use kg_domain::*;
use serde_json::{Value, json};

use super::{
    Fixture, agent_said, alive, archive, ask_options, assert_quit_leaves_the_turn, drive, ended,
    events, expect_project, expect_thread, finish_quit, gone, kinds_of, op, outcome, read_json,
    stop, stop_and_wait, thread, thread_list, wait_for, wait_for_status, wake_shown,
};
use crate::Workspace;
use crate::lifecycle::recovery::resume_threads;

pub(super) fn turn(chunks: &[&str], stop: &str) -> Value {
    json!({ "chunks": chunks, "stopReason": stop })
}

fn transcript(updates: &Value, stop: &str) -> Value {
    json!({ "updates": updates, "stopReason": stop })
}

fn asking(tool: &Value, options: &Value, stop: &str) -> Value {
    json!({
        "updates": [tool],
        "permission": {
            "toolCall": {"toolCallId": "call_1", "title": "Run the tests", "kind": "execute"},
            "options": options,
        },
        "stopReason": stop,
    })
}

pub(super) fn holding() -> Value {
    json!({ "chunks": [], "hold": true })
}

fn running_tool() -> Value {
    json!({
        "updates": [{
            "sessionUpdate": "tool_call",
            "toolCallId": "call_1",
            "title": "Run the tests",
            "kind": "execute",
            "status": "in_progress",
        }],
        "hold": true,
    })
}

#[cfg(unix)]
fn spawning() -> Value {
    json!({ "chunks": [], "stopReason": "end_turn", "sleep": true })
}

pub(super) struct Agent {
    dir: tempfile::TempDir,
    program: PathBuf,
    previous: Option<std::ffi::OsString>,
}

impl Agent {
    pub(super) fn new(sessions: &[&str], turns: &[Value]) -> Self {
        Self::named("opencode", sessions, turns, None)
    }

    fn recorded(agent: &str, recording: &str) -> Self {
        let record: Value = serde_json::from_str(recording).unwrap();
        if let Some(error) = record.get("error") {
            return Self::named(agent, &[], &[], Some(error.clone()));
        }
        let session = record["session"].as_str().unwrap();
        let turns: Vec<Value> = record["turns"].as_array().cloned().unwrap_or_default();
        let agent = Self::named(agent, &[session], &turns, None);
        if let Some(initialize) = record.get("initialize") {
            std::fs::write(agent.path("initialize.json"), initialize.to_string()).unwrap();
        }
        if let Some(replay) = record.get("replay").and_then(Value::as_array) {
            let lines: String = replay
                .iter()
                .map(|update| update.to_string() + "\n")
                .collect();
            std::fs::write(agent.path("replay.ndjson"), lines).unwrap();
        }
        agent
    }

    fn named(agent: &str, sessions: &[&str], turns: &[Value], refuse: Option<Value>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("sessions"), sessions.join("\n") + "\n").unwrap();
        let turns: Vec<String> = turns
            .iter()
            .map(Value::to_string)
            .map(|line| line + "\n")
            .collect();
        std::fs::write(dir.path().join("turns.ndjson"), turns.concat()).unwrap();
        if let Some(error) = refuse {
            std::fs::write(dir.path().join("refuse"), error.to_string()).unwrap();
        }
        // The fake agent is this test binary, linked under the agent's own name rather than
        // copied: a copy is ~80 MB and a cold, loaded disk made several at once, which is what
        // failed the parallel cold run. No shell is needed either, because the line that runs it
        // carries the arguments that pick `fake_agent`.
        let program = dir.path().join(if cfg!(windows) {
            format!("{agent}.exe")
        } else {
            agent.to_owned()
        });
        if std::fs::hard_link(std::env::current_exe().unwrap(), &program).is_err() {
            std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        }
        // The npm adapters run through `npx`, whose arguments are the launch command's.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let npx = dir.path().join("npx");
            std::fs::write(
                &npx,
                format!(
                    "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$KG_FAKE_ACP_DIR/args\"\nexec '{}' -q --exact tests::acp::fake_agent --nocapture\n",
                    program.display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(&npx, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let previous = std::env::var_os("KG_FAKE_ACP_DIR");
        // SAFETY: nextest runs each test in its own process, so this test owns the variable while
        // the guard is alive, and the agent inherits it.
        unsafe {
            std::env::set_var("KG_FAKE_ACP_DIR", dir.path());
        }
        Self {
            dir,
            program,
            previous,
        }
    }

    pub(super) fn program(&self) -> String {
        format!(
            "\"{}\" -q --exact tests::acp::fake_agent --nocapture",
            self.program.display()
        )
    }

    fn bin(&self) -> &Path {
        self.dir.path()
    }

    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    // What the agent answers `session/new` or `session/load` with, besides the session id.
    pub(super) fn answering(&self, which: &str, answer: &Value) {
        std::fs::write(
            self.path(&format!("answer-{which}.json")),
            answer.to_string(),
        )
        .unwrap();
    }

    fn pid(&self, name: &str, cx: &mut TestAppContext) -> u32 {
        let file = self.path(name);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            cx.run_until_parked();
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            if let Ok(pid) = text.trim().parse() {
                return pid;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the agent never wrote {}",
                file.display()
            );
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(20));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        // SAFETY: see `new`.
        unsafe {
            match self.previous.take() {
                Some(value) => std::env::set_var("KG_FAKE_ACP_DIR", value),
                None => std::env::remove_var("KG_FAKE_ACP_DIR"),
            }
        }
    }
}

pub(super) async fn started(fixture: &Fixture, agent: &Agent, cx: &mut TestAppContext) -> ThreadId {
    let started = expect_thread(fixture.run_acp(&agent.program()), cx).await;
    wait_for_status(&started.id, ThreadStatus::Active, cx).await;
    started.id
}

fn count(kinds: &[EventKind], want: impl Fn(&EventKind) -> bool) -> usize {
    kinds.iter().filter(|kind| want(kind)).count()
}

fn failed(kinds: &[EventKind]) -> Option<String> {
    kinds.iter().find_map(|kind| match kind {
        EventKind::Failed { error } => error.clone(),
        _ => None,
    })
}

fn tool_status(kinds: &[EventKind], id: &str) -> Option<ToolStatus> {
    kinds.iter().rev().find_map(|kind| match kind {
        EventKind::Tool(call) if call.id == id => call.status,
        _ => None,
    })
}

fn newest_at(events: &[Event], want: impl Fn(&EventKind) -> bool) -> Option<Timestamp> {
    events
        .iter()
        .rev()
        .find(|event| want(&event.kind))
        .map(|event| event.at)
}

#[gpui::test]
async fn acp_input_streams_messages_and_ends_the_turn(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_alpha"], &[turn(&["H", "ello"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    let link = thread(&id, cx).await.link;
    assert_eq!(link, Link::Acp);
    op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            attachments: Vec::new(),
            text: "hi".into(),
        }),
        cx,
    )
    .await
    .unwrap();
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert!(agent_said(&kinds).eq("Hello"), "{kinds:?}");
    assert_eq!(
        count(&kinds, |kind| matches!(kind, EventKind::TurnStarted)),
        1
    );
    assert_eq!(
        count(&kinds, |kind| matches!(
            kind,
            EventKind::Message {
                role: Role::User,
                ..
            }
        )),
        1
    );
    assert!(kinds.contains(&EventKind::Waiting), "{kinds:?}");
    assert!(
        kinds
            .iter()
            .position(|kind| matches!(kind, EventKind::Waiting))
            > kinds
                .iter()
                .position(|kind| matches!(kind, EventKind::TurnEnded { .. })),
        "the turn ends before the thread waits: {kinds:?}"
    );
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert_eq!(
        store.conversation(&id).unwrap().unwrap().to_string(),
        "ses_alpha"
    );
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Active);
}

#[gpui::test]
async fn acp_send_reaches_the_agent_like_input(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_send"], &[turn(&["hi"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    op(
        Op::Thread(ThreadOp::Send {
            id: id.clone(),
            text: Some("hi".into()),
            file: None,
        }),
        cx,
    )
    .await
    .unwrap();
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert!(agent_said(&kinds).eq("hi"), "{kinds:?}");
    stop(&id, cx).await;
}

#[gpui::test]
async fn send_records_the_user_seq_when_the_agent_answer_lands_first(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_seq_race"], &[turn(&["hi"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    let db = fixture.dir.path().join("kagan.sqlite3");
    let raced = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _subscription = {
        let raced = raced.clone();
        let thread = id.clone();
        fixture.workspace.handle().subscribe(move |event| {
            if let crate::WorkspaceEvent::Event { event, .. } = event
                && event.thread_id == thread
                && matches!(
                    &event.kind,
                    EventKind::Message {
                        role: Role::User,
                        ..
                    }
                )
                && !raced.load(std::sync::atomic::Ordering::SeqCst)
            {
                raced.store(true, std::sync::atomic::Ordering::SeqCst);
                let mut store = kg_store::Store::open(&db).unwrap();
                store
                    .append_events(
                        &thread,
                        Timestamp(event.at.0 + 1),
                        vec![EventKind::Message {
                            role: Role::Agent,
                            text: "early".into(),
                            message_id: None,
                            origin: None,
                            attachments: Vec::new(),
                        }],
                    )
                    .unwrap();
            }
        })
    };
    op(
        Op::Thread(ThreadOp::Send {
            id: id.clone(),
            text: Some("hi".into()),
            file: None,
        }),
        cx,
    )
    .await
    .unwrap();
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert!(agent_said(&kinds).contains("hi"), "{kinds:?}");
    assert_eq!(users(&kinds), ["hi"]);
    stop(&id, cx).await;
}

#[gpui::test]
async fn the_agents_commands_arrive_whole(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_commands"], &[]);
    std::fs::write(agent.path("modes"), "commands").unwrap();
    let id = started(&fixture, &agent, cx).await;
    let kinds = wait_for(
        &id,
        |kinds| {
            kinds.iter().any(
                |kind| matches!(kind, EventKind::Commands { commands } if !commands.is_empty()),
            )
        },
        cx,
    )
    .await;
    let Some(EventKind::Commands { commands }) = kinds
        .iter()
        .find(|kind| matches!(kind, EventKind::Commands { .. }))
    else {
        panic!("the commands event: {kinds:?}");
    };
    assert_eq!(
        commands,
        &vec![ThreadCommand {
            name: "compact".into(),
            description: "Summarise the conversation".into(),
            hint: Some("What should it keep?".into()),
        }]
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_mention_reaches_the_agent_as_a_resource_link(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let notes = fixture.dir.path().join("notes.md");
    std::fs::write(&notes, "the plan").unwrap();
    let agent = Agent::new(&["ses_links"], &[turn(&["ok"], "end_turn")]);
    std::fs::write(agent.path("modes"), "record_prompt").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "summarise @notes.md", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;

    let prompt = read_json(&agent.path("prompt.json"), cx);
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert_eq!(blocks[0]["type"], "text");
    assert_eq!(blocks[0]["text"], "summarise @notes.md");
    assert_eq!(blocks[1]["type"], "resource_link", "{blocks:?}");
    assert_eq!(blocks[1]["name"], "notes.md");
    assert_eq!(blocks[1]["title"], "notes.md");
    let uri = url::Url::parse(blocks[1]["uri"].as_str().unwrap()).unwrap();
    assert_eq!(
        uri.to_file_path().unwrap(),
        dunce::canonicalize(&notes).unwrap()
    );

    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Message { role: Role::User, attachments, .. }
                if attachments.iter().any(|file| matches!(
                    file,
                    Attachment::File { name, .. } if name == "notes.md"
                ))
        )),
        "the transcript's user message names the file: {kinds:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_thread_or_project_kagan_has_no_record_of_stays_words(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_unknown"], &[turn(&["ok"], "end_turn")]);
    std::fs::write(agent.path("modes"), "record_prompt").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "read @thread:thr_missing and @project:prj_missing", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;

    let prompt = read_json(&agent.path("prompt.json"), cx);
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert_eq!(
        blocks.len(),
        1,
        "an id kagan has no thread or project for is not a link: {blocks:?}"
    );
    let attachments: Vec<kg_domain::Attachment> = kinds
        .iter()
        .find_map(|kind| match kind {
            EventKind::Message {
                role: Role::User,
                attachments,
                ..
            } => Some(attachments.clone()),
            _ => None,
        })
        .expect("the user message");
    assert!(
        attachments.is_empty(),
        "the message carries no attachment: {attachments:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_thread_a_project_and_a_folder_reach_the_agent_where_it_can_open_them(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    std::fs::create_dir(fixture.dir.path().join("src")).unwrap();
    std::fs::write(fixture.dir.path().join("src/main.rs"), "").unwrap();
    let agent = Agent::new(&["ses_kinds"], &[turn(&["ok"], "end_turn")]);
    std::fs::write(agent.path("modes"), "record_prompt").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(
        &id,
        &format!("read @thread:{id}, @project:project and @src/"),
        cx,
    )
    .await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;

    let prompt = read_json(&agent.path("prompt.json"), cx);
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert_eq!(blocks[1]["type"], "resource_link", "{blocks:?}");
    assert_eq!(blocks[1]["uri"], format!("kg://thread/{id}"));
    assert!(
        blocks[1]["description"]
            .as_str()
            .unwrap()
            .contains(&format!("kg thread events {id}")),
        "the agent is told how to read it: {}",
        blocks[1]["description"]
    );
    assert_eq!(blocks[2]["uri"], "kg://project/project");
    assert!(
        blocks[2]["description"]
            .as_str()
            .unwrap()
            .contains("kg project get project")
    );
    assert_eq!(blocks[3]["type"], "resource_link");
    assert_eq!(blocks[3]["name"], "src");
    assert_eq!(blocks[3]["title"], "src/");
    let folder = url::Url::parse(blocks[3]["uri"].as_str().unwrap()).unwrap();
    assert_eq!(
        folder.to_file_path().unwrap(),
        dunce::canonicalize(fixture.dir.path().join("src")).unwrap()
    );

    let attachments: Vec<kg_domain::Attachment> = kinds
        .iter()
        .find_map(|kind| match kind {
            EventKind::Message {
                role: Role::User,
                attachments,
                ..
            } => Some(attachments.clone()),
            _ => None,
        })
        .expect("the user message");
    assert!(
        matches!(
            &attachments[0],
            Attachment::Mention {
                of: kg_domain::MentionOf::Thread,
                ..
            }
        ) && matches!(
            &attachments[1],
            Attachment::Mention {
                of: kg_domain::MentionOf::Project,
                ..
            }
        ) && matches!(
            &attachments[2],
            Attachment::Mention {
                of: kg_domain::MentionOf::Folder,
                ..
            }
        ),
        "{attachments:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_mention_and_a_bare_id_reach_the_agent_as_one_link(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_duplink"], &[turn(&["ok"], "end_turn")]);
    std::fs::write(agent.path("modes"), "record_prompt").unwrap();
    let id = started(&fixture, &agent, cx).await;
    let name = thread(&id, cx).await.title;
    op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: format!("loop {id} back"),
            attachments: vec![Attachment::Mention {
                of: MentionOf::Thread,
                name,
                uri: format!("kg://thread/{id}"),
            }],
        }),
        cx,
    )
    .await
    .unwrap();
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;

    let prompt = read_json(&agent.path("prompt.json"), cx);
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert_eq!(
        blocks
            .iter()
            .filter(|block| block["type"] == "resource_link")
            .count(),
        1,
        "the structured pill and the bare id are one link: {blocks:?}"
    );
    let link = blocks
        .iter()
        .find(|block| block["type"] == "resource_link")
        .unwrap();
    assert_eq!(link["uri"], format!("kg://thread/{id}"));
    let text = blocks[0]["text"].as_str().unwrap();
    assert!(
        text.contains("Referenced threads:"),
        "the agent is told how to read it: {text:?}"
    );

    let (kept_text, kept): (String, Vec<Attachment>) = kinds
        .iter()
        .find_map(|kind| match kind {
            EventKind::Message {
                role: Role::User,
                text,
                attachments,
                ..
            } => Some((text.clone(), attachments.clone())),
            _ => None,
        })
        .expect("the user message");
    assert_eq!(
        kept_text,
        format!("loop {id} back"),
        "the stored words stay clean"
    );
    assert!(
        matches!(
            kept.as_slice(),
            [Attachment::Mention {
                of: MentionOf::Thread,
                ..
            }]
        ),
        "the stored message keeps one mention: {kept:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_prompt_with_only_mentions_queues_behind_a_running_turn(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_mention_held"],
        &[holding(), turn(&["ok"], "end_turn")],
    );
    std::fs::write(agent.path("modes"), "record_prompt").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_first_turn(&id, cx).await;
    let sent = op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "later".into(),
            attachments: vec![Attachment::Mention {
                of: MentionOf::Thread,
                name: "The thread as named".into(),
                uri: format!("kg://thread/{id}"),
            }],
        }),
        cx,
    )
    .await;
    let Ok(OpResult::Text(note)) = sent else {
        panic!("a mention-only prompt waits its turn: {sent:?}");
    };
    assert!(note.contains("Queued"), "{note}");
    let rows = cx.update(|cx| Workspace::global(cx).read(cx).queued(&id).to_vec());
    assert!(
        matches!(
            rows.as_slice(),
            [row] if row.attachments
                == vec![Attachment::Mention {
                    of: MentionOf::Thread,
                    name: "The thread as named".into(),
                    uri: format!("kg://thread/{id}"),
                }]
        ),
        "the waiting message keeps the mention as it came: {rows:?}"
    );
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Message {
                role: Role::User,
                ..
            }
        )),
        "the drained message is in the transcript: {kinds:?}"
    );
    let prompt = read_json(&agent.path("prompt.json"), cx);
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert_eq!(
        blocks
            .iter()
            .filter(|block| block["type"] == "resource_link")
            .count(),
        1,
        "the drained mention reaches the agent as a link: {blocks:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_cancel_ends_the_turn_and_keeps_the_agent(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_beta"], &[holding(), turn(&["again"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    let pid = agent.pid("pid", cx);
    send(&id, "one", cx).await;
    wait_for_first_turn(&id, cx).await;
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Interrupted), cx).await;
    assert!(!kinds.contains(&EventKind::Stopped), "{kinds:?}");
    assert!(alive(pid), "the agent keeps running");
    send(&id, "two", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert!(agent_said(&kinds).contains("again"), "{kinds:?}");
    stop(&id, cx).await;
    assert!(gone(pid), "the agent ends with the thread");
}

#[cfg(unix)]
#[gpui::test]
async fn acp_stop_ends_the_agents_process_tree(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_gamma"], &[spawning()]);
    let id = started(&fixture, &agent, cx).await;
    let pid = agent.pid("pid", cx);
    send(&id, "go", cx).await;
    let sleep = agent.pid("sleep.pid", cx);
    assert!(alive(pid) && alive(sleep), "both run before the stop");
    stop(&id, cx).await;
    let kinds = wait_for(&id, |kinds| kinds.contains(&EventKind::Idle), cx).await;
    assert!(kinds.contains(&EventKind::Stopped), "{kinds:?}");
    assert!(gone(pid), "the agent is gone");
    assert!(gone(sleep), "what the agent started is gone too");
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
}

#[gpui::test]
async fn acp_screen_and_resize_are_refused(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_delta"], &[]);
    let id = started(&fixture, &agent, cx).await;
    for refused in [
        ThreadOp::Screen {
            id: id.clone(),
            terminal: None,
            scrollback: false,
            lines: None,
        },
        ThreadOp::Resize {
            id: id.clone(),
            terminal: None,
            cols: 80,
            rows: 24,
        },
    ] {
        let Err(OpError::Invalid(message)) = op(Op::Thread(refused), cx).await else {
            panic!("a screen op on an ACP thread is refused")
        };
        assert!(message.contains("kg thread events"), "{message}");
    }
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_input_while_a_turn_is_open_waits_for_the_turn(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_epsilon"], &[holding(), turn(&["done"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_first_turn(&id, cx).await;
    let queued = op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            attachments: Vec::new(),
            text: "two".into(),
        }),
        cx,
    )
    .await;
    assert!(
        matches!(queued, Ok(OpResult::Text(ref told)) if told.contains("Queued")),
        "{queued:?}"
    );
    assert_eq!(
        users(&kinds_of(&id, cx).await),
        ["one"],
        "a waiting message is not in the log yet"
    );
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    // The turn ends, so the message written during it goes then.
    let kinds = wait_for(
        &id,
        |kinds| users(kinds) == ["one", "two"] && agent_said(kinds).contains("done"),
        cx,
    )
    .await;
    assert!(ended(&kinds, TurnOutcome::Interrupted), "{kinds:?}");
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_start_again_starts_a_new_session(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_first", "ses_second"], &[]);
    let id = started(&fixture, &agent, cx).await;
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert_eq!(
        store.conversation(&id).unwrap().unwrap().to_string(),
        "ses_first"
    );
    drop(store);
    stop_and_wait(&id, cx).await;
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    let kinds = kinds_of(&id, cx).await;
    assert_eq!(
        count(&kinds, |kind| matches!(kind, EventKind::Started)),
        2,
        "{kinds:?}"
    );
    assert_eq!(
        count(&kinds, |kind| matches!(kind, EventKind::Notice { .. })),
        1,
        "one start writes one notice that the earlier conversation is not restored: {kinds:?}"
    );
    assert!(
        !agent.path("load").exists(),
        "an agent that cannot load is never asked to"
    );
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert_eq!(
        store.conversation(&id).unwrap().unwrap().to_string(),
        "ses_second"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_refused_load_starts_a_new_session_and_says_why(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_first", "ses_second"], &[turn(&["done"], "end_turn")]);
    std::fs::write(agent.path("modes"), "refuse_load\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "hi", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    stop_and_wait(&id, cx).await;
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    let kinds = kinds_of(&id, cx).await;
    let text = kinds
        .iter()
        .find_map(|kind| match kind {
            EventKind::Notice { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .expect("the person is told the load failed");
    assert!(text.contains("could not load"), "{text}");
    assert!(
        text.contains("this conversation is gone"),
        "the agent's own words are why: {text}"
    );
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert_eq!(
        store.conversation(&id).unwrap().unwrap().to_string(),
        "ses_second",
        "a refused load falls back to a new session, and the thread keeps that one"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_recorded_load_replays_without_doubling_the_transcript(cx: &mut TestAppContext) {
    let recording = include_str!("acp/opencode-load.json");
    let fixture = Fixture::new(cx).await;
    let agent = Agent::recorded("opencode", recording);
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(agent.bin(), Path::new(super::program()));
    });
    let id = started(&fixture, &agent, cx).await;
    send(&id, "hi", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert_eq!(agent_said(&kinds), "ready");
    let before: Vec<EventKind> = events(&id, cx)
        .await
        .into_iter()
        .map(|event| event.kind)
        .collect();
    stop_and_wait(&id, cx).await;
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    let asked: Value =
        serde_json::from_str(&std::fs::read_to_string(agent.path("load")).unwrap()).unwrap();
    assert_eq!(
        asked["params"]["sessionId"],
        recorded_session(recording),
        "the load names the conversation the thread stored"
    );
    assert_mcp_server(&asked["params"], &id);
    let kinds = kinds_of(&id, cx).await;
    assert!(
        !kinds
            .iter()
            .any(|kind| matches!(kind, EventKind::Notice { .. })),
        "a load needs no notice about a new chat: {kinds:?}"
    );
    assert_eq!(
        agent_said(&kinds),
        agent_said(&before),
        "the replayed updates are the words already stored, written once: {kinds:?}"
    );
    assert_eq!(
        count(&kinds, |kind| matches!(
            kind,
            EventKind::Message {
                role: Role::Agent,
                ..
            }
        )),
        count(&before, |kind| matches!(
            kind,
            EventKind::Message {
                role: Role::Agent,
                ..
            }
        )),
        "{kinds:?}"
    );
    assert_eq!(conversation(&fixture, &id), recorded_session(recording));
    send(&id, "again", cx).await;
    wait_for(
        &id,
        |kinds| count(kinds, |kind| matches!(kind, EventKind::TurnEnded { .. })) == 2,
        cx,
    )
    .await;
    stop(&id, cx).await;
}

#[cfg(unix)]
#[gpui::test]
async fn an_acp_session_gets_kagan_mcp_and_the_agents_files(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::named("claude", &["ses_mcp"], &[], None);
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(agent.bin(), Path::new(super::program()));
    });
    let id = started(&fixture, &agent, cx).await;
    let asked: Value =
        serde_json::from_str(&std::fs::read_to_string(agent.path("new")).unwrap()).unwrap();
    assert_mcp_server(&asked["params"], &id);
    let note = fixture
        .dir
        .path()
        .join("agent")
        .join("threads")
        .join(&id.0)
        .join("note.txt");
    let note = std::fs::read_to_string(&note).unwrap_or_default();
    assert!(
        note.contains("You are running inside kagan thread"),
        "a chat agent gets the note a terminal thread of it gets: {note}"
    );
    assert!(
        !fixture
            .dir
            .path()
            .join("agent")
            .join("threads")
            .join(&id.0)
            .join("settings.json")
            .exists(),
        "an ACP thread passes no agent flags, so its turn hooks would never run"
    );
    stop(&id, cx).await;
}

fn assert_mcp_server(params: &Value, id: &ThreadId) {
    let server = &params["mcpServers"][0];
    assert_eq!(server["name"], "kagan", "{params}");
    assert_eq!(server["args"], json!(["mcp", "--thread", id.0]), "{params}");
    assert_eq!(
        server["env"][0]["name"], "KG_SOCKET",
        "the server talks to this app: {params}"
    );
}

// The pinned claude adapter reads both from the session: `_meta.claudeCode.options.disallowedTools`
// and the protocol's `systemPrompt` in append mode.
#[cfg(unix)]
fn assert_guard(params: &Value) {
    assert_eq!(
        params["_meta"]["claudeCode"]["options"]["disallowedTools"],
        json!(["Task", "Agent"]),
        "{params}"
    );
    assert_eq!(params["systemPrompt"]["mode"], "append", "{params}");
    let note = params["systemPrompt"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(
        note.contains("You are running inside kagan thread"),
        "the chat appends the same note a terminal thread writes: {params}"
    );
}

#[cfg(unix)]
#[gpui::test]
async fn a_claude_chat_refuses_its_own_subagents_and_appends_the_note(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::named("claude", &["ses_guard"], &[], None);
    write_initialize(
        &agent,
        &json!({ "loadSession": true, "sessionCapabilities": { "systemPrompt": {} } }),
    );
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(agent.bin(), Path::new(super::program()));
    });
    let id = started(&fixture, &agent, cx).await;
    let new = read_json(&agent.path("new"), cx);
    assert_guard(&new["params"]);
    let OpResult::Tools { instructions, .. } =
        op(Op::Thread(ThreadOp::Tools { id: id.clone() }), cx)
            .await
            .unwrap()
    else {
        panic!("tools")
    };
    assert!(
        !instructions
            .unwrap()
            .contains("You are running inside the kagan desktop IDE"),
        "the session carries the note, so the server's instructions leave it out"
    );
    stop_and_wait(&id, cx).await;
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    let load = read_json(&agent.path("load"), cx);
    assert_guard(&load["params"]);
    stop(&id, cx).await;
}

// A chat's launch command takes no flags, so the plugin folder a terminal line passes as
// `--plugin-dir` rides in the session's `_meta` instead.
#[cfg(unix)]
fn assert_plugin(params: &Value, skills: &[String]) {
    let options = &params["_meta"]["claudeCode"]["options"];
    let plugin = &options["plugins"][0];
    assert_eq!(plugin["type"], "local", "{params}");
    let folder = Path::new(plugin["path"].as_str().unwrap_or_default());
    assert!(
        folder.join(".claude-plugin/plugin.json").is_file(),
        "the session offers kagan's plugin folder: {params}"
    );
    for name in skills {
        assert!(
            folder.join("skills").join(name).join("SKILL.md").is_file(),
            "{name} is in the plugin the session offers: {params}"
        );
    }
}

#[cfg(unix)]
#[gpui::test]
async fn a_claude_chat_session_offers_kagans_skills_as_a_plugin(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::named("claude", &["ses_plugin"], &[], None);
    write_initialize(
        &agent,
        &json!({ "loadSession": true, "sessionCapabilities": { "systemPrompt": {} } }),
    );
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(agent.bin(), Path::new(super::program()));
    });
    let id = started(&fixture, &agent, cx).await;
    let OpResult::Skills { skills, .. } = op(
        Op::Skill(SkillOp::List {
            project_id: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("skills")
    };
    let names: Vec<String> = skills.iter().map(|skill| skill.name.clone()).collect();
    assert_plugin(&read_json(&agent.path("new"), cx)["params"], &names);
    stop_and_wait(&id, cx).await;
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    assert_plugin(&read_json(&agent.path("load"), cx)["params"], &names);
    stop(&id, cx).await;
}

#[cfg(unix)]
#[gpui::test]
async fn agent_integration_off_leaves_a_claude_chat_without_the_guard(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    op(
        Op::Preference(PreferenceOp::Set {
            key: "agent-integration".into(),
            value: json!(false),
        }),
        cx,
    )
    .await
    .unwrap();
    let agent = Agent::named("claude", &["ses_plain"], &[], None);
    write_initialize(
        &agent,
        &json!({ "sessionCapabilities": { "systemPrompt": {} } }),
    );
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(agent.bin(), Path::new(super::program()));
    });
    let id = started(&fixture, &agent, cx).await;
    let new = read_json(&agent.path("new"), cx);
    assert!(
        new["params"]["_meta"].is_null(),
        "the person turned integration off: {new}"
    );
    assert!(
        new["params"]["systemPrompt"].is_null(),
        "the person turned integration off: {new}"
    );
    stop(&id, cx).await;
}

#[cfg(unix)]
#[gpui::test]
async fn a_claude_chat_sends_no_prompt_to_an_agent_without_the_capability(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::named("claude", &["ses_quiet"], &[], None);
    std::fs::write(agent.path("initialize.json"), "{}").unwrap();
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(agent.bin(), Path::new(super::program()));
    });
    let id = started(&fixture, &agent, cx).await;
    let new = read_json(&agent.path("new"), cx);
    assert!(
        new["params"]["systemPrompt"].is_null(),
        "the spec forbids a system prompt the agent does not advertise: {new}"
    );
    assert_eq!(
        new["params"]["_meta"]["claudeCode"]["options"]["disallowedTools"],
        json!(["Task", "Agent"]),
        "the tool guard does not depend on the prompt capability: {new}"
    );
    let OpResult::Tools { instructions, .. } =
        op(Op::Thread(ThreadOp::Tools { id: id.clone() }), cx)
            .await
            .unwrap()
    else {
        panic!("tools")
    };
    assert!(
        instructions
            .unwrap()
            .contains("You are running inside the kagan desktop IDE"),
        "with no system prompt the server's instructions are the note's only channel"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_claude_without_npx_is_refused_before_the_thread_starts(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let dir = tempfile::tempdir().unwrap();
    stub(dir.path(), "claude");
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(dir.path(), Path::new(super::program()));
    });
    let refused = op(fixture.run_acp("claude"), cx).await;
    assert!(
        matches!(refused, Err(OpError::Invalid(ref message)) if message.contains("npx") && message.contains("was not found")),
        "{refused:?}"
    );
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert!(
        store.all_threads().unwrap().is_empty(),
        "the run is refused before the thread exists"
    );
}

fn stub(dir: &Path, name: &str) {
    let path = if cfg!(windows) {
        dir.join(format!("{name}.bat"))
    } else {
        dir.join(name)
    };
    let text = if cfg!(windows) {
        "@exit 0\r\n"
    } else {
        "#!/bin/sh\nexit 0\n"
    };
    std::fs::write(&path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[gpui::test]
async fn acp_agent_that_quits_is_gone_and_a_prompt_is_refused(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_eta"],
        &[json!({ "chunks": ["bye"], "stopReason": "end_turn", "quit": true })],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    wait_for_status(&id, ThreadStatus::Idle, cx).await;
    refused_prompt_after_end(&id, cx).await;
}

// The other way an agent goes: it says its last word and its process ends with a code. `exit_end`
// settles that thread on Error and a Failed event, which is how the person learns it was not a
// clean goodbye.
#[gpui::test]
async fn acp_an_agent_that_ends_badly_keeps_its_words_and_takes_no_prompt(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_bad_end"],
        &[json!({ "chunks": ["the last word"], "stopReason": "end_turn", "exit": 3 })],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let kinds = wait_for(&id, |kinds| failed(kinds).is_some(), cx).await;
    assert_eq!(
        agent_said(&kinds),
        "the last word",
        "the agent's last frames are read before it ends: {kinds:?}"
    );
    assert!(
        failed(&kinds).is_some_and(|error| error.contains("code 3")),
        "the person is told how it ended: {kinds:?}"
    );
    wait_for_status(&id, ThreadStatus::Error, cx).await;
    refused_prompt_after_end(&id, cx).await;
}

// An agent that ends cleanly while cutting the pipe kagan writes to still ended cleanly: the
// lines it printed for itself as it went are not the agent's failure.
#[gpui::test]
async fn acp_an_exit_that_closes_the_pipe_is_still_a_clean_exit(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_shut"],
        &[json!({
            "chunks": ["bye"],
            "stopReason": "end_turn",
            "shut_in": true,
            "quit": true,
        })],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    wait_for_status(&id, ThreadStatus::Idle, cx).await;
}

#[gpui::test]
async fn acp_an_answer_that_ends_with_the_agent_is_kept(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_last_word"],
        &[json!({
            "chunks": ["the last word"],
            "stopReason": "end_turn",
            "quit": true,
        })],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert_eq!(
        agent_said(&kinds),
        "the last word",
        "the agent's last frames are read before its output ends: {kinds:?}"
    );
    wait_for_status(&id, ThreadStatus::Idle, cx).await;
}

#[gpui::test]
async fn acp_events_are_the_transcript(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_zeta"], &[turn(&["one ", "two"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "read it", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let transcript: Vec<Event> = events(&id, cx)
        .await
        .into_iter()
        .filter(|event| {
            matches!(
                event.kind,
                EventKind::Message {
                    role: Role::Agent,
                    ..
                }
            )
        })
        .collect();
    assert_eq!(
        transcript
            .iter()
            .map(|event| match &event.kind {
                EventKind::Message { text, .. } => text.as_str(),
                _ => unreachable!(),
            })
            .collect::<String>(),
        "one two"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_a_session_id_kagan_cannot_store_is_said(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&[""], &[]);
    let started = expect_thread(fixture.run_acp(&agent.program()), cx).await;
    wait_for_status(&started.id, ThreadStatus::Active, cx).await;
    let kinds = kinds_of(&started.id, cx).await;
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Notice {
                severity: NoticeSeverity::Warning,
                text
            } if text.contains("cannot store")
        )),
        "the person is told why the session is not kept: {kinds:?}"
    );
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert!(store.conversation(&started.id).unwrap().is_none());
    stop(&started.id, cx).await;
}

#[gpui::test]
async fn acp_message_ids_are_kept_with_their_chunks(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_ids"], &[turn(&["a", "b"], "end_turn")]);
    std::fs::write(agent.path("modes"), "ids\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    // Two chunks written a line at a time are one row when both have arrived before the log is
    // read and two when they have not; `a_burst_of_one_message_becomes_one_write` pins which, and
    // this test pins the id each row keeps.
    let mut said = String::new();
    let mut ids = Vec::new();
    for event in events(&id, cx).await {
        if let EventKind::Message {
            role: Role::Agent,
            text,
            message_id,
            ..
        } = event.kind
        {
            said.push_str(&text);
            ids.push(message_id);
        }
    }
    assert_eq!(said, "ab", "every chunk is kept, in order");
    assert!(
        ids.iter().all(|id| id.as_deref() == Some("msg_1")),
        "each chunk keeps the message id the agent gave it: {ids:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_an_echo_of_the_prompt_is_not_drawn(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_echo"], &[turn(&["done"], "end_turn")]);
    std::fs::write(agent.path("modes"), "echo\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert_eq!(agent_said(&kinds), "done", "{kinds:?}");
    assert!(
        !kinds.iter().any(
            |kind| matches!(kind, EventKind::Message { text, .. } if text.contains("echo me"))
        ),
        "the agent's echo of the prompt is not a second message: {kinds:?}"
    );
    stop(&id, cx).await;
}

fn allow_options() -> Value {
    json!([
        {"optionId": "reject-once", "name": "Deny", "kind": "reject_once"},
        {"optionId": "allow-once", "name": "Allow once", "kind": "allow_once"},
        {"optionId": "allow-always", "name": "Always allow", "kind": "allow_always"}
    ])
}

fn calling() -> Value {
    json!({
        "sessionUpdate": "tool_call",
        "toolCallId": "call_1",
        "title": "Run the tests",
        "kind": "execute",
        "status": "in_progress",
        "rawInput": {"command": "cargo t"}
    })
}

async fn asked(id: &ThreadId, cx: &mut TestAppContext) -> PendingInteraction {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if let Some(interaction) = super::pending(id, cx).await.into_iter().next() {
            return interaction;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the agent's question was never raised"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn heard_in(path: &Path, cx: &mut TestAppContext) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if let Ok(text) = std::fs::read_to_string(path) {
            // The fake writes the file with `fs::write`, so it can be seen empty first.
            if !text.trim().is_empty() {
                return text;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the agent never wrote {}",
            path.display()
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn one_thought(kinds: &[EventKind]) {
    let thoughts: Vec<_> = kinds
        .iter()
        .filter_map(|kind| match kind {
            EventKind::Thought { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(thoughts.concat(), "look first before", "{kinds:?}");
}

fn a_read_call_and_its_update(kinds: &[EventKind]) {
    let tools: Vec<_> = kinds
        .iter()
        .filter(|kind| matches!(kind, EventKind::Tool(ToolCall { .. })))
        .collect();
    assert_eq!(tools.len(), 2, "{kinds:?}");
    let EventKind::Tool(ToolCall {
        id: call,
        name,
        kind,
        title,
        status,
        input,
        locations,
        ..
    }) = tools[0]
    else {
        unreachable!()
    };
    assert_eq!(call, "t1");
    assert_eq!(name.as_deref(), Some("read_file"));
    assert_eq!(kind, &Some(ToolKind::Read));
    assert_eq!(title.as_deref(), Some("Read file auth.spec.ts"));
    assert_eq!(status, &Some(ToolStatus::InProgress));
    assert_eq!(
        input,
        &Some(json!({"file_path": "auth.spec.ts"})),
        "the ACP raw input is kept as it arrived"
    );
    assert_eq!(
        locations,
        &vec![ToolLocation {
            path: "/work/auth.spec.ts".into(),
            line: Some(41),
        }]
    );
    let EventKind::Tool(ToolCall {
        id: call,
        title,
        status,
        output,
        diff,
        input,
        ..
    }) = tools[1]
    else {
        unreachable!()
    };
    assert_eq!(call, "t1");
    assert_eq!(status, &Some(ToolStatus::Completed));
    assert_eq!(output.as_deref(), Some("line one\nline two"));
    assert_eq!(
        diff,
        &vec![ToolDiff {
            path: "/work/auth.spec.ts".into(),
            old: Some("old".into()),
            new: "new".into(),
        }]
    );
    assert!(title.is_none(), "an update need not repeat the title");
    assert!(input.is_none(), "an update need not repeat the input");
}

#[gpui::test]
async fn acp_thought_and_tool_updates_fill_the_log(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_tool"],
        &[transcript(
            &json!([
                {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "look first"}},
                {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": " before"}},
                {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "t1",
                    "name": "read_file",
                    "title": "Read file auth.spec.ts",
                    "kind": "read",
                    "status": "in_progress",
                    "rawInput": {"file_path": "auth.spec.ts"},
                    "locations": [{"path": "/work/auth.spec.ts", "line": 41}]
                },
                {
                    "sessionUpdate": "tool_call_update",
                    "toolCallId": "t1",
                    "status": "completed",
                    "content": [
                        {"type": "content", "content": {"type": "text", "text": "line one\nline two"}},
                        {"type": "diff", "path": "/work/auth.spec.ts", "oldText": "old", "newText": "new"}
                    ]
                }
            ]),
            "end_turn",
        )],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    one_thought(&kinds);
    a_read_call_and_its_update(&kinds);
    let ats: Vec<_> = events(&id, cx).await.iter().map(|event| event.at).collect();
    assert!(
        ats.windows(2).all(|pair| pair[0] <= pair[1]),
        "the log keeps the order things happened: {ats:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_thoughts_flush_before_the_message_that_follows(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_thought_first"],
        &[transcript(
            &json!([
                {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "one "}},
                {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "two "}},
                {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "answer"}},
            ]),
            "end_turn",
        )],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let logged = events(&id, cx).await;
    let thought_at = |text: &str| {
        logged.iter().find_map(|event| match &event.kind {
            EventKind::Thought { text: got, .. } if got == text => Some(event.seq),
            _ => None,
        })
    };
    let message_at = logged.iter().find_map(|event| match &event.kind {
        EventKind::Message { text, .. } if text == "answer" => Some(event.seq),
        _ => None,
    });
    let (Some(one), Some(two), Some(answer)) = (thought_at("one "), thought_at("two "), message_at)
    else {
        panic!("thoughts and the message are all logged: {logged:?}");
    };
    assert!(
        one < answer && two < answer,
        "both thoughts stay below the message: {logged:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_mcp_and_skill_calls_are_plain_tool_events(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_mcp"],
        &[transcript(
            &json!([
                {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "m1",
                    "name": "mcp__github__create_issue",
                    "title": "Create issue",
                    "kind": "other",
                    "status": "completed",
                    "rawInput": {"repo": "acme/webapp"}
                },
                {
                    "sessionUpdate": "tool_call",
                    "toolCallId": "s1",
                    "name": "skill_load",
                    "title": "load skill rust-review",
                    "kind": "other",
                    "status": "completed",
                    "rawInput": {"name": "rust-review"}
                }
            ]),
            "end_turn",
        )],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let calls: Vec<_> = kinds
        .iter()
        .filter_map(|kind| match kind {
            EventKind::Tool(ToolCall { name, input, .. }) => Some((name.clone(), input.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        calls,
        vec![
            (
                Some("mcp__github__create_issue".into()),
                Some(json!({"repo": "acme/webapp"}))
            ),
            (
                Some("skill_load".into()),
                Some(json!({"name": "rust-review"}))
            ),
        ],
        "{kinds:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_plan_and_usage_are_events(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_plan"],
        &[transcript(
            &json!([
                {
                    "sessionUpdate": "plan",
                    "entries": [
                        {"content": "Read the test", "priority": "high", "status": "completed"},
                        {"content": "Find the race", "priority": "medium", "status": "in_progress"},
                        {"content": "Fix it", "priority": "low", "status": "pending"}
                    ]
                },
                {"sessionUpdate": "usage_update", "used": 12000, "size": 200_000}
            ]),
            "end_turn",
        )],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let plan = kinds.iter().find_map(|kind| match kind {
        EventKind::Plan { entries } => Some(entries.clone()),
        _ => None,
    });
    assert_eq!(
        plan,
        Some(vec![
            PlanEntry {
                text: "Read the test".into(),
                status: PlanStatus::Completed,
            },
            PlanEntry {
                text: "Find the race".into(),
                status: PlanStatus::InProgress,
            },
            PlanEntry {
                text: "Fix it".into(),
                status: PlanStatus::Pending,
            },
        ]),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&EventKind::Usage {
            used: 12000,
            size: 200_000,
        }),
        "{kinds:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_approval_allow_once_answers_the_agent(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_allow"],
        &[asking(&calling(), &allow_options(), "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let interaction = asked(&id, cx).await;
    assert!(
        interaction.title.contains("wants to run a command"),
        "{}",
        interaction.title
    );
    assert_eq!(
        interaction.options,
        vec![
            InteractionOption {
                id: "reject-once".into(),
                label: "Deny".into(),
                description: None,
                role: Some(OptionRole::Destructive),
            },
            InteractionOption {
                id: "allow-once".into(),
                label: "Allow once".into(),
                description: None,
                role: Some(OptionRole::Primary),
            },
            InteractionOption {
                id: "allow-always".into(),
                label: "Always allow".into(),
                description: None,
                role: None,
            },
        ],
        "the agent's labels and order stay as they are"
    );
    let kinds = kinds_of(&id, cx).await;
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Tool(ToolCall {
                approval: Some(approval),
                status: Some(ToolStatus::Pending),
                ..
            }) if approval == &interaction.id
        )),
        "the tool row links to its question: {kinds:?}"
    );
    cx.update(|cx| Workspace::answer(&id, interaction.id, "allow-once".into(), cx))
        .await
        .unwrap();
    let answer = heard_in(&agent.path("answer"), cx);
    assert_eq!(answer.trim(), "allow-once");
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert!(
        super::pending(&id, cx).await.is_empty(),
        "the question is gone once answered"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_a_permission_request_names_its_command_in_the_question(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_detail"],
        &[json!({
            "updates": [calling()],
            "permission": {
                "toolCall": {
                    "toolCallId": "call_1",
                    "title": "Run the tests",
                    "kind": "execute",
                    "rawInput": {"CommandLine": "cargo t -p kg-core"},
                    "locations": [{"path": "/work/kagan"}],
                },
                "options": allow_options(),
            },
            "stopReason": "end_turn",
        })],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let interaction = asked(&id, cx).await;
    let detail = interaction.detail.expect("the question names what it asks");
    assert_eq!(
        detail.command.as_deref(),
        Some("cargo t -p kg-core"),
        "{detail:?}"
    );
    assert_eq!(detail.path.as_deref(), Some("/work/kagan"), "{detail:?}");
    cx.update(|cx| Workspace::answer(&id, interaction.id, "allow-once".into(), cx))
        .await
        .unwrap();
    let answer = heard_in(&agent.path("answer"), cx);
    assert_eq!(answer.trim(), "allow-once");
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_configured_cli_kg_command_is_auto_allowed_without_a_card(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let cli = fixture
        .workspace
        .update(cx, |workspace, _| workspace.cli.clone());
    let command = format!("{} thread list", cli.display());
    let tool_call = json!({
        "toolCallId": "call_1",
        "title": "Run the tests",
        "kind": "execute",
        "rawInput": {"CommandLine": command},
    });
    let agent = Agent::new(
        &["ses_cli_allow"],
        &[json!({
            "updates": [{
                "sessionUpdate": "tool_call",
                "toolCallId": "call_1",
                "title": "Run the tests",
                "kind": "execute",
                "status": "in_progress",
                "rawInput": {"CommandLine": command.clone()},
            }],
            "permission": {
                "toolCall": tool_call,
                "options": allow_options(),
            },
            "stopReason": "end_turn",
        })],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let answer = heard_in(&agent.path("answer"), cx);
    assert_eq!(answer.trim(), "allow-once");
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert!(
        super::pending(&id, cx).await.is_empty(),
        "the configured kg command is answered without an approval card"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_approval_deny_answers_the_agent(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_deny"],
        &[asking(&calling(), &allow_options(), "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let interaction = asked(&id, cx).await;
    cx.update(|cx| Workspace::answer(&id, interaction.id, "reject-once".into(), cx))
        .await
        .unwrap();
    let answer = heard_in(&agent.path("answer"), cx);
    assert_eq!(answer.trim(), "reject-once");
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_cancel_withdraws_the_approval(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_withdraw"],
        &[asking(&calling(), &allow_options(), "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    let pid = agent.pid("pid", cx);
    send(&id, "go", cx).await;
    let interaction = asked(&id, cx).await;
    assert!(
        !interaction.options.is_empty(),
        "the question shows the agent's options before it is withdrawn"
    );
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Interrupted), cx).await;
    assert!(
        super::pending(&id, cx).await.is_empty(),
        "the card goes the moment the person cancels"
    );
    assert!(
        !agent.path("answer").exists(),
        "a withdrawn question never reaches the agent"
    );
    assert!(alive(pid), "the agent keeps running");
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_cancel_withdraws_the_agent_approval_and_leaves_the_threads_question(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_cancel_ask"],
        &[asking(&calling(), &allow_options(), "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let approval = asked(&id, cx).await;
    let option = |id: &str| InteractionOption {
        id: id.into(),
        label: id.into(),
        description: None,
        role: None,
    };
    let ask = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: id.clone(),
                title: "Which way?".into(),
                options: vec![option("left"), option("right")],
                describe: Vec::new(),
                other: false,
                fields: None,
            }),
            cx,
        )
    });
    for _ in 0..400 {
        cx.run_until_parked();
        if super::pending(&id, cx).await.len() == 2 {
            break;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(1));
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let asked_by_agent = super::pending(&id, cx)
        .await
        .into_iter()
        .map(|pending| pending.id.0)
        .find(|id| id != &approval.id.0)
        .expect("the question the agent asked");
    assert_eq!(
        super::pending(&id, cx).await.len(),
        2,
        "both questions wait"
    );
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Interrupted), cx).await;
    let pending = super::pending(&id, cx).await;
    assert_eq!(
        pending.len(),
        1,
        "cancel took the agent's card only: {pending:?}"
    );
    assert_eq!(pending[0].id.to_string(), asked_by_agent);
    assert_ne!(pending[0].id, approval.id);
    // The question the agent asked through kagan still has its waiter.
    let question = PendingInteractionId(asked_by_agent);
    cx.update(|cx| Workspace::answer(&id, question, "left".into(), cx))
        .await
        .unwrap();
    assert!(super::pending(&id, cx).await.is_empty());
    let OpResult::Answered { option, text } = ask.await.unwrap() else {
        panic!("asked");
    };
    assert_eq!((option.as_str(), text.as_str()), ("left", "left"));
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_an_agent_that_hangs_up_with_a_question_open_leaves_nothing_waiting(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_hangup"],
        &[json!({
            "updates": [calling()],
            "permission": {
                "toolCall": {"toolCallId": "call_1", "title": "Run the tests", "kind": "execute"},
                "options": allow_options(),
                "hangup": true,
            },
            "stopReason": "end_turn",
        })],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let interaction = asked(&id, cx).await;
    assert!(
        interaction.title.contains("wants to run a command"),
        "{}",
        interaction.title
    );
    std::fs::write(agent.path("hangup"), "").unwrap();
    wait_for_status(&id, ThreadStatus::Idle, cx).await;
    assert!(
        super::pending(&id, cx).await.is_empty(),
        "the agent's exit takes its question with it"
    );
    assert!(
        !super::busy_of(&fixture, &id, cx),
        "and the thread is not left waiting on an answer"
    );
}

#[gpui::test]
async fn acp_stop_with_a_question_open_leaves_nothing_waiting(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_stop_ask"],
        &[asking(&calling(), &allow_options(), "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let interaction = asked(&id, cx).await;
    assert!(!interaction.options.is_empty());
    stop(&id, cx).await;
    assert!(
        super::pending(&id, cx).await.is_empty(),
        "the stopped thread has no question"
    );
    assert!(!agent.path("answer").exists(), "nobody answered it");
}

#[gpui::test]
async fn acp_a_question_left_open_when_the_turn_ends_goes_with_it(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_abandon"],
        &[json!({
            "updates": [calling()],
            "permission": {
                "toolCall": {"toolCallId": "call_1", "title": "Run the tests", "kind": "execute"},
                "options": allow_options(),
                "abandon": true,
            },
            "stopReason": "end_turn",
        })],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert!(
        super::pending(&id, cx).await.is_empty(),
        "a question the agent left behind does not outlive its turn"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_a_permission_request_with_no_options_is_cancelled(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_noopt"],
        &[asking(&calling(), &json!([]), "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert!(
        super::pending(&id, cx).await.is_empty(),
        "a request with nothing to choose is never raised"
    );
    let refused = heard_in(&agent.path("refused"), cx);
    assert!(refused.contains("cancelled"), "{refused}");
    stop(&id, cx).await;
}

#[gpui::test]
async fn acp_agent_that_fails_before_its_session_leaves_an_error(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_none"], &[]);
    std::fs::write(agent.path("modes"), "fail_init\n").unwrap();
    let started = expect_thread(fixture.run_acp(&agent.program()), cx).await;
    wait_for_status(&started.id, ThreadStatus::Error, cx).await;
    let kinds = kinds_of(&started.id, cx).await;
    let error = failed(&kinds).expect("the person is told why");
    assert!(error.contains("cannot start"), "{error}");
    assert!(
        kinds.contains(&EventKind::Exited {
            code: Some(3),
            signal: None
        }),
        "{kinds:?}"
    );
    assert!(!kinds.contains(&EventKind::Started), "{kinds:?}");
}

#[gpui::test]
async fn acp_agent_that_crashes_says_why_it_did(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_crash"],
        &[json!({
            "chunks": [],
            "stopReason": "end_turn",
            "stderr": ["no model is configured"],
            "exit": 3,
        })],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let kinds = wait_for(&id, |kinds| failed(kinds).is_some(), cx).await;
    let error = failed(&kinds).unwrap();
    assert!(error.contains("code 3"), "{error}");
    assert!(error.contains("no model is configured"), "{error}");
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Error);
}

#[cfg(unix)]
#[gpui::test]
async fn acp_agent_killed_mid_turn_is_a_failure_not_a_finish(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_killed"],
        &[json!({ "chunks": [], "hold": true, "signal": true })],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let kinds = wait_for(&id, |kinds| failed(kinds).is_some(), cx).await;
    let error = failed(&kinds).unwrap();
    assert!(error.contains("signal 9"), "{error}");
    assert!(!ended(&kinds, TurnOutcome::Completed), "{kinds:?}");
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Error);
}

#[gpui::test]
async fn acp_stop_while_starting_ends_the_agent(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_hang"], &[]);
    std::fs::write(agent.path("modes"), "hang_init\n").unwrap();
    let started = expect_thread(fixture.run_acp(&agent.program()), cx).await;
    let pid = agent.pid("pid", cx);
    assert_eq!(thread(&started.id, cx).await.status, ThreadStatus::Starting);
    stop_and_wait(&started.id, cx).await;
    assert!(gone(pid), "the agent ends with the stop");
    let kinds = kinds_of(&started.id, cx).await;
    assert!(!kinds.contains(&EventKind::Started), "{kinds:?}");
}

#[gpui::test]
async fn acp_stop_during_an_open_turn_asks_for_nothing(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_stop"], &[holding()]);
    let id = started(&fixture, &agent, cx).await;
    let pid = agent.pid("pid", cx);
    send(&id, "one", cx).await;
    wait_for_first_turn(&id, cx).await;
    stop(&id, cx).await;
    let kinds = wait_for(&id, |kinds| kinds.contains(&EventKind::Idle), cx).await;
    assert!(kinds.contains(&EventKind::Stopped), "{kinds:?}");
    assert!(ended(&kinds, TurnOutcome::Interrupted), "{kinds:?}");
    assert!(
        !agent.path("cancelled").exists(),
        "Stop ends the agent; it does not ask it to cancel first"
    );
    assert!(gone(pid), "the agent ends with the thread");
    let idle = kinds
        .iter()
        .position(|kind| matches!(kind, EventKind::Idle))
        .unwrap();
    assert_eq!(
        idle,
        kinds.len() - 1,
        "nothing is written after idle: {kinds:?}"
    );
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
}

#[gpui::test]
async fn acp_quit_leaves_the_turn_to_resume(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_quit"], &[holding()]);
    write_initialize(&agent, &json!({ "loadSession": true }));
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_first_turn(&id, cx).await;
    let quitting = cx.update(Workspace::stop_for_quit);
    finish_quit(cx, quitting).await;
    assert_quit_leaves_the_turn(&kinds_of(&id, cx).await);
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert!(
        resume_threads(&store).unwrap().contains(&id),
        "the next open resumes it"
    );
    assert_eq!(
        store.conversation(&id).unwrap().unwrap().to_string(),
        "ses_quit"
    );
    drop(store);
    let fixture = fixture.restart(cx, |_| {}).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    wake_shown(&id, cx).await.unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    let asked: Value =
        serde_json::from_str(&std::fs::read_to_string(agent.path("load")).unwrap()).unwrap();
    assert_eq!(
        asked["params"]["sessionId"], "ses_quit",
        "the resume loads the conversation the thread stored"
    );
    stop(&id, cx).await;
    drop(fixture);
}

#[gpui::test]
async fn a_quit_while_a_tool_runs_closes_the_turn_at_the_next_open(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_stale"], &[running_tool()]);
    write_initialize(&agent, &json!({ "loadSession": true }));
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(
        &id,
        |kinds| tool_status(kinds, "call_1") == Some(ToolStatus::InProgress),
        cx,
    )
    .await;
    let quitting = cx.update(Workspace::stop_for_quit);
    finish_quit(cx, quitting).await;
    assert_quit_leaves_the_turn(&kinds_of(&id, cx).await);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(60));
    let fixture = fixture.restart(cx, |_| {}).await;
    cx.run_until_parked();
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Interrupted), cx).await;
    assert_eq!(
        count(&kinds, |kind| matches!(kind, EventKind::Started)),
        1,
        "the next open does not start it: {kinds:?}"
    );
    assert_eq!(
        tool_status(&kinds, "call_1"),
        Some(ToolStatus::Interrupted),
        "the call no agent can end is closed with the turn: {kinds:?}"
    );
    let closed = events(&id, cx).await;
    let seen = newest_at(&closed, |kind| *kind == EventKind::Idle).expect("the quit's idle");
    let end = newest_at(&closed, |kind| matches!(kind, EventKind::TurnEnded { .. }))
        .expect("the turn's end");
    assert_eq!(
        end, seen,
        "the turn ends when the thread was last seen, not an hour after it: {closed:?}"
    );
    drop(fixture);
}

#[gpui::test]
async fn an_archived_thread_closes_the_turn_and_its_parent_hears_one_end(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (parent, _reap) = super::started(&fixture, super::program(), cx).await;
    wait_for_status(&parent, ThreadStatus::Active, cx).await;
    let agent = Agent::new(&["ses_archived"], &[running_tool()]);
    write_initialize(&agent, &json!({ "loadSession": true }));
    let Op::Thread(ThreadOp::Run(mut run)) = fixture.run_acp(&agent.program()) else {
        panic!("a run")
    };
    run.parent_thread_id = Some(parent.clone());
    let started = expect_thread(Op::Thread(ThreadOp::Run(run)), cx).await;
    let id = started.id;
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    send(&id, "one", cx).await;
    wait_for(
        &id,
        |kinds| tool_status(kinds, "call_1") == Some(ToolStatus::InProgress),
        cx,
    )
    .await;
    archive(&id, cx).await;
    assert!(thread(&id, cx).await.archived_at.is_some());
    // Under the archive grace, so the program is still the crash's, not the sweep's.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(3));
    let fixture = fixture.restart(cx, |_| {}).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Interrupted), cx).await;
    assert_eq!(
        tool_status(&kinds, "call_1"),
        Some(ToolStatus::Interrupted),
        "an archived thread's call is closed too: {kinds:?}"
    );
    assert!(
        failed(&kinds).is_some(),
        "an archived thread left running still fails: {kinds:?}"
    );
    let closed = events(&id, cx).await;
    let seen = newest_at(&closed, |kind| matches!(kind, EventKind::Archived))
        .expect("the archive that ended the log");
    let end = newest_at(&closed, |kind| matches!(kind, EventKind::TurnEnded { .. }))
        .expect("the turn's end");
    assert_eq!(
        end, seen,
        "the close carries the last time the thread was seen"
    );
    let notes: Vec<_> = events(&parent, cx)
        .await
        .into_iter()
        .filter(|event| matches!(event.kind, EventKind::Notice { .. }))
        .collect();
    assert_eq!(
        notes.len(),
        1,
        "the parent hears one end for the child: {notes:?}"
    );
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Error);
    drop(fixture);
}

#[gpui::test]
async fn a_parent_hears_a_child_was_interrupted_by_a_restart(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (parent, _reap) = super::started(&fixture, super::program(), cx).await;
    wait_for_status(&parent, ThreadStatus::Active, cx).await;
    let agent = Agent::new(&["ses_child"], &[holding()]);
    write_initialize(&agent, &json!({ "loadSession": true }));
    let Op::Thread(ThreadOp::Run(mut run)) = fixture.run_acp(&agent.program()) else {
        panic!("a run")
    };
    run.parent_thread_id = Some(parent.clone());
    let started = expect_thread(Op::Thread(ThreadOp::Run(run)), cx).await;
    wait_for_status(&started.id, ThreadStatus::Active, cx).await;
    send(&started.id, "one", cx).await;
    wait_for(
        &started.id,
        |kinds| count(kinds, |kind| matches!(kind, EventKind::TurnStarted)) == 1,
        cx,
    )
    .await;
    let quitting = cx.update(Workspace::stop_for_quit);
    finish_quit(cx, quitting).await;
    let fixture = fixture.restart(cx, |_| {}).await;
    cx.run_until_parked();
    assert_eq!(thread(&started.id, cx).await.status, ThreadStatus::Idle);
    let heard = events(&parent, cx).await.into_iter().any(|event| {
        matches!(event.kind, EventKind::Notice { text, .. }
                if text.contains("was interrupted by a restart"))
    });
    assert!(heard, "the parent hears why its child's turn stopped");
    drop(fixture);
}

#[gpui::test]
async fn an_event_moves_the_threads_updated_at(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_time"], &[holding()]);
    let id = started(&fixture, &agent, cx).await;
    let before = thread(&id, cx).await.updated_at;
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    send(&id, "one", cx).await;
    let after = thread(&id, cx).await.updated_at;
    assert!(
        after > before,
        "an event moves the thread's clock: {after:?} after {before:?}"
    );
    drop(fixture);
}

#[gpui::test]
async fn acp_a_hung_handshake_ends_with_a_reason(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_hung"], &[]);
    std::fs::write(agent.path("modes"), "hang_init\n").unwrap();
    let started = expect_thread(fixture.run_acp(&agent.program()), cx).await;
    let pid = agent.pid("pid", cx);
    assert_eq!(thread(&started.id, cx).await.status, ThreadStatus::Starting);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(50));
    wait_for_status(&started.id, ThreadStatus::Error, cx).await;
    let error = failed(&kinds_of(&started.id, cx).await).expect("the person is told why");
    assert!(error.contains("stopped responding"), "{error}");
    assert!(gone(pid), "the agent that never answered is gone");
}

#[gpui::test]
async fn acp_a_prompt_that_cannot_be_sent_writes_nothing(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_closed"], &[holding()]);
    let id = started(&fixture, &agent, cx).await;
    // The run still holds a connection whose commands are closed, as a send that lost its race
    // with the agent's end would find it.
    cx.update(|cx| {
        fixture.workspace.update(cx, |workspace, _| {
            workspace.run_mut(&id).acp.as_ref().unwrap().close();
        });
    });
    let before = kinds_of(&id, cx).await;
    let refused = op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            attachments: Vec::new(),
            text: "hi".into(),
        }),
        cx,
    )
    .await;
    assert!(
        matches!(refused, Err(OpError::Invalid(ref message)) if message.contains("not running")),
        "{refused:?}"
    );
    assert_eq!(
        kinds_of(&id, cx).await.len(),
        before.len(),
        "a prompt that was not sent leaves no message and no turn"
    );
    stop(&id, cx).await;
}

async fn replay(
    agent: &str,
    recording: &str,
    cx: &mut TestAppContext,
) -> (Fixture, Agent, ThreadId, Vec<EventKind>) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::recorded(agent, recording);
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(agent.bin(), Path::new(super::program()));
    });
    let id = started(&fixture, &agent, cx).await;
    send(&id, "hi", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    (fixture, agent, id, kinds)
}

fn recorded_session(recording: &str) -> String {
    serde_json::from_str::<Value>(recording).unwrap()["session"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn conversation(fixture: &Fixture, id: &ThreadId) -> String {
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    store.conversation(id).unwrap().unwrap().to_string()
}

fn value(kinds: &[EventKind], id: &str) -> Option<String> {
    options_of(kinds)
        .into_iter()
        .find(|option| option.id == id)
        .map(|option| option.value)
}

fn options_of(kinds: &[EventKind]) -> Vec<ThreadOption> {
    kinds
        .iter()
        .rev()
        .find_map(|kind| match kind {
            EventKind::Options { options } => Some(options.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

fn modes(current: &str, names: &[(&str, &str)]) -> Value {
    json!({
        "modes": {
            "currentModeId": current,
            "availableModes": names
                .iter()
                .map(|(id, name)| json!({"id": id, "name": name, "description": format!("{name} does things")}))
                .collect::<Vec<_>>(),
        }
    })
}

fn choice(id: &ThreadId, option: &str, value: &str) -> Op {
    Op::Thread(ThreadOp::Option {
        id: id.clone(),
        option: option.into(),
        value: value.into(),
    })
}

#[gpui::test]
async fn a_session_answer_with_modes_writes_one_options_event(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_modes"], &[]);
    agent.answering(
        "new",
        &modes("default", &[("default", "Manual"), ("yolo", "YOLO")]),
    );
    let id = started(&fixture, &agent, cx).await;
    let kinds = wait_for(&id, |kinds| !options_of(kinds).is_empty(), cx).await;
    assert_eq!(
        count(&kinds, |kind| matches!(kind, EventKind::Options { .. })),
        1,
        "{kinds:?}"
    );
    let options = options_of(&kinds);
    assert_eq!(options.len(), 1, "{options:?}");
    let mode = &options[0];
    assert!(mode.is_mode());
    assert_eq!(mode.value, "default");
    assert_eq!(
        mode.current().map(|value| value.name.as_str()),
        Some("Manual")
    );
    assert!(mode.offers("yolo"));
    assert!(
        ModeRisk::of(&mode.values[1].value, &mode.values[1].name),
        "a mode that asks nothing is risky: {mode:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn socket_risky_mode_change_requires_person_approval(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_risky"], &[]);
    agent.answering(
        "new",
        &modes("default", &[("default", "Manual"), ("yolo", "YOLO")]),
    );
    let id = started(&fixture, &agent, cx).await;
    wait_for(&id, |kinds| !options_of(kinds).is_empty(), cx).await;
    let (_present, gone) = async_channel::bounded::<()>(1);
    let switching = cx.update(|cx| {
        Workspace::dispatch_for(
            choice(&id, "mode", "yolo"),
            Some(crate::Requester::new(gone)),
            cx,
        )
    });
    cx.run_until_parked();
    let asked = pending_once(&id, cx).await;
    answer_question(&id, &asked, "approve", cx).await;
    switching.await.unwrap();
    stop(&id, cx).await;
}

#[gpui::test]
async fn socket_run_with_risky_options_requires_person_approval(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_run_risky"], &[]);
    agent.answering(
        "new",
        &modes("default", &[("default", "Manual"), ("yolo", "YOLO")]),
    );
    let Op::Thread(ThreadOp::Run(mut run)) = fixture.run_acp(&agent.program()) else {
        panic!("a run")
    };
    run.options = vec![OptionChoice {
        id: "mode".into(),
        value: "yolo".into(),
    }];
    let (_present, gone) = async_channel::bounded::<()>(1);
    let running = cx.update(|cx| {
        Workspace::dispatch_for(
            Op::Thread(ThreadOp::Run(run)),
            Some(crate::Requester::new(gone)),
            cx,
        )
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let id = loop {
        cx.run_until_parked();
        let threads = thread_list(cx).await;
        if let Some(thread) = threads.first() {
            break thread.id.clone();
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the run never started a thread"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    let asked = loop {
        cx.run_until_parked();
        let OpResult::Interactions(asked) =
            op(Op::Thread(ThreadOp::Interactions { id: id.clone() }), cx)
                .await
                .unwrap()
        else {
            panic!("interactions")
        };
        if !asked.is_empty() {
            break asked;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no approval was raised for the risky mode"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    assert_eq!(asked.len(), 1);
    cx.update(|cx| {
        Workspace::answer(
            &id,
            asked[0].id.clone(),
            kg_domain::InteractionOption::APPROVE.into(),
            cx,
        )
    })
    .await
    .unwrap();
    drive(&running, cx);
    running.await.unwrap();
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_session_answer_with_config_options_writes_them_as_options(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_config"], &[]);
    agent.answering(
        "new",
        &json!({
            "configOptions": [
                {
                    "id": "model",
                    "name": "Model",
                    "category": "model",
                    "type": "select",
                    "currentValue": "sonnet",
                    "options": [
                        {"value": "sonnet", "name": "Sonnet 5.5"},
                        {"value": "opus", "name": "Opus 5.5"},
                    ],
                },
                {
                    "id": "mode",
                    "name": "Mode",
                    "category": "mode",
                    "type": "select",
                    "currentValue": "plan",
                    "options": [
                        {"value": "plan", "name": "Plan"},
                        {"value": "build", "name": "Build"},
                    ],
                },
            ],
        }),
    );
    let id = started(&fixture, &agent, cx).await;
    let kinds = wait_for(&id, |kinds| !options_of(kinds).is_empty(), cx).await;
    assert_eq!(
        count(&kinds, |kind| matches!(kind, EventKind::Options { .. })),
        1,
        "{kinds:?}"
    );
    let options = options_of(&kinds);
    let ids: Vec<&str> = options.iter().map(|option| option.id.as_str()).collect();
    assert_eq!(ids, ["model", "mode"], "{options:?}");
    assert_eq!(options[0].category.as_deref(), Some("model"));
    assert_eq!(options[0].value, "sonnet");
    assert!(options[1].is_mode());
    assert_eq!(options[1].value, "plan");
    stop(&id, cx).await;
}

#[gpui::test]
async fn an_agents_updates_write_a_new_options_event(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_update"],
        &[transcript(
            &json!([
                {"sessionUpdate": "current_mode_update", "currentModeId": "plan"},
                {
                    "sessionUpdate": "config_option_update",
                    "configOptions": [{
                        "id": "model",
                        "name": "Model",
                        "category": "model",
                        "type": "select",
                        "currentValue": "opus",
                        "options": [
                            {"value": "sonnet", "name": "Sonnet 5.5"},
                            {"value": "opus", "name": "Opus 5.5"},
                        ],
                    }],
                },
            ]),
            "end_turn",
        )],
    );
    agent.answering(
        "new",
        &modes("default", &[("default", "Manual"), ("plan", "Plan")]),
    );
    let id = started(&fixture, &agent, cx).await;
    wait_for(&id, |kinds| !options_of(kinds).is_empty(), cx).await;
    send(&id, "hi", cx).await;
    let kinds = wait_for(
        &id,
        |kinds| {
            let options = options_of(kinds);
            options.iter().any(|option| option.id == "model")
                && options
                    .iter()
                    .any(|option| option.is_mode() && option.value == "plan")
        },
        cx,
    )
    .await;
    assert_eq!(
        count(&kinds, |kind| matches!(kind, EventKind::Options { .. })),
        3,
        "the answer and each update are their own snapshot: {kinds:?}"
    );
    let options = options_of(&kinds);
    assert_eq!(options[0].id, "mode", "{options:?}");
    assert_eq!(options[0].value, "plan", "{options:?}");
    assert_eq!(options[1].id, "model", "{options:?}");
    assert_eq!(options[1].value, "opus", "{options:?}");
    stop(&id, cx).await;
}

fn kagan_said(kinds: &[EventKind]) -> Vec<String> {
    kinds
        .iter()
        .filter_map(|kind| match kind {
            EventKind::Message {
                role: Role::User,
                text,
                ..
            } if text.starts_with("[kagan]") => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn told(kinds: &[EventKind]) -> bool {
    !kagan_said(kinds).is_empty()
}

fn seconds(cx: &mut TestAppContext, count: u64) {
    for _ in 0..count * 20 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[gpui::test]
async fn two_children_that_end_together_reach_a_chat_parent_once(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let parent_agent = Agent::new(&["ses_push_parent"], &[]);
    let parent = started(&fixture, &parent_agent, cx).await;
    let first_agent = Agent::new(&["ses_push_first"], &[turn(&["one"], "end_turn")]);
    let first = under(&fixture, &first_agent, &parent, false, cx).await;
    let second_agent = Agent::new(&["ses_push_second"], &[turn(&["two"], "end_turn")]);
    let second = under(&fixture, &second_agent, &parent, false, cx).await;
    send(&first, "hi", cx).await;
    send(&second, "hi", cx).await;
    wait_for(&first, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    wait_for(&second, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let kinds = wait_for(&parent, told, cx).await;
    let said = kagan_said(&kinds);
    assert_eq!(said.len(), 1, "one message for both children: {said:?}");
    assert!(said[0].starts_with("[kagan] Child \""), "{}", said[0]);
    assert!(said[0].contains(&first.to_string()), "{}", said[0]);
    assert!(said[0].contains(&second.to_string()), "{}", said[0]);
    let paragraphs: Vec<&str> = said[0].split("\n\n").collect();
    assert_eq!(
        paragraphs.len(),
        2,
        "each child is its own paragraph, not one fused block: {:?}",
        said[0]
    );
    for paragraph in paragraphs {
        assert!(paragraph.starts_with("[kagan] Child \""), "{:?}", said[0]);
    }
    for id in [first, second, parent] {
        stop(&id, cx).await;
    }
}

#[gpui::test]
async fn a_chat_parent_hears_a_failed_turns_error(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let parent_agent = Agent::new(&["ses_push_parent_failed"], &[]);
    let parent = started(&fixture, &parent_agent, cx).await;
    let agent = Agent::new(&["ses_push_failed"], &[turn(&[], "refusal")]);
    let child = under(&fixture, &agent, &parent, false, cx).await;
    send(&child, "hi", cx).await;
    wait_for(&child, |kinds| ended(kinds, TurnOutcome::Failed), cx).await;
    let kinds = wait_for(&parent, told, cx).await;
    let said = kagan_said(&kinds);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains(&child.to_string()), "{}", said[0]);
    assert!(
        said[0].contains("failed: the agent refused to continue"),
        "{}",
        said[0]
    );
    stop(&child, cx).await;
    stop(&parent, cx).await;
}

#[gpui::test]
async fn a_chat_parent_hears_its_child_ask_with_the_title(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let parent_agent = Agent::new(&["ses_push_parent_ask"], &[]);
    let parent = started(&fixture, &parent_agent, cx).await;
    let agent = Agent::new(&["ses_push_ask"], &[]);
    let child = under(&fixture, &agent, &parent, false, cx).await;
    let _asking = cx.update(|cx| {
        Workspace::ask_for_person(Some(&child), None, "Ship it?".into(), ask_options(), cx)
    });
    cx.run_until_parked();
    let kinds = wait_for(&parent, told, cx).await;
    let said = kagan_said(&kinds);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("asks: Ship it?"), "{}", said[0]);
    assert!(said[0].contains(&child.to_string()), "{}", said[0]);
    stop(&child, cx).await;
    stop(&parent, cx).await;
}

// A notice lands in a chat parent's Markdown, so a title reaches it as plain words, cut at 40.
#[gpui::test]
async fn a_child_title_reaches_a_chat_parent_as_plain_words(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let parent_agent = Agent::new(&["ses_push_plain_parent"], &[]);
    let parent = started(&fixture, &parent_agent, cx).await;
    let agent = Agent::new(&["ses_push_plain_child"], &[turn(&["hi"], "end_turn")]);
    let child = under(&fixture, &agent, &parent, false, cx).await;
    op(
        Op::Thread(ThreadOp::Rename {
            id: child.clone(),
            title: "# Shipped **the** fix and the rest of a title that is far too long".into(),
        }),
        cx,
    )
    .await
    .unwrap();
    send(&child, "hi", cx).await;
    wait_for(&child, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let kinds = wait_for(&parent, told, cx).await;
    let said = kagan_said(&kinds);
    assert!(
        said[0].contains("Child \"Shipped the fix and the rest of a title\""),
        "{said:?}"
    );
    assert!(
        !said[0].contains("far too long"),
        "the title is not capped: {said:?}"
    );
    for id in [child, parent] {
        stop(&id, cx).await;
    }
}

#[gpui::test]
async fn a_stop_and_a_quiet_child_send_a_chat_parent_nothing(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let parent_agent = Agent::new(&["ses_push_parent_silent"], &[]);
    let parent = started(&fixture, &parent_agent, cx).await;
    let stopped_agent = Agent::new(&["ses_push_stopped"], &[holding()]);
    let stopped = under(&fixture, &stopped_agent, &parent, false, cx).await;
    send(&stopped, "hi", cx).await;
    wait_for_turn(&stopped, cx).await;
    stop(&stopped, cx).await;
    let quiet_agent = Agent::new(&["ses_push_quiet"], &[turn(&["done"], "end_turn")]);
    let quiet = under(&fixture, &quiet_agent, &parent, true, cx).await;
    send(&quiet, "hi", cx).await;
    wait_for(&quiet, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    seconds(cx, 3);
    assert!(
        kagan_said(&kinds_of(&parent, cx).await).is_empty(),
        "a stop and a quiet child are silent"
    );
    for id in [quiet, stopped, parent] {
        stop(&id, cx).await;
    }
}

#[gpui::test]
async fn a_chat_parent_is_told_a_child_end_once(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let parent_agent = Agent::new(&["ses_push_parent_once"], &[]);
    let parent = started(&fixture, &parent_agent, cx).await;
    let agent = Agent::new(&["ses_push_once"], &[turn(&["one"], "end_turn")]);
    let child = under(&fixture, &agent, &parent, false, cx).await;
    send(&child, "hi", cx).await;
    wait_for(&child, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    wait_for(&parent, told, cx).await;
    seconds(cx, 3);
    let said = kagan_said(&kinds_of(&parent, cx).await);
    assert_eq!(said.len(), 1, "the end landed twice: {said:?}");
    assert!(
        said[0].contains(&format!(
            "kg thread events {child} --kind message --limit 20 --order desc"
        )),
        "the parent is pointed at the child's last replies alone: {}",
        said[0]
    );
    stop(&child, cx).await;
    stop(&parent, cx).await;
}

#[gpui::test]
async fn a_not_busy_wait_keeps_a_chat_parents_message(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let parent_agent = Agent::new(&["ses_push_parent_not_busy"], &[]);
    let parent = started(&fixture, &parent_agent, cx).await;
    let agent = Agent::new(&["ses_push_not_busy"], &[turn(&["one"], "end_turn")]);
    let child = under(&fixture, &agent, &parent, false, cx).await;
    // A longer window keeps the message held while the wait below settles, the way a person still
    // choosing something keeps it from landing at once.
    fixture.workspace.update(cx, |workspace, _| {
        workspace.run_mut(&parent).held_until =
            Some(workspace.runtime.now() + std::time::Duration::from_secs(30));
    });
    send(&child, "hi", cx).await;
    wait_for(&child, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let waited = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Wait {
                id: child.clone(),
                timeout_ms: 10_000,
            }),
            cx,
        )
    });
    drive(&waited, cx);
    assert_eq!(
        outcome(&waited.await.unwrap()),
        WaitOutcome::NotBusy,
        "the child is active and idle, so the wait reports no end"
    );
    seconds(cx, 3);
    assert!(
        kagan_said(&kinds_of(&parent, cx).await).is_empty(),
        "the message is still held for the longer window"
    );
    seconds(cx, 30);
    let said = kagan_said(&kinds_of(&parent, cx).await);
    assert_eq!(said.len(), 1, "the not-busy wait dropped it: {said:?}");
    stop(&child, cx).await;
    stop(&parent, cx).await;
}

#[gpui::test]
async fn a_run_sets_the_agents_option_before_its_first_message(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_run_option"], &[]);
    agent.answering("new", &model_choice("sonnet"));
    let (thread, sent) = run_with_option(&fixture, &agent, cx).await;
    assert_eq!(sent["params"]["configId"], "model", "{sent}");
    assert_eq!(sent["params"]["value"], "opus", "{sent}");
    let kinds = kinds_of(&thread.id, cx).await;
    assert!(
        options_of(&kinds)
            .iter()
            .any(|option| option.id == "model" && option.value == "opus"),
        "{kinds:?}"
    );
    assert!(
        !kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Message {
                role: Role::User,
                ..
            }
        )),
        "the option was set before any message: {kinds:?}"
    );
    stop(&thread.id, cx).await;
}

// opencode announces its own catalog first and the configured providers' one after it, so a run
// must wait for the value rather than refuse it against the first list.
#[gpui::test]
async fn a_run_waits_for_a_value_the_second_catalog_offers(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_run_late_catalog"], &[]);
    agent.answering(
        "new",
        &json!({"configOptions": [{
            "id": "model",
            "name": "Model",
            "category": "model",
            "type": "select",
            "currentValue": "sonnet",
            "options": [{"value": "sonnet", "name": "Sonnet 5.5"}],
        }]}),
    );
    std::fs::write(
        agent.path("late-options.json"),
        json!({
            "sessionUpdate": "config_option_update",
            "configOptions": [{
                "id": "model",
                "name": "Model",
                "category": "model",
                "type": "select",
                "currentValue": "sonnet",
                "options": [
                    {"value": "sonnet", "name": "Sonnet 5.5"},
                    {"value": "opus", "name": "Opus 5.5"},
                ],
            }],
        })
        .to_string(),
    )
    .unwrap();
    let (thread, sent) = run_with_option(&fixture, &agent, cx).await;
    assert_eq!(sent["params"]["value"], "opus", "{sent}");
    assert!(
        options_of(&kinds_of(&thread.id, cx).await)
            .iter()
            .any(|option| option.id == "model" && option.value == "opus"),
        "the run did not settle on opus"
    );
    stop(&thread.id, cx).await;
}

#[gpui::test]
async fn a_run_with_a_value_the_agent_never_offered_fails_and_names_them(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_run_refused"], &[]);
    agent.answering("new", &model_choice("sonnet"));
    let Op::Thread(ThreadOp::Run(mut run)) = fixture.run_acp(&agent.program()) else {
        panic!("a run")
    };
    run.options = vec![OptionChoice {
        id: "model".into(),
        value: "gpt-never".into(),
    }];
    let started = cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Run(run)), cx));
    drive(&started, cx);
    let refused = started.await;
    assert!(
        matches!(
            refused,
            Err(OpError::Invalid(ref message))
                if message.contains("gpt-never") && message.contains("sonnet")
        ),
        "{refused:?}"
    );
    let threads = op(
        Op::Thread(ThreadOp::List {
            project_id: Some(fixture.project.clone()),
            archived: None,
            limit: None,
            before: None,
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Threads(threads) = threads else {
        panic!("threads")
    };
    let thread = threads.first().expect("the run made a thread");
    assert_eq!(thread.status, ThreadStatus::Error);
    assert!(
        failed(&kinds_of(&thread.id, cx).await).is_some_and(|error| error.contains("gpt-never")),
        "the thread says why it failed"
    );
}

// The options a run may set, for a fake agent: one model, two values.
pub(super) fn model_choice(current: &str) -> Value {
    json!({
        "configOptions": [{
            "id": "model",
            "name": "Model",
            "category": "model",
            "type": "select",
            "currentValue": current,
            "options": [
                {"value": "sonnet", "name": "Sonnet 5.5"},
                {"value": "opus", "name": "Opus 5.5"},
            ],
        }],
    })
}

async fn under(
    fixture: &Fixture,
    agent: &Agent,
    parent: &ThreadId,
    quiet: bool,
    cx: &mut TestAppContext,
) -> ThreadId {
    let Op::Thread(ThreadOp::Run(mut run)) = fixture.run_acp(&agent.program()) else {
        panic!("a run")
    };
    run.parent_thread_id = Some(parent.clone());
    run.quiet = quiet;
    let started = expect_thread(Op::Thread(ThreadOp::Run(run)), cx).await;
    wait_for_status(&started.id, ThreadStatus::Active, cx).await;
    started.id
}

#[gpui::test]
async fn choosing_a_mode_sends_it_and_refuses_what_the_agent_never_offered(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_choice"], &[]);
    agent.answering(
        "new",
        &modes("default", &[("default", "Manual"), ("plan", "Plan")]),
    );
    let id = started(&fixture, &agent, cx).await;
    wait_for(&id, |kinds| !options_of(kinds).is_empty(), cx).await;

    op(choice(&id, "mode", "plan"), cx).await.unwrap();
    let sent = read_json(&agent.path("set-mode"), cx);
    assert_eq!(sent["params"]["modeId"], "plan", "{sent}");
    assert_eq!(sent["params"]["sessionId"], "ses_choice", "{sent}");
    let kinds = wait_for(
        &id,
        |kinds| {
            options_of(kinds)
                .first()
                .is_some_and(|mode| mode.value == "plan")
        },
        cx,
    )
    .await;
    assert!(
        options_of(&kinds)[0].offers("plan"),
        "the chip follows the person's choice before the agent says it: {kinds:?}"
    );

    let refused = op(choice(&id, "mode", "yolo"), cx).await;
    assert!(
        matches!(refused, Err(OpError::Invalid(ref message)) if message.contains("yolo")),
        "{refused:?}"
    );
    let refused = op(choice(&id, "model", "opus"), cx).await;
    assert!(
        matches!(refused, Err(OpError::Invalid(ref message)) if message.contains("model")),
        "{refused:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn choosing_the_value_the_session_already_holds_sends_no_set_call(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_settled"], &[]);
    agent.answering(
        "new",
        &modes("default", &[("default", "Manual"), ("plan", "Plan")]),
    );
    let id = started(&fixture, &agent, cx).await;
    wait_for(&id, |kinds| !options_of(kinds).is_empty(), cx).await;

    op(choice(&id, "mode", "plan"), cx).await.unwrap();
    wait_for(
        &id,
        |kinds| {
            options_of(kinds)
                .first()
                .is_some_and(|mode| mode.value == "plan")
        },
        cx,
    )
    .await;
    assert!(agent.path("set-mode").exists(), "the first change goes out");
    std::fs::remove_file(agent.path("set-mode")).unwrap();

    op(choice(&id, "mode", "plan"), cx).await.unwrap();
    // The prompt round-trips behind anything the choice sent, so its completion proves no set
    // call went out.
    send(&id, "hi", cx).await;
    let kinds = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert!(agent_said(&kinds).is_empty(), "{kinds:?}");
    assert!(
        !agent.path("set-mode").exists(),
        "the session already holds plan, so no set call goes out"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_mode_the_agent_offers_as_a_config_option_changes_through_the_config_call(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_config_mode"], &[]);
    agent.answering(
        "new",
        &json!({
            "configOptions": [{
                "id": "mode",
                "name": "Mode",
                "category": "mode",
                "type": "select",
                "currentValue": "build",
                "options": [
                    {"value": "build", "name": "Build"},
                    {"value": "plan", "name": "Plan"},
                ],
            }],
        }),
    );
    let id = started(&fixture, &agent, cx).await;
    wait_for(&id, |kinds| !options_of(kinds).is_empty(), cx).await;

    op(choice(&id, "mode", "plan"), cx).await.unwrap();
    wait_for(
        &id,
        |kinds| {
            options_of(kinds)
                .first()
                .is_some_and(|mode| mode.value == "plan")
        },
        cx,
    )
    .await;
    assert!(
        !agent.path("set-mode").exists(),
        "the agent advertised no modes, so the mode call is never sent"
    );
    let sent: Value =
        serde_json::from_str(&std::fs::read_to_string(agent.path("set-config-option")).unwrap())
            .unwrap();
    assert_eq!(sent["params"]["configId"], "mode", "{sent}");
    assert_eq!(sent["params"]["value"], "plan", "{sent}");
    stop(&id, cx).await;
}

#[gpui::test]
async fn choosing_an_option_on_a_stopped_thread_fails(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_stopped"], &[]);
    agent.answering(
        "new",
        &modes("default", &[("default", "Manual"), ("plan", "Plan")]),
    );
    let id = started(&fixture, &agent, cx).await;
    wait_for(&id, |kinds| !options_of(kinds).is_empty(), cx).await;
    stop_and_wait(&id, cx).await;
    let refused = op(choice(&id, "mode", "plan"), cx).await;
    assert!(
        matches!(refused, Err(OpError::Failed(ref message)) if message == "the agent is not running"),
        "{refused:?}"
    );
}

#[gpui::test]
async fn start_again_asks_for_the_recorded_mode_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_before", "ses_after"],
        &[transcript(
            &json!([{"sessionUpdate": "current_mode_update", "currentModeId": "plan"}]),
            "end_turn",
        )],
    );
    agent.answering(
        "new",
        &modes("default", &[("default", "Manual"), ("plan", "Plan")]),
    );
    let id = started(&fixture, &agent, cx).await;
    wait_for(&id, |kinds| !options_of(kinds).is_empty(), cx).await;
    send(&id, "hi", cx).await;
    wait_for(
        &id,
        |kinds| {
            options_of(kinds)
                .first()
                .is_some_and(|mode| mode.value == "plan")
        },
        cx,
    )
    .await;

    stop_and_wait(&id, cx).await;
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    let sent = read_json(&agent.path("set-mode"), cx);
    assert_eq!(
        sent["params"]["modeId"], "plan",
        "the answer came back in Manual, and the log's plan is asked for again: {sent}"
    );
    wait_for(
        &id,
        |kinds| {
            kinds.iter().any(|kind| {
                matches!(kind, EventKind::Notice { text, .. } if text == "Mode restored: Plan")
            })
        },
        cx,
    )
    .await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_fresh_session_starts_on_the_model_and_effort_last_used_with_that_agent(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_first", "ses_second"], &[]);
    agent.answering(
        "new",
        &json!({
            "modes": {
                "currentModeId": "default",
                "availableModes": [
                    {"id": "default", "name": "Manual"},
                    {"id": "plan", "name": "Plan"},
                ],
            },
            "configOptions": [
                {
                    "id": "model",
                    "name": "Model",
                    "category": "model",
                    "type": "select",
                    "currentValue": "sonnet",
                    "options": [
                        {"value": "sonnet", "name": "Sonnet 5.5"},
                        {"value": "opus", "name": "Opus 5.5"},
                    ],
                },
                {
                    "id": "thought_level",
                    "name": "Effort",
                    "type": "select",
                    "currentValue": "low",
                    "options": [
                        {"value": "low", "name": "Low"},
                        {"value": "high", "name": "High"},
                    ],
                },
            ],
        }),
    );
    let first = started(&fixture, &agent, cx).await;
    wait_for(
        &first,
        |kinds| value(kinds, "model").as_deref() == Some("sonnet"),
        cx,
    )
    .await;
    op(choice(&first, "model", "opus"), cx).await.unwrap();
    op(choice(&first, "thought_level", "high"), cx)
        .await
        .unwrap();
    op(choice(&first, "mode", "plan"), cx).await.unwrap();
    wait_for(
        &first,
        |kinds| {
            value(kinds, "model").as_deref() == Some("opus")
                && value(kinds, "thought_level").as_deref() == Some("high")
                && value(kinds, "mode").as_deref() == Some("plan")
        },
        cx,
    )
    .await;
    stop_and_wait(&first, cx).await;
    let _ = std::fs::remove_file(agent.path("set-mode"));

    let second = expect_thread(fixture.run_acp(&agent.program()), cx).await;
    wait_for_status(&second.id, ThreadStatus::Active, cx).await;
    let kinds = wait_for(
        &second.id,
        |kinds| {
            value(kinds, "model").as_deref() == Some("opus")
                && value(kinds, "thought_level").as_deref() == Some("high")
                && value(kinds, "mode").as_deref() == Some("plan")
        },
        cx,
    )
    .await;
    assert_eq!(
        value(&kinds, "model").as_deref(),
        Some("opus"),
        "the session came back on Sonnet, and the person's last model is asked for: {kinds:?}"
    );
    assert_eq!(
        value(&kinds, "thought_level").as_deref(),
        Some("high"),
        "{kinds:?}"
    );
    assert_eq!(
        value(&kinds, "mode").as_deref(),
        Some("plan"),
        "a non-risky mode is carried to a fresh thread: {kinds:?}"
    );
    stop(&second.id, cx).await;
}

#[cfg(unix)]
#[gpui::test]
async fn a_recorded_claude_conversation_replays(cx: &mut TestAppContext) {
    let recording = include_str!("acp/claude.json");
    let (fixture, agent, id, kinds) = replay("claude", recording, cx).await;
    assert_eq!(agent_said(&kinds), "ready");
    assert!(
        kinds
            .iter()
            .any(|kind| matches!(kind, EventKind::Usage { .. })),
        "the recorded usage is kept: {kinds:?}"
    );
    assert_eq!(conversation(&fixture, &id), recorded_session(recording));
    assert_eq!(
        std::fs::read_to_string(agent.path("args")).unwrap(),
        "-y\n@agentclientprotocol/claude-agent-acp@0.119.0\n"
    );
    stop(&id, cx).await;
}

#[cfg(unix)]
#[gpui::test]
async fn a_recorded_codex_conversation_replays(cx: &mut TestAppContext) {
    let recording = include_str!("acp/codex.json");
    let (fixture, _agent, id, kinds) = replay("codex", recording, cx).await;
    assert!(
        agent_said(&kinds).contains("not supported"),
        "the agent's own words are the transcript: {kinds:?}"
    );
    assert_eq!(conversation(&fixture, &id), recorded_session(recording));
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_recorded_kimi_conversation_replays(cx: &mut TestAppContext) {
    let recording = include_str!("acp/kimi.json");
    let (fixture, _agent, id, kinds) = replay("kimi", recording, cx).await;
    // Kimi ended the turn without a message on this machine: its quota is spent, and the ACP
    // server says so with a plain `end_turn`.
    assert_eq!(agent_said(&kinds), "");
    assert_eq!(conversation(&fixture, &id), recorded_session(recording));
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Active);
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_recorded_session_refusal_fails_the_thread(cx: &mut TestAppContext) {
    let recording = include_str!("acp/gemini.json");
    let fixture = Fixture::new(cx).await;
    let agent = Agent::recorded("opencode", recording);
    fixture.workspace.update(cx, |workspace, _| {
        workspace.use_program_environment(agent.bin(), Path::new(super::program()));
    });
    let started = expect_thread(fixture.run_acp(&agent.program()), cx).await;
    let kinds = wait_for(&started.id, |kinds| failed(kinds).is_some(), cx).await;
    assert!(
        failed(&kinds).is_some_and(|error| error.contains("no longer supported")),
        "the agent's refusal is what the thread says: {kinds:?}"
    );
    wait_for_status(&started.id, ThreadStatus::Error, cx).await;
}

#[gpui::test]
async fn a_run_prompt_reaches_the_chat_threads_agent_first(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_prompt"], &[turn(&["ok"], "end_turn")]);
    let Op::Thread(ThreadOp::Run(mut run)) = fixture.run_acp(&agent.program()) else {
        panic!("a run")
    };
    run.prompt = Some("hello agent".into());
    let started = expect_thread(Op::Thread(ThreadOp::Run(run)), cx).await;
    wait_for_users(&started.id, &["hello agent"], cx).await;
    drop(fixture);
}

pub(super) async fn send(id: &ThreadId, text: &str, cx: &mut TestAppContext) {
    op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            attachments: Vec::new(),
            text: text.into(),
        }),
        cx,
    )
    .await
    .unwrap();
}

pub(super) async fn steer_text(id: &ThreadId, text: &str, cx: &mut TestAppContext) -> OpResult {
    op(
        Op::Thread(ThreadOp::Steer {
            id: id.clone(),
            text: Some(text.into()),
            message: None,
            attachments: Vec::new(),
        }),
        cx,
    )
    .await
    .unwrap()
}

// What `kg thread send` sends, which is the op a person or an agent reaches for.
pub(super) async fn said(id: &ThreadId, text: &str, cx: &mut TestAppContext) -> OpResult {
    op(
        Op::Thread(ThreadOp::Send {
            id: id.clone(),
            text: Some(text.into()),
            file: None,
        }),
        cx,
    )
    .await
    .unwrap()
}

pub(super) async fn rows(id: &ThreadId, cx: &mut TestAppContext) -> Vec<QueuedMessage> {
    let OpResult::Queued(rows) = op(Op::Thread(ThreadOp::Queue { id: id.clone() }), cx)
        .await
        .unwrap()
    else {
        panic!("queue")
    };
    rows
}

fn waiting(rows: &[QueuedMessage]) -> Vec<String> {
    rows.iter().map(|row| row.text.clone()).collect()
}

pub(super) fn users(kinds: &[EventKind]) -> Vec<String> {
    kinds
        .iter()
        .filter_map(|kind| match kind {
            EventKind::Message {
                role: Role::User,
                text,
                ..
            } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

pub(super) async fn wait_for_users(
    id: &ThreadId,
    want: &[&str],
    cx: &mut TestAppContext,
) -> Vec<EventKind> {
    let want: Vec<String> = want.iter().map(|text| (*text).to_owned()).collect();
    wait_for(id, |kinds| users(kinds) == want, cx).await
}

#[gpui::test]
async fn a_send_while_the_agent_answers_waits_and_the_turn_end_sends_it_once(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_queue"], &[holding(), turn(&["b"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    for text in ["two", "three"] {
        let OpResult::Text(told) = said(&id, text, cx).await else {
            panic!("{text} did not wait: the send went straight to the agent");
        };
        assert!(told.contains("Queued"), "{told}");
        assert!(told.contains("kg thread steer"), "{told}");
    }
    let told = match said(&id, "four", cx).await {
        OpResult::Text(told) => told,
        other => panic!("four did not wait: {other:?}"),
    };
    assert!(
        told.starts_with("Queued as ") && told.contains("3 waiting"),
        "the caller is told how long the queue is: {told}"
    );
    op(
        Op::Thread(ThreadOp::Unqueue {
            id: id.clone(),
            message: 3,
        }),
        cx,
    )
    .await
    .unwrap();
    assert_eq!(waiting(&rows(&id, cx).await), ["two", "three"]);
    assert_eq!(
        users(&kinds_of(&id, cx).await),
        ["one"],
        "neither waited message is in the log yet"
    );
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    let kinds = wait_for_users(&id, &["one", "two", "three"], cx).await;
    assert!(agent_said(&kinds).eq("b"), "{kinds:?}");
    assert!(
        rows(&id, cx).await.is_empty(),
        "every message left the queue once"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_deleted_waiting_message_is_never_sent(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_delete"], &[holding(), turn(&["b"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    said(&id, "two", cx).await;
    said(&id, "three", cx).await;
    let dead = rows(&id, cx).await[0].id;
    op(
        Op::Thread(ThreadOp::Unqueue {
            id: id.clone(),
            message: dead,
        }),
        cx,
    )
    .await
    .unwrap();
    assert_eq!(waiting(&rows(&id, cx).await), ["three"]);
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    let kinds = wait_for_users(&id, &["one", "three"], cx).await;
    assert!(!users(&kinds).contains(&"two".to_owned()), "{kinds:?}");
    stop(&id, cx).await;
}

#[gpui::test]
async fn an_edited_waiting_message_sends_its_new_text(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_edit"], &[holding(), turn(&["b"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    said(&id, "two", cx).await;
    let row = rows(&id, cx).await[0].id;
    op(
        Op::Thread(ThreadOp::EditQueued {
            id: id.clone(),
            message: row,
            text: "two, edited".into(),
        }),
        cx,
    )
    .await
    .unwrap();
    assert_eq!(waiting(&rows(&id, cx).await), ["two, edited"]);
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    let kinds = wait_for_users(&id, &["one", "two, edited"], cx).await;
    assert_eq!(users(&kinds), ["one", "two, edited",]);
    stop(&id, cx).await;
}

#[gpui::test]
async fn steer_cancels_the_reply_and_sends_the_steered_text_next(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_steer"], &[holding(), turn(&["b"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    let steered = steer_text(&id, "now", cx).await;
    assert!(matches!(steered, OpResult::Text(_)), "{steered:?}");
    let kinds = wait_for(
        &id,
        |kinds| users(kinds) == ["one", "now"] && agent_said(kinds).contains('b'),
        cx,
    )
    .await;
    assert!(
        ended(&kinds, TurnOutcome::Interrupted),
        "the running reply was cancelled: {kinds:?}"
    );
    assert!(rows(&id, cx).await.is_empty());
    stop(&id, cx).await;
}

#[gpui::test]
async fn steering_a_waiting_message_sends_it_before_the_ones_already_waiting(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_first"], &[holding(), turn(&["b"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    said(&id, "two", cx).await;
    said(&id, "three", cx).await;
    let newest = rows(&id, cx).await[1].id;
    op(
        Op::Thread(ThreadOp::Steer {
            id: id.clone(),
            text: None,
            message: Some(newest),
            attachments: Vec::new(),
        }),
        cx,
    )
    .await
    .unwrap();
    wait_for_users(&id, &["one", "three", "two"], cx).await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_waiting_message_goes_when_the_agent_starts_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_again"], &[holding(), turn(&["a"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    said(&id, "two", cx).await;
    assert_eq!(waiting(&rows(&id, cx).await), ["two"]);
    stop_and_wait(&id, cx).await;
    assert_eq!(
        waiting(&rows(&id, cx).await),
        ["two"],
        "a stopped thread keeps what waited for it"
    );
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_users(&id, &["one", "two"], cx).await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_full_queue_refuses_the_next_message(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_full"], &[holding()]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    for at in 1..=32 {
        said(&id, &format!("message {at}"), cx).await;
    }
    let refused = op(
        Op::Thread(ThreadOp::Send {
            id: id.clone(),
            text: Some("over".into()),
            file: None,
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(refused.to_string().contains("32"), "{refused}");
    assert_eq!(rows(&id, cx).await.len(), 32);
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_restart_keeps_the_waiting_messages_in_order(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    // Both runs' first prompts hold: the first run's reaches the agent before the stop, so the
    // restarted process starts on the next holding turn.
    let agent = Agent::new(
        &["ses_kept"],
        &[holding(), holding(), turn(&["b"], "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    read_json(&agent.path("prompt"), cx);
    said(&id, "two", cx).await;
    said(&id, "three", cx).await;
    stop_and_wait(&id, cx).await;

    let _fixture = fixture.restart(cx, |_| {}).await;
    assert_eq!(
        waiting(&rows(&id, cx).await),
        ["two", "three"],
        "the open keeps both rows, in the order they send"
    );
    // The agent runs but its session stays closed, so a send lands while the agent starts.
    std::fs::write(agent.path("modes"), "hold_session\n").unwrap();
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    let told = said(&id, "four", cx).await;
    assert!(
        matches!(&told, OpResult::Text(text) if text.contains("Queued")),
        "a send while the agent starts waits behind the kept rows: {told:?}"
    );
    assert_eq!(
        waiting(&rows(&id, cx).await),
        ["two", "three", "four"],
        "the kept rows stay in front of the new message"
    );
    std::fs::write(agent.path("session-now"), "").unwrap();
    // The agent's first turn after the restart holds, so the test ends it for the next row.
    wait_for_users(&id, &["one", "two"], cx).await;
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_users(&id, &["one", "two", "three", "four"], cx).await;
    assert!(
        rows(&id, cx).await.is_empty(),
        "every kept row went once and only once: {:?}",
        kinds_of(&id, cx).await
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_crash_after_a_row_leaves_the_store_never_sends_it_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_crash"], &[holding(), turn(&["b"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    said(&id, "two", cx).await;
    // The drain stops between the row leaving the store and its prompt going, where a crash is.
    let (release, held) = async_channel::bounded(1);
    fixture
        .workspace
        .update(cx, |workspace, _| workspace.hold_queue(held));
    let stored = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut left = stored.queued_messages().unwrap();
    while !left.is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the row never left the store: {left:?}"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
        left = stored.queued_messages().unwrap();
    }
    assert_eq!(
        users(&kinds_of(&id, cx).await),
        ["one"],
        "the prompt had not gone when the row left"
    );

    let fixture = fixture.restart(cx, |_| {}).await;
    drop(release);
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    assert!(
        rows(&id, cx).await.is_empty(),
        "the row the store no longer holds does not come back"
    );
    // The thread was live when the old process died, so it waits resting until it is shown.
    assert_eq!(
        count(&kinds_of(&id, cx).await, |kind| matches!(
            kind,
            EventKind::Started
        )),
        1
    );
    wake_shown(&id, cx).await.unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    cx.run_until_parked();
    assert_eq!(
        users(&kinds_of(&id, cx).await),
        ["one"],
        "a restart after the row left never sends it again"
    );
    stop(&id, cx).await;
    drop(fixture);
}

#[gpui::test]
async fn a_send_while_the_reply_ends_waits_behind_the_message_already_waiting(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_behind"], &[holding(), turn(&["b"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    said(&id, "two", cx).await;
    // Hold the drain after it takes "two", so the send lands while the reply is ending.
    let (release, held) = async_channel::bounded(1);
    fixture
        .workspace
        .update(cx, |workspace, _| workspace.hold_queue(held));
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !rows(&id, cx).await.is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the front row never left: {:?}",
            kinds_of(&id, cx).await
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let told = said(&id, "three", cx).await;
    assert!(
        matches!(&told, OpResult::Text(text) if text.contains("Queued")),
        "a send during the drain waits: {told:?}"
    );
    assert_eq!(
        waiting(&rows(&id, cx).await),
        ["three"],
        "the later message waits behind the row whose turn is opening"
    );
    drop(release);
    wait_for_users(&id, &["one", "two", "three"], cx).await;
    assert!(rows(&id, cx).await.is_empty(), "both rows went once");
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_turn_that_runs_keeps_the_waiting_messages_in_order(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_guard"], &[holding(), turn(&["b"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    said(&id, "two", cx).await;
    said(&id, "three", cx).await;
    // A session that opens, or a turn end that arrives late, drains while "one" still runs.
    let drain = cx.update(|cx| {
        let handle = fixture.workspace.handle();
        let id = id.clone();
        cx.spawn(async move |_| {
            crate::thread::queue::drain(&handle, &id).await;
        })
    });
    drain.await;
    assert_eq!(
        waiting(&rows(&id, cx).await),
        ["two", "three"],
        "the running turn keeps the queue in order"
    );
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_users(&id, &["one", "two", "three"], cx).await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn steering_a_waiting_message_with_no_turn_changes_nothing_when_it_is_refused(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_refused"], &[holding()]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    said(&id, "two", cx).await;
    said(&id, "three", cx).await;
    stop_and_wait(&id, cx).await;
    let row = rows(&id, cx).await[1].id;
    let refused = op(
        Op::Thread(ThreadOp::Steer {
            id: id.clone(),
            text: None,
            message: Some(row),
            attachments: Vec::new(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(refused.to_string().contains("not running"), "{refused}");
    assert_eq!(
        waiting(&rows(&id, cx).await),
        ["two", "three"],
        "a refused steer leaves the row where it was"
    );
}

fn reply(id: &Value, result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn update(session: &str, kind: &str, text: &str, message_id: Option<&str>) -> Value {
    let mut chunk = json!({
        "sessionUpdate": kind,
        "content": {"type": "text", "text": text},
    });
    if let Some(message_id) = message_id {
        chunk["messageId"] = json!(message_id);
    }
    json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {"sessionId": session, "update": chunk},
    })
}

fn permission_request(session: &str, permission: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": PERMISSION_ID,
        "method": "session/request_permission",
        "params": {
            "sessionId": session,
            "toolCall": permission["toolCall"].clone(),
            "options": permission["options"].clone(),
        },
    })
}

const PERMISSION_ID: i64 = 7;

fn sleep_child(dir: &Path) {
    let child = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    std::fs::write(dir.join("sleep.pid"), child.id().to_string()).unwrap();
    // The agent's own process tree ends the child; the test never waits for it.
    std::mem::forget(child);
}

#[gpui::test]
async fn acp_prompt_carries_an_image_and_a_text_file(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_files"], &[turn(&["got it"], "end_turn")]);
    write_initialize(
        &agent,
        &json!({ "promptCapabilities": {"image": true, "embeddedContext": true} }),
    );
    let id = started(&fixture, &agent, cx).await;
    let note = agent.path("note.txt");
    std::fs::write(&note, "hello\n").unwrap();
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let attachments = vec![
        Attachment::Image {
            name: "shot.png".into(),
            mime_type: "image/png".into(),
            data: png.into(),
            uri: None,
            size: kg_domain::base64::decode(png).unwrap().len() as u64,
        },
        Attachment::File {
            name: "note.txt".into(),
            uri: note.display().to_string(),
            mime_type: Some("text/plain".into()),
            size: 6,
        },
    ];
    op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "look".into(),
            attachments,
        }),
        cx,
    )
    .await
    .unwrap();
    _ = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let prompt = read_json(&agent.path("prompt"), cx);
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert_eq!(blocks[0]["type"], "text");
    assert_eq!(blocks[0]["text"], "look");
    assert_eq!(blocks[1]["type"], "image");
    assert_eq!(blocks[1]["mimeType"], "image/png");
    assert_eq!(blocks[1]["data"], png);
    assert!(blocks[1]["uri"].as_str().unwrap().starts_with("file://"));
    assert_eq!(blocks[2]["type"], "resource");
    assert_eq!(blocks[2]["resource"]["text"], "hello\n");
    let kinds = kinds_of(&id, cx).await;
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Message {
                role: Role::User,
                attachments,
                ..
            } if attachments.len() == 2
        )),
        "the transcript keeps the files: {kinds:?}"
    );
    let copies = kinds
        .iter()
        .find_map(|kind| match kind {
            EventKind::Message {
                role: Role::User,
                attachments,
                ..
            } if attachments.len() == 2 => Some(attachments),
            _ => None,
        })
        .expect("the message's copies");
    for copy in copies {
        let uri = match copy {
            Attachment::Image { uri: Some(uri), .. } | Attachment::File { uri, .. } => uri,
            Attachment::Image { uri: None, .. } => panic!("a sent image keeps its copy"),
            Attachment::Mention { .. } => continue,
        };
        assert!(
            Path::new(uri).ends_with(copy.name()),
            "a copy keeps the name its card shows: {uri}"
        );
    }
    assert_stored_image(copies, png);
}

#[gpui::test]
async fn acp_prompt_links_a_file_the_agent_takes_no_embedded_text_for(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_link"], &[turn(&["got it"], "end_turn")]);
    write_initialize(&agent, &json!({ "promptCapabilities": { "image": true } }));
    let id = started(&fixture, &agent, cx).await;
    let note = agent.path("note.txt");
    std::fs::write(&note, "hello\n").unwrap();
    op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "look".into(),
            attachments: vec![Attachment::File {
                name: "note.txt".into(),
                uri: note.display().to_string(),
                mime_type: Some("text/plain".into()),
                size: 6,
            }],
        }),
        cx,
    )
    .await
    .unwrap();
    _ = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let prompt = read_json(&agent.path("prompt"), cx);
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert_eq!(
        blocks[1]["type"], "resource_link",
        "an agent without embeddedContext gets a link, not text it did not ask for"
    );
    assert_eq!(blocks[1]["name"], "note.txt");
    assert!(blocks[1]["uri"].as_str().unwrap().starts_with("file://"));
}

#[gpui::test]
async fn acp_prompt_links_a_file_that_is_not_text(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_bytes"], &[turn(&["got it"], "end_turn")]);
    write_initialize(
        &agent,
        &json!({ "promptCapabilities": { "image": true, "embeddedContext": true } }),
    );
    let id = started(&fixture, &agent, cx).await;
    let blob = agent.path("blob.bin");
    std::fs::write(&blob, [0xff_u8, 0xfe]).unwrap();
    op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "look".into(),
            attachments: vec![Attachment::File {
                name: "blob.bin".into(),
                uri: blob.display().to_string(),
                mime_type: Some("application/octet-stream".into()),
                size: 2,
            }],
        }),
        cx,
    )
    .await
    .unwrap();
    _ = wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let prompt = read_json(&agent.path("prompt"), cx);
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert_eq!(
        blocks[1]["type"], "resource_link",
        "bytes that are not text cannot be an embedded text resource"
    );
    assert_eq!(blocks[1]["size"], 2);
}

#[gpui::test]
async fn acp_prompt_with_files_waits_for_a_session_that_is_still_starting(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_late"], &[]);
    std::fs::write(agent.path("modes"), "hang_init\n").unwrap();
    let started = expect_thread(fixture.run_acp(&agent.program()), cx).await;
    let id = started.id.clone();
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Starting);
    // A text prompt needs no capability, so it goes while the agent has said nothing.
    op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "hello".into(),
            attachments: Vec::new(),
        }),
        cx,
    )
    .await
    .unwrap();
    let sent = op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "look".into(),
            attachments: vec![image_attachment()],
        }),
        cx,
    )
    .await;
    let Err(OpError::Invalid(message)) = sent else {
        panic!("the files wait for the session: {sent:?}");
    };
    assert!(
        message.contains("still starting"),
        "an unopened session is not a missing capability: {message}"
    );
    assert!(!agent.path("prompt").exists(), "nothing reached the agent");
    stop_and_wait(&id, cx).await;
}

#[gpui::test]
async fn acp_prompt_refuses_an_image_the_agent_cannot_take(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_no_image"], &[]);
    let id = started(&fixture, &agent, cx).await;
    let sent = op(
        Op::Thread(ThreadOp::Input {
            id,
            terminal: None,
            text: "look".into(),
            attachments: vec![image_attachment()],
        }),
        cx,
    )
    .await;
    let Err(OpError::Invalid(message)) = sent else {
        panic!("the image is refused: {sent:?}");
    };
    assert!(message.contains("cannot take images"), "{message}");
    assert!(!agent.path("prompt").exists(), "nothing reached the agent");
}

#[test]
fn fake_agent() {
    let Ok(dir) = std::env::var("KG_FAKE_ACP_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    std::fs::write(dir.join("pid"), std::process::id().to_string()).unwrap();
    let mut open: Option<(Value, Value)> = None;
    let mut session = String::new();
    let mut out = std::io::stdout();
    let stdin = std::io::stdin();
    let stdin = stdin.lock();
    let mut lines = stdin.lines().map_while(Result::ok);
    while let Some(line) = lines.next() {
        crate::log::error(format_args!(
            "FAKE got: {}",
            line.chars().take(80).collect::<String>()
        ));
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = message["id"].clone();
        let method = message["method"].as_str().unwrap_or_default();
        if method.is_empty() {
            // A response to a request this agent made: what kagan answered the permission with.
            std::fs::write(dir.join("permission"), &line).unwrap();
            continue;
        }
        match method {
            "initialize" => {
                if live(&dir, "fail_init") {
                    crate::log::error(format_args!("the agent cannot start"));
                    std::process::exit(3);
                }
                if live(&dir, "hang_init") {
                    continue;
                }
                let capabilities = capabilities(&dir);
                write(
                    &mut out,
                    &reply(
                        &id,
                        &json!({"protocolVersion": 1, "agentCapabilities": capabilities}),
                    ),
                );
            }
            "session/new" => {
                let _ = std::fs::write(dir.join("new"), &line);
                if let Some(named) = new_session(&dir, &mut out, &id) {
                    session = named;
                    late_catalog(&dir, &session, &mut out);
                }
            }
            "session/load" | "session/fork" => {
                let opened = if method == "session/load" {
                    loaded(&dir, &mut out, &id, &line)
                } else {
                    forked(&dir, &mut out, &id, &line)
                };
                if let Some(named) = opened {
                    session = named;
                }
            }
            "session/prompt" => {
                let after = prompted(&dir, &mut out, &mut lines, &line, &session, &id);
                if let Some(held) = after.hold {
                    open = Some(held);
                }
                if after.quit {
                    return;
                }
            }
            "session/set_mode" | "session/set_config_option" => {
                set_call(&dir, method, &line);
                write(&mut out, &reply(&id, &set_reply(method)));
            }
            "session/cancel" => cancel(&dir, &mut out, &mut open),
            method if !id.is_null() => {
                write(
                    &mut out,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {"code": -32601, "message": format!("no {method}")},
                    }),
                );
            }
            _ => {}
        }
    }
}

fn cancel(dir: &Path, out: &mut std::io::Stdout, open: &mut Option<(Value, Value)>) {
    std::fs::write(dir.join("cancelled"), "").unwrap();
    if let Some((id, _record)) = open.take() {
        write(out, &reply(&id, &json!({ "stopReason": "cancelled" })));
    }
}

fn ends(record: &Value) -> bool {
    for line in record["stderr"].as_array().cloned().unwrap_or_default() {
        crate::log::error(format_args!("{}", line.as_str().unwrap_or_default()));
    }
    if let Some(code) = record["exit"].as_i64() {
        std::process::exit(i32::try_from(code).unwrap_or(1));
    }
    if record["signal"].as_bool() == Some(true) {
        let _ = std::process::Command::new("kill")
            .args(["-9", &std::process::id().to_string()])
            .status();
    }
    false
}

fn turn_chunks(out: &mut std::io::Stdout, session: &str, record: &Value, dir: &Path) {
    if live(dir, "echo") {
        write(out, &update(session, "user_message_chunk", "echo me", None));
    }
    let message_id = live(dir, "ids").then_some("msg_1");
    for chunk in record["chunks"].as_array().cloned().unwrap_or_default() {
        let text = chunk.as_str().unwrap_or_default();
        write(
            out,
            &update(session, "agent_message_chunk", text, message_id),
        );
    }
}

struct After {
    hold: Option<(Value, Value)>,
    quit: bool,
}

// Turns are global across the agent's processes: a later process replays the same turns file
// from the start, so a counter hands each prompt the next turn in order. Prompts never overlap a
// restart, so no lock guards it.
fn take_turn(dir: &Path) -> Value {
    let at: usize = std::fs::read_to_string(dir.join("turns-taken"))
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or_default();
    let _ = std::fs::write(dir.join("turns-taken"), format!("{}\n", at + 1));
    std::fs::read_to_string(dir.join("turns.ndjson"))
        .unwrap_or_default()
        .lines()
        .nth(at)
        .and_then(|line| serde_json::from_str::<Value>(line).ok())
        .unwrap_or_else(|| turn(&[], "end_turn"))
}

fn prompted(
    dir: &Path,
    out: &mut std::io::Stdout,
    lines: &mut impl Iterator<Item = String>,
    request: &str,
    session: &str,
    id: &Value,
) -> After {
    let record = take_turn(dir);
    if live(dir, "record_prompt") {
        let _ = std::fs::write(dir.join("prompt.json"), request);
    }
    let _ = std::fs::write(dir.join("prompt"), request);
    if record["sleep"].as_bool() == Some(true) {
        sleep_child(dir);
    }
    if live(dir, "fork") {
        record_prompt(dir, out, session, request);
    }
    match record["updates"].as_array() {
        Some(updates) => {
            for update in updates {
                write(out, &notice(session, update));
            }
        }
        None => turn_chunks(out, session, &record, dir),
    }
    let mut answered = false;
    if let Some(permission) = record.get("permission") {
        answered = permission_step(dir, lines, out, session, permission, id);
    }
    let hold = record["hold"].as_bool() == Some(true) && !answered;
    if !answered && !hold {
        let stop = record["stopReason"].as_str().unwrap_or("end_turn");
        write(out, &reply(id, &json!({ "stopReason": stop })));
    }
    if record["shut_in"].as_bool() == Some(true) {
        close_stdin_then_print(out);
    }
    After {
        hold: hold.then(|| (id.clone(), record.clone())),
        quit: record["quit"].as_bool() == Some(true) || ends(&record),
    }
}

// Closes the read end kagan writes to, then prints two lines of its own. Kagan cannot answer
// either one: the agent's stdin is gone.
#[cfg(unix)]
fn close_stdin_then_print(out: &mut std::io::Stdout) {
    use std::os::fd::FromRawFd as _;
    // SAFETY: fd 0 belongs to this process and nothing else here holds it.
    drop(unsafe { std::fs::File::from_raw_fd(0) });
    let _ = writeln!(out, "noise one");
    let _ = out.flush();
    // Long enough for kagan's write of its answer to fail and the connection to wind down.
    std::thread::sleep(std::time::Duration::from_millis(300));
    let _ = writeln!(out, "noise two");
    let _ = out.flush();
}

#[cfg(not(unix))]
fn close_stdin_then_print(_out: &mut std::io::Stdout) {}

fn capabilities(dir: &Path) -> Value {
    if let Ok(text) = std::fs::read_to_string(dir.join("initialize.json"))
        && let Ok(parsed) = serde_json::from_str::<Value>(&text)
    {
        return parsed;
    }
    let mut caps = json!({ "loadSession": live(dir, "refuse_load") || live(dir, "fork") });
    // `fork` without `loadSession` is not a fork kagan can use; the `no_load` switch covers it.
    if live(dir, "no_load") {
        caps["loadSession"] = json!(false);
    }
    if live(dir, "fork") {
        caps["sessionCapabilities"] = json!({ "fork": {} });
    }
    caps
}

// Whether the test flipped this switch: the file is read per request, so a test can arm the fork
// after the thread is already running.
fn live(dir: &Path, name: &str) -> bool {
    std::fs::read_to_string(dir.join("modes"))
        .unwrap_or_default()
        .lines()
        .any(|line| line == name)
}

// The session's own person's messages, kept across processes so a later process forks or replays
// them: each entry names its message, its cursor, and its text.
fn history(dir: &Path, session: &str) -> Vec<Value> {
    serde_json::from_str(
        &std::fs::read_to_string(dir.join("histories").join(format!("{session}.json")))
            .unwrap_or_default(),
    )
    .unwrap_or_default()
}

fn save_history(dir: &Path, session: &str, messages: &[Value]) {
    let _ = std::fs::create_dir_all(dir.join("histories"));
    let _ = std::fs::write(
        dir.join("histories").join(format!("{session}.json")),
        Value::Array(messages.to_vec()).to_string(),
    );
}

fn prompt_text(request: &str) -> String {
    serde_json::from_str::<Value>(request)
        .ok()
        .and_then(|request| request["params"]["prompt"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|block| {
            (block.get("type").and_then(Value::as_str) == Some("text"))
                .then(|| block.get("text")?.as_str())
                .flatten()
        })
        .collect()
}

// Records the prompt in the session's history and replays it the way a forking agent does: the
// person's chunk with its message id, then the cursor before it, ahead of the turn's own chunks.
fn record_prompt(dir: &Path, out: &mut std::io::Stdout, session: &str, request: &str) {
    let mut messages = history(dir, session);
    let at = messages.len() + 1;
    let (message, cursor) = (format!("u{at}"), format!("c{at}"));
    messages.push(json!({"message": message, "cursor": cursor, "text": prompt_text(request)}));
    save_history(dir, session, &messages);
    let mut chunk = json!({
        "sessionUpdate": "user_message_chunk",
        "content": {"type": "text", "text": prompt_text(request)},
    });
    if !live(dir, "fork_no_ids") {
        chunk["messageId"] = json!(message);
    }
    write(out, &notice(session, &chunk));
    write(
        out,
        &notice(
            session,
            &json!({
                "sessionUpdate": "cursor_update",
                "cursorId": cursor,
                "capabilities": {"fork": {}},
                "anchor": {"type": "user_message", "messageId": message, "position": "before"},
            }),
        ),
    );
}

// A fork's history is the source's prefix before the cursor's message, or the whole history
// without a cursor. The new id counts the source's forks, so two forks never share one.
fn forked(dir: &Path, out: &mut std::io::Stdout, id: &Value, line: &str) -> Option<String> {
    let _ = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("fork"))
        .and_then(|mut file| {
            use std::io::Write as _;
            writeln!(file, "{line}")
        });
    if live(dir, "refuse_fork") {
        write(
            out,
            &json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": -32602, "message": "this agent cannot fork"},
            }),
        );
        return None;
    }
    let request: Value = serde_json::from_str(line).unwrap_or_default();
    // A test holds the fork mid-flight to send during the edit or to restart before it opens.
    if live(dir, "hold_session") {
        for _ in 0..600 {
            if dir.join("session-now").exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    let source = request["params"]["sessionId"].as_str().unwrap_or_default();
    let at = request["params"]["cursorId"].as_str().map(cursor_message);
    let messages = history(dir, source);
    let prefix: Vec<Value> = match at {
        Some(want) => messages
            .iter()
            .take_while(|message| message["message"] != want)
            .cloned()
            .collect(),
        None => messages,
    };
    let mut nth = 1;
    if let Ok(entries) = std::fs::read_dir(dir.join("histories")) {
        nth += entries
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(format!("{source}-f").as_str())
            })
            .count();
    }
    let forked = format!("{source}-f{nth}");
    save_history(dir, &forked, &prefix);
    write(out, &reply(id, &json!({ "sessionId": forked })));
    Some(forked)
}

fn cursor_message(cursor: &str) -> String {
    cursor.replacen('c', "u", 1)
}

fn loaded(dir: &Path, out: &mut std::io::Stdout, id: &Value, line: &str) -> Option<String> {
    let _ = std::fs::write(dir.join("load"), line);
    if live(dir, "refuse_load") {
        write(
            out,
            &json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": -32000, "message": "this conversation is gone"},
            }),
        );
        return None;
    }
    let request: Value = serde_json::from_str(line).unwrap_or_default();
    let session = request["params"]["sessionId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    for update in replay_updates(dir) {
        write(out, &notice(&session, &update));
    }
    // The stored session's own person's messages and cursors, so the client aligns them with the
    // thread's log instead of doubling the transcript.
    for message in history(dir, &session) {
        let mut chunk = json!({
            "sessionUpdate": "user_message_chunk",
            "content": {"type": "text", "text": message["text"]},
        });
        if !live(dir, "fork_no_ids") {
            chunk["messageId"] = message["message"].clone();
        }
        write(out, &notice(&session, &chunk));
        write(
            out,
            &notice(
                &session,
                &json!({
                    "sessionUpdate": "cursor_update",
                    "cursorId": message["cursor"],
                    "capabilities": {"fork": {}},
                    "anchor": {
                        "type": "user_message",
                        "messageId": message["message"],
                        "position": "before",
                    },
                }),
            ),
        );
    }
    write(out, &reply(id, &answered(dir, "load", &session)));
    Some(session)
}

fn replay_updates(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join("replay.ndjson"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect()
}

// A second catalog after the session starts, so a test can prove a run waits for one.
fn late_catalog(dir: &Path, session: &str, out: &mut std::io::Stdout) {
    let Ok(text) = std::fs::read_to_string(dir.join("late-options.json")) else {
        return;
    };
    let Ok(update) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    std::thread::sleep(std::time::Duration::from_millis(150));
    write(out, &notice(session, &update));
}

fn notice(session: &str, update: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {"sessionId": session, "update": update},
    })
}

fn permission_step(
    dir: &Path,
    lines: &mut impl Iterator<Item = String>,
    out: &mut std::io::Stdout,
    session: &str,
    permission: &Value,
    prompt: &Value,
) -> bool {
    write(out, &permission_request(session, permission));
    // An agent that hangs up with its request open never answers it: it waits for the test to say
    // the card is up, then goes, and the card must not outlive it.
    if permission["hangup"].as_bool() == Some(true) {
        let signal = dir.join("hangup");
        for _ in 0..600 {
            if signal.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        std::process::exit(0);
    }
    // An agent that ends its turn without waiting for the answer leaves the request open.
    if permission["abandon"].as_bool() == Some(true) {
        write(out, &reply(prompt, &json!({ "stopReason": "end_turn" })));
        return true;
    }
    let mut answered = false;
    for line in lines.by_ref() {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if message["method"] == "session/cancel" {
            std::fs::write(dir.join("cancelled"), "").unwrap();
            write(out, &reply(prompt, &json!({ "stopReason": "cancelled" })));
            answered = true;
            continue;
        }
        if message["id"] != json!(PERMISSION_ID) {
            continue;
        }
        if let Some(option) = message["result"]["outcome"]["optionId"].as_str() {
            std::fs::write(dir.join("answer"), option).unwrap();
        } else {
            std::fs::write(dir.join("refused"), message.to_string()).unwrap();
        }
        break;
    }
    answered
}

fn new_session(dir: &Path, out: &mut std::io::Stdout, id: &Value) -> Option<String> {
    if let Ok(refused) = std::fs::read_to_string(dir.join("refuse")) {
        let error = serde_json::from_str::<Value>(&refused)
            .unwrap_or_else(|_| json!({"code": -1, "message": refused}));
        write(out, &json!({"jsonrpc": "2.0", "id": id, "error": error}));
        return None;
    }
    // A test holds the session closed to send while the agent runs but the session is not open.
    if live(dir, "hold_session") {
        for _ in 0..600 {
            if dir.join("session-now").exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    let session = take_session(dir);
    save_history(dir, &session, &[]);
    write(out, &reply(id, &answered(dir, "new", &session)));
    if live(dir, "commands") {
        write(
            out,
            &notice(
                &session,
                &json!({
                    "sessionUpdate": "available_commands_update",
                    "availableCommands": [{
                        "name": "compact",
                        "description": "Summarise the conversation",
                        "input": {"hint": "What should it keep?"},
                    }],
                }),
            ),
        );
    }
    Some(session)
}

// What the agent answers a set call: the config call names the options it changed.
fn set_reply(method: &str) -> Value {
    if method == "session/set_config_option" {
        json!({ "configOptions": [] })
    } else {
        json!({})
    }
}

// One call kagan sent to change a mode or an option, kept for the test to read.
fn set_call(dir: &Path, method: &str, line: &str) {
    let name = method.trim_start_matches("session/set_").replace('_', "-");
    let _ = std::fs::write(dir.join(format!("set-{name}")), line);
}

// The answer's own body when the test wrote one, with the session id it just handed out.
fn answered(dir: &Path, which: &str, session: &str) -> Value {
    let mut answer: Value = std::fs::read_to_string(dir.join(format!("answer-{which}.json")))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    if !answer.is_object() {
        answer = json!({});
    }
    answer["sessionId"] = json!(session);
    answer
}

fn take_session(dir: &Path) -> String {
    let text = std::fs::read_to_string(dir.join("sessions")).unwrap_or_default();
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default().to_owned();
    let rest: Vec<&str> = lines.collect();
    std::fs::write(dir.join("sessions"), rest.join("\n") + "\n").unwrap();
    first
}

fn write(out: &mut std::io::Stdout, message: &Value) {
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

// A forking agent: every prompt lands in the session's history with the cursor before it, so a
// later process forks or replays the same messages.
pub(super) fn fork_agent(sessions: &[&str], turns: &[Value]) -> Agent {
    let agent = Agent::new(sessions, turns);
    std::fs::write(agent.path("modes"), "fork\ncursors\n").unwrap();
    agent
}

pub(super) async fn user_rows(id: &ThreadId, cx: &mut TestAppContext) -> Vec<(u64, String)> {
    events(id, cx)
        .await
        .into_iter()
        .filter_map(|event| match event.kind {
            EventKind::Message {
                role: Role::User,
                text,
                ..
            } => Some((event.seq, text)),
            _ => None,
        })
        .collect()
}

fn forks_of(fixture: &Fixture, id: &ThreadId) -> Forks {
    kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3"))
        .unwrap()
        .forks_all()
        .unwrap()
        .remove(id)
        .unwrap_or(Forks::None)
}

fn fork_requests(agent: &Agent) -> Vec<Value> {
    std::fs::read_to_string(agent.path("fork"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect()
}

fn wait_for_forks(agent: &Agent, count: usize, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if fork_requests(agent).len() >= count {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the agent never forked"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub(super) fn wait_for_points(fixture: &Fixture, id: &ThreadId, cx: &mut TestAppContext) {
    // The agent announces its cursor after the prompt lands; an edit needs the point itself,
    // not just the advertised support.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if matches!(forks_of(fixture, id), Forks::Session { before } if !before.is_empty()) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the agent never announced a fork point"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn wait_for_fork(agent: &Agent, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if agent.path("fork").exists() {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the agent never forked"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn continue_op(id: &ThreadId, after: Option<u64>, title: Option<&str>) -> Op {
    Op::Thread(ThreadOp::Continue {
        id: id.clone(),
        after,
        title: title.map(str::to_owned),
    })
}

fn write_initialize(agent: &Agent, capabilities: &Value) {
    std::fs::write(agent.path("initialize.json"), capabilities.to_string()).unwrap();
}

async fn pending_once(id: &ThreadId, cx: &mut TestAppContext) -> PendingInteraction {
    let OpResult::Interactions(asked) =
        op(Op::Thread(ThreadOp::Interactions { id: id.clone() }), cx)
            .await
            .unwrap()
    else {
        panic!("interactions")
    };
    assert_eq!(asked.len(), 1);
    asked.into_iter().next().unwrap()
}

async fn answer_question(
    id: &ThreadId,
    open: &PendingInteraction,
    option: &str,
    cx: &mut TestAppContext,
) {
    cx.update(|cx| Workspace::answer(id, open.id.clone(), option.into(), cx))
        .await
        .unwrap();
}

async fn refused_prompt_after_end(id: &ThreadId, cx: &mut TestAppContext) {
    let before = kinds_of(id, cx).await.len();
    let refused = op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "again".into(),
            attachments: Vec::new(),
        }),
        cx,
    )
    .await;
    assert!(
        matches!(refused, Err(OpError::Invalid(ref message)) if message.contains("start the thread again")),
        "{refused:?}"
    );
    assert_eq!(
        kinds_of(id, cx).await.len(),
        before,
        "a refused prompt writes nothing"
    );
}

async fn run_with_option(
    fixture: &Fixture,
    agent: &Agent,
    cx: &mut TestAppContext,
) -> (Thread, Value) {
    let Op::Thread(ThreadOp::Run(mut run)) = fixture.run_acp(&agent.program()) else {
        panic!("a run")
    };
    run.options = vec![OptionChoice {
        id: "model".into(),
        value: "opus".into(),
    }];
    let started = cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Run(run)), cx));
    drive(&started, cx);
    let OpResult::Thread(thread) = started.await.unwrap() else {
        panic!("thread")
    };
    let sent = read_json(&agent.path("set-config-option"), cx);
    (thread, sent)
}

fn assert_stored_image(copies: &[Attachment], png: &str) {
    let image = copies
        .iter()
        .find(|copy| matches!(copy, Attachment::Image { .. }))
        .expect("the message's image copy");
    let Attachment::Image {
        data, uri, size, ..
    } = image
    else {
        panic!("the image copy");
    };
    assert!(
        data.is_empty(),
        "the stored image carries no base64 payload"
    );
    assert!(
        uri.as_deref()
            .is_some_and(|uri| Path::new(uri).ends_with("shot.png"))
    );
    assert_eq!(*size, kg_domain::base64::decode(png).unwrap().len() as u64);
}

fn image_attachment() -> Attachment {
    Attachment::Image {
        name: "shot.png".into(),
        mime_type: "image/png".into(),
        data: "AA==".into(),
        uri: None,
        size: 1,
    }
}

pub(super) async fn wait_for_first_turn(id: &ThreadId, cx: &mut TestAppContext) -> Vec<EventKind> {
    wait_for(
        id,
        |kinds| count(kinds, |kind| matches!(kind, EventKind::TurnStarted)) == 1,
        cx,
    )
    .await
}

async fn wait_for_turn(id: &ThreadId, cx: &mut TestAppContext) -> Vec<EventKind> {
    wait_for(
        id,
        |kinds| {
            kinds
                .iter()
                .any(|kind| matches!(kind, EventKind::TurnStarted))
        },
        cx,
    )
    .await
}

async fn continued(
    id: &ThreadId,
    after: Option<u64>,
    title: Option<&str>,
    cx: &mut TestAppContext,
) -> Thread {
    let record = expect_thread(continue_op(id, after, title), cx).await;
    wait_for_status(&record.id, ThreadStatus::Active, cx).await;
    record
}

fn dispatch_edit_sent(
    id: &ThreadId,
    seq: u64,
    text: &str,
    cx: &mut TestAppContext,
) -> crate::RuntimeTask<crate::host::database::Result<OpResult>> {
    let id = id.clone();
    let text = text.to_owned();
    cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::EditSent { id, seq, text }), cx))
}

pub(super) async fn edit_sent(id: &ThreadId, seq: u64, text: &str, cx: &mut TestAppContext) {
    let editing = dispatch_edit_sent(id, seq, text, cx);
    drive(&editing, cx);
    editing.await.unwrap();
}

async fn send_two(fixture: &Fixture, cx: &mut TestAppContext) -> (Agent, ThreadId) {
    let agent = fork_agent(
        &["ses_two"],
        &[turn(&["first"], "end_turn"), turn(&["second"], "end_turn")],
    );
    let id = started(fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    send(&id, "two", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("second"), cx).await;
    (agent, id)
}

#[gpui::test]
async fn a_chat_whose_agent_does_not_fork_has_no_forks(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_plain"], &[turn(&["hi"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert_eq!(forks_of(&fixture, &id), Forks::None);
    stop(&id, cx).await;
}

#[gpui::test]
async fn edit_sent_without_fork_points_rewinds_and_starts_a_fresh_session_seeded_with_history(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_plain_edit"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["second"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
        ],
    );
    std::fs::write(agent.path("modes"), "record_prompt\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    send(&id, "two", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("second"), cx).await;
    assert_eq!(forks_of(&fixture, &id), Forks::None);
    let edit = user_rows(&id, cx).await[1].0;
    edit_sent(&id, edit, "two edited", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("edited reply"), cx).await;
    assert!(
        !agent.path("fork").exists(),
        "a fallback edit opens a fresh session instead of forking"
    );
    let rows = user_rows(&id, cx).await;
    assert_eq!(
        rows.iter()
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>(),
        ["one", "two edited"]
    );
    let prompt: Value =
        serde_json::from_str(&std::fs::read_to_string(agent.path("prompt.json")).unwrap()).unwrap();
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    let wire = blocks[0]["text"].as_str().unwrap_or_default();
    assert!(
        wire.contains("Earlier conversation"),
        "the fresh session is seeded with the turns before the edit: {blocks:?}"
    );
    assert!(
        wire.contains("You: one") && wire.contains("Agent: first"),
        "the seed replays turn 1 on the wire: {blocks:?}"
    );
    assert!(
        wire.contains("rewound"),
        "the rewind note rides the wire: {blocks:?}"
    );
    assert_eq!(
        rows.last().unwrap().1,
        "two edited",
        "the transcript stores only the edited text"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn edit_sent_without_history_seeds_no_header_but_still_rewinds(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_plain_first"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
        ],
    );
    std::fs::write(agent.path("modes"), "record_prompt\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert_eq!(forks_of(&fixture, &id), Forks::None);
    let edit = user_rows(&id, cx).await[0].0;
    edit_sent(&id, edit, "one edited", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("edited reply"), cx).await;
    let prompt: Value =
        serde_json::from_str(&std::fs::read_to_string(agent.path("prompt.json")).unwrap()).unwrap();
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    let wire = blocks[0]["text"].as_str().unwrap_or_default();
    assert!(
        !wire.contains("Earlier conversation"),
        "no turns before the first message means no header: {blocks:?}"
    );
    assert!(
        wire.contains("rewound"),
        "the rewind note still rides the wire: {blocks:?}"
    );
    let rows = user_rows(&id, cx).await;
    assert_eq!(
        rows.iter()
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>(),
        ["one edited"],
        "the transcript stores only the edited text"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn continue_without_fork_points_copies_history_and_seeds_the_fresh_session_on_the_next_prompt(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_plain_cont"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["second"], "end_turn"),
            turn(&["third"], "end_turn"),
        ],
    );
    std::fs::write(agent.path("modes"), "record_prompt\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    send(&id, "two", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("second"), cx).await;
    assert_eq!(forks_of(&fixture, &id), Forks::None);
    let before = user_rows(&id, cx).await;
    let record = continued(&id, None, None, cx).await;
    assert!(
        !agent.path("fork").exists(),
        "a fallback continue opens a fresh session instead of forking"
    );
    let kinds = kinds_of(&record.id, cx).await;
    assert_eq!(users(&kinds), ["one", "two"]);
    send(&record.id, "three", cx).await;
    wait_for(&record.id, |kinds| agent_said(kinds).contains("third"), cx).await;
    let prompt: Value =
        serde_json::from_str(&std::fs::read_to_string(agent.path("prompt.json")).unwrap()).unwrap();
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert!(
        blocks[0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("Earlier conversation"),
        "the next prompt carries the copied history: {blocks:?}"
    );
    assert_eq!(
        users(&kinds_of(&record.id, cx).await),
        ["one", "two", "three"],
        "the stored new prompt stays clean"
    );
    assert_eq!(
        users(&kinds_of(&id, cx).await),
        before.into_iter().map(|(_, text)| text).collect::<Vec<_>>(),
        "the original thread is untouched"
    );
    stop(&id, cx).await;
    stop(&record.id, cx).await;
}

#[gpui::test]
async fn fork_without_load_is_not_offered(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_noload"], &[turn(&["hi"], "end_turn")]);
    std::fs::write(agent.path("modes"), "fork\nno_load\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    assert_eq!(
        forks_of(&fixture, &id),
        Forks::None,
        "a fork without a load is not a fork the thread can use"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn live_cursors_become_fork_points_for_the_message_they_precede(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (_agent, id) = send_two(&fixture, cx).await;
    let rows = user_rows(&id, cx).await;
    assert_eq!(
        rows.iter()
            .map(|(_, text)| text.clone())
            .collect::<Vec<_>>(),
        ["one", "two"]
    );
    let want: std::collections::BTreeSet<u64> = rows.iter().map(|(seq, _)| *seq).collect();
    assert_eq!(
        forks_of(&fixture, &id),
        Forks::Session { before: want },
        "each cursor lands on the message its anchor precedes"
    );
    let shown = cx.update(|cx| {
        fixture
            .workspace
            .read(cx)
            .thread(&id)
            .unwrap()
            .read(cx)
            .forks()
            .clone()
    });
    assert_eq!(shown, forks_of(&fixture, &id));
    stop(&id, cx).await;
}

#[gpui::test]
async fn edit_sent_forks_before_the_message_rewinds_and_sends_the_new_text_with_the_lead(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_edit"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["second"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
        ],
    );
    std::fs::write(agent.path("modes"), "fork\ncursors\nrecord_prompt\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    send(&id, "two", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("second"), cx).await;
    let rows = user_rows(&id, cx).await;
    let edit = rows[1].0;
    // The edit awaits the agent's fork over a new connection; `drive` moves the clock
    // gradually while it does, so the handshake's virtual deadline does not jump past it.
    edit_sent(&id, edit, "two edited", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("edited reply"), cx).await;
    let requests = fork_requests(&agent);
    assert_eq!(requests.len(), 1, "the edit forks once: {requests:?}");
    assert_eq!(requests[0]["params"]["cursorId"], json!("c2"));
    let rows = user_rows(&id, cx).await;
    assert_eq!(
        rows.iter()
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>(),
        ["one", "two edited"],
        "the read ends before the edited seq, then shows the new message"
    );
    let prompt: Value =
        serde_json::from_str(&std::fs::read_to_string(agent.path("prompt.json")).unwrap()).unwrap();
    let blocks = prompt["params"]["prompt"].as_array().unwrap();
    assert!(
        blocks[0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("rewound"),
        "the lead rides the wire only: {blocks:?}"
    );
    assert_eq!(
        rows.last().unwrap().1,
        "two edited",
        "the transcript stores exactly what the person wrote"
    );
    let conversation = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3"))
        .unwrap()
        .conversation(&id)
        .unwrap()
        .unwrap()
        .to_string();
    assert!(
        conversation.ends_with("-f1"),
        "the thread now claims the fork: {conversation}"
    );
    let Forks::Session { before } = forks_of(&fixture, &id) else {
        panic!("the fork keeps offering points")
    };
    assert!(
        before.contains(&rows[0].0) && before.contains(&rows[1].0),
        "the kept message's point comes back from the replay, the new one live: {before:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn edit_sent_while_replying_stops_first_and_the_stop_rows_are_hidden(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_stop"], &[holding(), turn(&["fixed"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_turn(&id, cx).await;
    let edit = user_rows(&id, cx).await[0].0;
    wait_for_points(&fixture, &id, cx);
    edit_sent(&id, edit, "one fixed", cx).await;
    let kinds = wait_for(&id, |kinds| agent_said(kinds).contains("fixed"), cx).await;
    assert!(
        !kinds.iter().any(|kind| matches!(
            kind,
            EventKind::TurnEnded {
                outcome: TurnOutcome::Interrupted,
                ..
            } | EventKind::Stopped
        )),
        "the stop's own rows fall inside the rewind range: {kinds:?}"
    );
    assert_eq!(users(&kinds), ["one fixed"]);
    stop(&id, cx).await;
}

#[gpui::test]
async fn waiting_messages_send_after_the_edited_reply(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_wait"],
        &[
            holding(),
            turn(&["edited reply"], "end_turn"),
            turn(&["second reply"], "end_turn"),
        ],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_turn(&id, cx).await;
    let OpResult::Text(told) = said(&id, "two", cx).await else {
        panic!("the second message waits")
    };
    assert!(told.contains("Queued"), "{told}");
    let edit = user_rows(&id, cx).await[0].0;
    wait_for_points(&fixture, &id, cx);
    edit_sent(&id, edit, "one edited", cx).await;
    let kinds = wait_for(&id, |kinds| agent_said(kinds).contains("second reply"), cx).await;
    assert_eq!(users(&kinds), ["one edited", "two"]);
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_send_during_an_edit_waits_for_it(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_hold"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
            turn(&["later reply"], "end_turn"),
        ],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    std::fs::write(agent.path("modes"), "fork\ncursors\nhold_session\n").unwrap();
    std::fs::remove_file(agent.path("session-now")).ok();
    let edit = user_rows(&id, cx).await[0].0;
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    wait_for_fork(&agent, cx);
    let OpResult::Text(told) = said(&id, "later", cx).await else {
        panic!("a send during the edit queues behind it")
    };
    assert!(told.contains("Queued"), "{told}");
    std::fs::write(agent.path("session-now"), "").unwrap();
    drive(&editing, cx);
    editing.await.unwrap();
    let kinds = wait_for(&id, |kinds| agent_said(kinds).contains("later reply"), cx).await;
    assert_eq!(users(&kinds), ["one edited", "later"]);
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_second_edit_while_one_starts_is_refused(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_race"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
        ],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    wait_for_points(&fixture, &id, cx);
    std::fs::write(agent.path("modes"), "fork\ncursors\nhold_session\n").unwrap();
    std::fs::remove_file(agent.path("session-now")).ok();
    let edit = user_rows(&id, cx).await[0].0;
    let first = dispatch_edit_sent(&id, edit, "one edited", cx);
    wait_for_fork(&agent, cx);
    let Err(OpError::Invalid(error)) = op(
        Op::Thread(ThreadOp::EditSent {
            id: id.clone(),
            seq: edit,
            text: "one edited again".into(),
        }),
        cx,
    )
    .await
    else {
        panic!("a second edit while one starts is refused")
    };
    assert!(error.contains("an edit is already starting"), "{error}");
    std::fs::write(agent.path("session-now"), "").unwrap();
    drive(&first, cx);
    first.await.unwrap();
    let kinds = wait_for(&id, |kinds| agent_said(kinds).contains("edited reply"), cx).await;
    assert_eq!(users(&kinds), ["one edited"]);
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_refused_fork_changes_nothing_and_reopens_a_running_session(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_refuse"], &[turn(&["hi"], "end_turn")]);
    std::fs::write(agent.path("modes"), "fork\ncursors\nrefuse_fork\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let before = (user_rows(&id, cx).await, forks_of(&fixture, &id));
    let source = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3"))
        .unwrap()
        .conversation(&id)
        .unwrap()
        .unwrap()
        .to_string();
    let edit = before.0[0].0;
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("a refused fork fails the edit")
    };
    assert!(error.contains("could not edit"), "{error}");
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    assert_eq!(user_rows(&id, cx).await, before.0);
    assert_eq!(forks_of(&fixture, &id), before.1);
    let kinds = kinds_of(&id, cx).await;
    assert!(
        !kinds
            .iter()
            .any(|kind| matches!(kind, EventKind::Failed { .. })),
        "a refused fork writes no Failed row: {kinds:?}"
    );
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert_eq!(
        store.conversation(&id).unwrap().unwrap().to_string(),
        source,
        "the transcript and the conversation stay"
    );
    assert!(
        agent.path("load").exists(),
        "a session that was running reopens its source"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_refused_fork_on_a_stopped_thread_stays_idle(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_refuse_idle"], &[turn(&["hi"], "end_turn")]);
    std::fs::write(agent.path("modes"), "fork\ncursors\nrefuse_fork\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    stop_and_wait(&id, cx).await;
    let before = user_rows(&id, cx).await;
    let edit = before[0].0;
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("a refused fork fails the edit")
    };
    assert!(error.contains("could not edit"), "{error}");
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    wait_for_status(&id, ThreadStatus::Idle, cx).await;
    assert_eq!(user_rows(&id, cx).await, before);
    let kinds = kinds_of(&id, cx).await;
    assert!(
        !kinds
            .iter()
            .any(|kind| matches!(kind, EventKind::Failed { .. })),
        "a refused fork writes no Failed row: {kinds:?}"
    );
}

/// An edit from a socket client, and the question it raised. Dropping the sender is the client leaving.
async fn socket_edit(
    id: &ThreadId,
    seq: u64,
    cx: &mut TestAppContext,
) -> (
    async_channel::Sender<()>,
    crate::RuntimeTask<crate::host::database::Result<OpResult>>,
    kg_domain::PendingInteraction,
) {
    let (present, gone) = async_channel::bounded(1);
    let edit = Op::Thread(ThreadOp::EditSent {
        id: id.clone(),
        seq,
        text: "one edited".into(),
    });
    let editing =
        cx.update(|cx| Workspace::dispatch_for(edit, Some(crate::Requester::new(gone)), cx));
    cx.run_until_parked();
    let asked = pending_once(id, cx).await;
    (present, editing, asked)
}

#[gpui::test]
async fn a_refused_edit_reopens_an_agent_that_started_while_the_person_decided(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_restarted"], &[turn(&["hi"], "end_turn")]);
    std::fs::write(agent.path("modes"), "fork\ncursors\nrefuse_fork\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let edit = user_rows(&id, cx).await[0].0;
    stop_and_wait(&id, cx).await;
    let (_present, editing, asked) = socket_edit(&id, edit, cx).await;
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    answer_question(&id, &asked, "approve", cx).await;
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("a refused fork fails the edit")
    };
    assert!(error.contains("nothing changed"), "{error}");
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_socket_edit_asks_the_person_and_a_decline_changes_nothing(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_socket"], &[turn(&["hi"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let edit = user_rows(&id, cx).await[0].0;
    let (_present, editing, asked) = socket_edit(&id, edit, cx).await;
    answer_question(&id, &asked, "decline", cx).await;
    let Err(OpError::Invalid(error)) = editing.await else {
        panic!("a decline fails the edit")
    };
    assert!(error.contains("declined"), "{error}");
    assert!(!agent.path("fork").exists(), "no fork was attempted");
    assert_eq!(users(&kinds_of(&id, cx).await), ["one"], "nothing changed");
    stop(&id, cx).await;
}

#[gpui::test]
async fn replay_that_does_not_line_up_offers_no_fork_points(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_noids"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["second"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
        ],
    );
    std::fs::write(
        agent.path("modes"),
        "fork\ncursors\nfork_no_ids\nrecord_prompt\n",
    )
    .unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    send(&id, "two", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("second"), cx).await;
    let rows = user_rows(&id, cx).await;
    edit_sent(&id, rows[1].0, "two edited", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("edited reply"), cx).await;
    let rows = user_rows(&id, cx).await;
    let Forks::Session { before } = forks_of(&fixture, &id) else {
        panic!("live points still land")
    };
    assert_eq!(
        before,
        std::collections::BTreeSet::from([rows[1].0]),
        "the replay without message ids maps no cursor; only the live message has a point: {before:?}"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_tampered_replay_offers_no_fork_points_to_a_continue(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (agent, id) = send_two(&fixture, cx).await;
    let source = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3"))
        .unwrap()
        .conversation(&id)
        .unwrap()
        .unwrap()
        .to_string();
    let path = agent.path(&format!("histories/{source}.json"));
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let tampered: Vec<Value> = stored
        .as_array()
        .unwrap()
        .iter()
        .map(|message| {
            let mut message = message.clone();
            message["text"] = json!(format!(
                "tampered {}",
                message["message"].as_str().unwrap_or("?")
            ));
            message
        })
        .collect();
    std::fs::write(path, Value::Array(tampered).to_string()).unwrap();
    let record = continued(&id, None, None, cx).await;
    let kinds = kinds_of(&record.id, cx).await;
    assert_eq!(
        users(&kinds),
        ["one", "two"],
        "the copy is the stored log, not the replay"
    );
    assert_eq!(
        forks_of(&fixture, &record.id),
        Forks::Session {
            before: std::collections::BTreeSet::new(),
        },
        "a replay that does not line up maps no cursor"
    );
    stop(&id, cx).await;
    stop(&record.id, cx).await;
}

#[gpui::test]
async fn continue_at_the_end_makes_a_sibling_in_the_same_folder_with_the_copy_and_a_whole_fork(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_src"],
        &[turn(&["first"], "end_turn"), turn(&["second"], "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    send(&id, "two", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("second"), cx).await;
    let source = thread(&id, cx).await;
    let record = expect_thread(continue_op(&id, None, None), cx).await;
    assert_eq!(record.project_id, source.project_id);
    assert_eq!(record.environment_id, source.environment_id);
    assert!(record.parent_thread_id.is_none(), "a sibling, not a child");
    assert!(record.title.ends_with("(continued)"), "{}", record.title);
    wait_for_status(&record.id, ThreadStatus::Active, cx).await;
    let requests = fork_requests(&agent);
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0]["params"].get("cursorId").is_none(),
        "a whole fork names no cursor: {requests:?}"
    );
    assert_eq!(users(&kinds_of(&id, cx).await), ["one", "two"]);
    let kinds = kinds_of(&record.id, cx).await;
    assert_eq!(users(&kinds), ["one", "two"]);
    assert_eq!(
        count(&kinds, |kind| matches!(kind, EventKind::Created)),
        1,
        "a continue writes one Created row: {kinds:?}"
    );
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Notice { text, .. } if text.contains("Continued from")
        )),
        "the copy names its source: {kinds:?}"
    );
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Notice { text, .. } if text.contains("same folder")
        )),
        "{kinds:?}"
    );
    stop(&id, cx).await;
    stop(&record.id, cx).await;
}

#[gpui::test]
async fn continue_after_a_reply_forks_before_the_next_message_and_copies_up_to_it(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_mid"],
        &[turn(&["first"], "end_turn"), turn(&["second"], "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    send(&id, "two", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("second"), cx).await;
    let after = events(&id, cx)
        .await
        .into_iter()
        .find(|event| match &event.kind {
            EventKind::Message {
                role: Role::Agent,
                text,
                ..
            } => text == "first",
            _ => false,
        })
        .map(|event| event.seq)
        .expect("the first reply");
    let record = continued(&id, Some(after), None, cx).await;
    let requests = fork_requests(&agent);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["params"]["cursorId"], json!("c2"));
    let kinds = kinds_of(&record.id, cx).await;
    assert_eq!(users(&kinds), ["one"]);
    assert!(agent_said(&kinds).contains("first"));
    assert!(!agent_said(&kinds).contains("second"));
    stop(&id, cx).await;
    stop(&record.id, cx).await;
}

#[gpui::test]
async fn continue_from_a_rewound_source_copies_only_visible_rows(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_rewound"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["second"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
        ],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    send(&id, "two", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("second"), cx).await;
    let rows = user_rows(&id, cx).await;
    edit_sent(&id, rows[0].0, "one edited", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("edited reply"), cx).await;
    let record = continued(&id, None, None, cx).await;
    assert_eq!(users(&kinds_of(&record.id, cx).await), ["one edited"]);
    stop(&id, cx).await;
    stop(&record.id, cx).await;
}

#[gpui::test]
async fn continue_while_the_reply_runs_is_refused(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_busy"], &[holding()]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_turn(&id, cx).await;
    let Err(OpError::Invalid(error)) = op(
        Op::Thread(ThreadOp::Continue {
            id: id.clone(),
            after: None,
            title: None,
        }),
        cx,
    )
    .await
    else {
        panic!("a continue at the tip waits for the reply")
    };
    assert!(error.contains("wait for the reply"), "{error}");
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_failed_continue_fork_fails_the_thread_and_start_again_forks_again_never_new(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_fail"], &[turn(&["hi"], "end_turn")]);
    std::fs::write(agent.path("modes"), "fork\ncursors\nrefuse_fork\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    std::fs::remove_file(agent.path("new")).ok();
    let record = expect_thread(continue_op(&id, None, Some("Later")), cx).await;
    let kinds = wait_for(&record.id, |kinds| failed(kinds).is_some(), cx).await;
    assert!(
        kinds.iter().any(|kind| matches!(
            kind,
            EventKind::Notice { text, .. } if text.contains("could not continue")
        )),
        "{kinds:?}"
    );
    assert!(record.title_locked, "a named title stays locked");
    assert!(
        !agent.path("new").exists(),
        "a failed fork never opens a new session"
    );
    op(
        Op::Thread(ThreadOp::StartAgain {
            id: record.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    // The thread already failed once, so its kinds cannot say when the retry runs: count the
    // fork attempts instead.
    wait_for_forks(&agent, 2, cx);
    assert!(
        !agent.path("new").exists(),
        "start again forks again instead of a new session"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_restart_reopens_a_pending_continue_as_a_fork(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_restart"],
        &[turn(&["first"], "end_turn"), turn(&["second"], "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    send(&id, "two", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("second"), cx).await;
    std::fs::write(agent.path("modes"), "fork\ncursors\nhold_session\n").unwrap();
    std::fs::remove_file(agent.path("session-now")).ok();
    let record = expect_thread(continue_op(&id, None, None), cx).await;
    wait_for_fork(&agent, cx);
    let fixture = fixture.restart(cx, |_| {}).await;
    assert_eq!(thread(&record.id, cx).await.status, ThreadStatus::Idle);
    std::fs::write(agent.path("session-now"), "").unwrap();
    wake_shown(&record.id, cx).await.unwrap();
    wait_for_status(&record.id, ThreadStatus::Active, cx).await;
    assert!(fork_requests(&agent).len() >= 2, "the restart forks again");
    let kinds = kinds_of(&record.id, cx).await;
    assert_eq!(users(&kinds), ["one", "two"]);
    let conversation = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3"))
        .unwrap()
        .conversation(&record.id)
        .unwrap()
        .unwrap()
        .to_string();
    assert!(conversation.contains("-f"), "{conversation}");
    stop(&id, cx).await;
    stop(&record.id, cx).await;
}

#[gpui::test]
async fn a_moved_thread_can_continue_in_a_new_thread(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_moved"], &[turn(&["first"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;

    let other_dir = fixture.dir.path().join("other-project");
    std::fs::create_dir_all(&other_dir).unwrap();
    let other_project = expect_project(
        Op::Project(kg_domain::ProjectOp::Add { path: other_dir }),
        cx,
    )
    .await;
    let source_env = cx
        .read(|cx| {
            Workspace::global(cx)
                .read(cx)
                .thread(&id)
                .and_then(|t| t.read(cx).record().environment_id.clone())
        })
        .expect("source environment");
    op(
        Op::Thread(ThreadOp::Move {
            id: id.clone(),
            project_id: other_project.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();

    let continued = expect_thread(
        Op::Thread(ThreadOp::Continue {
            id: id.clone(),
            after: None,
            title: None,
        }),
        cx,
    )
    .await;
    assert_eq!(continued.project_id, other_project.id);
    assert_eq!(continued.environment_id, Some(source_env));
    wait_for_status(&continued.id, ThreadStatus::Active, cx).await;
    stop(&id, cx).await;
    stop(&continued.id, cx).await;
}

fn request_edit(
    id: &ThreadId,
    seq: u64,
    text: &str,
    cx: &mut TestAppContext,
) -> (
    async_channel::Sender<()>,
    crate::RuntimeTask<crate::host::database::Result<OpResult>>,
) {
    let (present, gone) = async_channel::bounded(1);
    let edit = Op::Thread(ThreadOp::EditSent {
        id: id.clone(),
        seq,
        text: text.into(),
    });
    let editing =
        cx.update(|cx| Workspace::dispatch_for(edit, Some(crate::Requester::new(gone)), cx));
    cx.run_until_parked();
    (present, editing)
}

async fn stopped_thread_with_one_message(
    fixture: &Fixture,
    agent: &Agent,
    cx: &mut TestAppContext,
) -> (ThreadId, u64) {
    let id = started(fixture, agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    wait_for_points(fixture, &id, cx);
    let edit = user_rows(&id, cx).await[0].0;
    stop_and_wait(&id, cx).await;
    (id, edit)
}

async fn refused_starting_edit(
    second: crate::RuntimeTask<crate::host::database::Result<OpResult>>,
    cx: &mut TestAppContext,
) {
    drive(&second, cx);
    let Err(OpError::Invalid(error)) = second.await else {
        panic!("the second edit is refused while the first starts")
    };
    assert!(error.contains("an edit is already starting"), "{error}");
}

async fn finish_sole_edit(
    id: &ThreadId,
    fixture: &Fixture,
    release: async_channel::Sender<()>,
    first: crate::RuntimeTask<crate::host::database::Result<OpResult>>,
    cx: &mut TestAppContext,
) {
    super::release_refresh(fixture, &release, cx);
    drive(&first, cx);
    first.await.unwrap();
    wait_for(id, |kinds| agent_said(kinds).contains("edited reply"), cx).await;
    let rows = user_rows(id, cx).await;
    assert_eq!(
        rows.iter()
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>(),
        ["one edited"]
    );
}

#[gpui::test]
async fn two_edits_that_both_wait_for_approval_start_only_one(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_two_edit_approval"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
            turn(&["edited again reply"], "end_turn"),
        ],
    );
    let (id, edit) = stopped_thread_with_one_message(&fixture, &agent, cx).await;
    let (release, entered) = super::hold_refresh(&fixture, cx);
    let (_keep_a, first) = request_edit(&id, edit, "one edited", cx);
    let asked_a = pending_once(&id, cx).await;
    let (_keep_b, second) = request_edit(&id, edit, "one edited again", cx);
    let asked_b = super::pending(&id, cx)
        .await
        .into_iter()
        .find(|asked| asked.id != asked_a.id)
        .expect("the second edit's question");
    answer_question(&id, &asked_a, "approve", cx).await;
    entered.recv().await.unwrap();
    let before = thread(&id, cx).await.status;
    answer_question(&id, &asked_b, "approve", cx).await;
    refused_starting_edit(second, cx).await;
    assert_eq!(thread(&id, cx).await.status, before);
    finish_sole_edit(&id, &fixture, release, first, cx).await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn two_edits_without_approval_start_only_one(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_two_edit_plain"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
            turn(&["edited again reply"], "end_turn"),
        ],
    );
    let (id, edit) = stopped_thread_with_one_message(&fixture, &agent, cx).await;
    let (release, entered) = super::hold_refresh(&fixture, cx);
    let first = dispatch_edit_sent(&id, edit, "one edited", cx);
    entered.recv().await.unwrap();
    let before = thread(&id, cx).await.status;
    let second = dispatch_edit_sent(&id, edit, "one edited again", cx);
    refused_starting_edit(second, cx).await;
    assert_eq!(thread(&id, cx).await.status, before);
    finish_sole_edit(&id, &fixture, release, first, cx).await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_failed_edit_frees_the_thread_for_a_later_edit(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_edit_retry"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
        ],
    );
    let (id, edit) = stopped_thread_with_one_message(&fixture, &agent, cx).await;
    std::fs::write(agent.path("modes"), "fork\ncursors\nrefuse_fork\n").unwrap();
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("a refused fork fails the edit")
    };
    assert!(error.contains("could not edit"), "{error}");
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    assert_eq!(
        user_rows(&id, cx)
            .await
            .iter()
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>(),
        ["one"]
    );
    std::fs::write(agent.path("modes"), "fork\ncursors\n").unwrap();
    edit_sent(&id, edit, "one edited", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("edited reply"), cx).await;
    assert_eq!(
        user_rows(&id, cx)
            .await
            .iter()
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>(),
        ["one edited"]
    );
    stop(&id, cx).await;
}

fn wait_for_condition(cx: &mut TestAppContext, what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if ready() {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "{what}");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

async fn stop_edit_with_waiting(
    id: &ThreadId,
    editing: crate::RuntimeTask<crate::host::database::Result<OpResult>>,
    cx: &mut TestAppContext,
) -> String {
    let OpResult::Text(told) = said(id, "later", cx).await else {
        panic!("a send during the edit queues")
    };
    assert!(told.contains("Queued"), "{told}");
    op(Op::Thread(ThreadOp::Stop { id: id.clone() }), cx)
        .await
        .unwrap();
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("stopping the edit fails it")
    };
    assert_eq!(thread(id, cx).await.status, ThreadStatus::Idle);
    error
}

fn wait_step(
    cx: &mut TestAppContext,
    entered: &async_channel::Receiver<()>,
    editing: &crate::RuntimeTask<crate::host::database::Result<OpResult>>,
    what: &str,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if entered.try_recv().is_ok() {
            return;
        }
        assert!(!editing.is_ready(), "the edit settled before {what}");
        assert!(std::time::Instant::now() < deadline, "{what}");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

pub(super) fn hold_step(
    fixture: &Fixture,
    which: crate::workspace::Hold,
    cx: &mut TestAppContext,
) -> (async_channel::Sender<()>, async_channel::Receiver<()>) {
    let (release, held) = async_channel::bounded(1);
    let (reached, entered) = async_channel::bounded(1);
    cx.update(|cx| {
        fixture.workspace.update(cx, |workspace, _| {
            workspace.holds.insert(which, held);
            workspace.hold_reached.insert(which, reached);
        });
    });
    (release, entered)
}

pub(super) fn drop_step(fixture: &Fixture, which: crate::workspace::Hold, cx: &mut TestAppContext) {
    cx.update(|cx| {
        fixture.workspace.update(cx, |workspace, _| {
            workspace.holds.remove(&which);
            workspace.hold_reached.remove(&which);
        });
    });
}

async fn queued_edit_refused_by_fork(
    fixture: &Fixture,
    agent: &Agent,
    cx: &mut TestAppContext,
) -> (ThreadId, String) {
    let id = started(fixture, agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_turn(&id, cx).await;
    let OpResult::Text(told) = said(&id, "later", cx).await else {
        panic!("a send while a reply runs queues")
    };
    assert!(told.contains("Queued"), "{told}");
    wait_for_condition(cx, "the agent never took its turn", || {
        agent.path("turns-taken").exists()
    });
    wait_for_points(fixture, &id, cx);
    std::fs::write(agent.path("modes"), "fork\ncursors\nrefuse_fork\n").unwrap();
    let (release, entered) = hold_step(fixture, crate::workspace::Hold::Start, cx);
    let edit = user_rows(&id, cx).await[0].0;
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    wait_step(cx, &entered, &editing, "the edit start hold");
    release.send(()).await.unwrap();
    wait_step(cx, &entered, &editing, "the old session start hold");
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Starting);
    assert_eq!(waiting(&rows(&id, cx).await), ["later"]);
    drop_step(fixture, crate::workspace::Hold::Start, cx);
    release.send(()).await.unwrap();
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("a refused fork fails the edit")
    };
    (id, error)
}

#[gpui::test]
async fn an_edit_refused_while_a_message_waits_sends_it_once_and_frees_the_thread(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_edit_wait"],
        &[
            holding(),
            turn(&["later reply"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
        ],
    );
    let (id, error) = queued_edit_refused_by_fork(&fixture, &agent, cx).await;
    assert!(error.contains("could not edit"), "{error}");
    wait_for(&id, |kinds| agent_said(kinds).contains("later reply"), cx).await;
    assert_eq!(users(&kinds_of(&id, cx).await), ["one", "later"]);
    assert!(rows(&id, cx).await.is_empty(), "the row goes once");
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Active);
    std::fs::write(agent.path("modes"), "fork\ncursors\n").unwrap();
    let edit = user_rows(&id, cx).await[0].0;
    edit_sent(&id, edit, "one edited", cx).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("edited reply"), cx).await;
    assert_eq!(users(&kinds_of(&id, cx).await), ["one edited"]);
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_project_removal_is_refused_while_an_edit_is_preparing(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_edit_rm"], &[turn(&["first"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    stop(&id, cx).await;
    let (release, entered) = hold_step(&fixture, crate::workspace::Hold::EditTarget, cx);
    let editing = dispatch_edit_sent(&id, 9999, "nope", cx);
    entered.recv().await.unwrap();
    let error = op(
        Op::Project(kg_domain::ProjectOp::Remove {
            id: fixture.project.clone(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        error.to_string().contains("Stop the programs in"),
        "{error}"
    );
    drop_step(&fixture, crate::workspace::Hold::EditTarget, cx);
    release.send(()).await.unwrap();
    drive(&editing, cx);
    let _ = editing.await;
}

#[gpui::test]
async fn a_bad_edit_is_refused_before_it_claims_the_queue(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_bad_seq"], &[turn(&["first"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let (release, entered) = hold_step(&fixture, crate::workspace::Hold::EditTarget, cx);
    let editing = dispatch_edit_sent(&id, 9999, "nope", cx);
    entered.recv().await.unwrap();
    let handle = fixture.workspace.handle();
    assert!(
        !crate::thread::queue::draining(&handle, &id),
        "a bad edit must not hold the queue while it validates its target"
    );
    drop_step(&fixture, crate::workspace::Hold::EditTarget, cx);
    release.send(()).await.unwrap();
    drive(&editing, cx);
    let Err(OpError::NotFound(error)) = editing.await else {
        panic!("a bad seq is refused")
    };
    assert!(error.contains("9999"), "{error}");
    assert!(!crate::thread::queue::draining(&handle, &id));
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_waiting_message_waits_for_a_turn_end_to_be_saved_before_it_is_released(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let turns = vec![
        holding(),
        turn(&["two reply"], "end_turn"),
        turn(&["three reply"], "end_turn"),
    ];
    let agent = Agent::new(&["ses_end_saved"], &turns);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_turn(&id, cx).await;
    let handle = fixture.workspace.handle();
    said(&id, "two", cx).await;
    said(&id, "three", cx).await;
    let (release, entered) = hold_step(&fixture, crate::workspace::Hold::TurnEnd, cx);
    crate::thread::queue::hold_for_edit(&handle, &id).unwrap();
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    entered.recv().await.unwrap();
    crate::thread::release_edit(&handle, &id).await;
    cx.run_until_parked();
    assert_eq!(waiting(&rows(&id, cx).await), ["two", "three"]);
    let kinds = kinds_of(&id, cx).await;
    assert_eq!(users(&kinds), ["one"]);
    assert!(
        !kinds
            .iter()
            .any(|kind| matches!(kind, EventKind::TurnEnded { .. })),
        "the turn end is not saved yet: {kinds:?}"
    );
    drop_step(&fixture, crate::workspace::Hold::TurnEnd, cx);
    release.send(()).await.unwrap();
    wait_for(&id, |kinds| agent_said(kinds).contains("three reply"), cx).await;
    let kinds = kinds_of(&id, cx).await;
    assert_eq!(users(&kinds), ["one", "two", "three"]);
    let ended_at = kinds
        .iter()
        .position(|kind| {
            matches!(
                kind,
                EventKind::TurnEnded {
                    outcome: TurnOutcome::Interrupted,
                    ..
                }
            )
        })
        .expect("the interrupted turn end");
    let second_start = kinds
        .iter()
        .enumerate()
        .filter(|(_, kind)| matches!(kind, EventKind::TurnStarted))
        .nth(1)
        .map(|(at, _)| at)
        .expect("the second turn");
    assert!(
        ended_at < second_start,
        "the turn end is saved before the next message starts: {kinds:?}"
    );
    stop(&id, cx).await;
}

async fn chat_with_a_reply(
    fixture: &Fixture,
    session: &str,
    cx: &mut TestAppContext,
) -> (Agent, ThreadId) {
    let agent = fork_agent(
        &[session],
        &[
            turn(&["first"], "end_turn"),
            turn(&["later reply"], "end_turn"),
        ],
    );
    let id = started(fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    wait_for_points(fixture, &id, cx);
    (agent, id)
}

fn hold_edit(
    fixture: &Fixture,
    which: crate::workspace::Hold,
    id: &ThreadId,
    edit: u64,
    cx: &mut TestAppContext,
) -> (
    crate::RuntimeTask<crate::host::database::Result<OpResult>>,
    async_channel::Sender<()>,
    async_channel::Receiver<()>,
) {
    let (release, entered) = hold_step(fixture, which, cx);
    let editing = dispatch_edit_sent(id, edit, "one edited", cx);
    wait_step(cx, &entered, &editing, "the edit hold");
    (editing, release, entered)
}

async fn stopped_unchanged(
    id: &ThreadId,
    editing: crate::RuntimeTask<crate::host::database::Result<OpResult>>,
    cx: &mut TestAppContext,
) {
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("stopping the edit fails it")
    };
    assert!(error.contains("nothing changed"), "{error}");
    cx.run_until_parked();
    let kinds = kinds_of(id, cx).await;
    assert_eq!(users(&kinds), ["one"]);
    assert_eq!(failed(&kinds), None);
}

fn agent_runs(fixture: &Fixture, id: &ThreadId) -> bool {
    fixture
        .workspace
        .handle()
        .update(|workspace, _| workspace.runs.get(id).is_some_and(|run| run.acp.is_some()))
        .unwrap()
}

#[gpui::test]
async fn stop_while_an_edit_launches_its_agent_keeps_the_agent_stopped(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (_agent, id) = chat_with_a_reply(&fixture, "ses_stop_launch", cx).await;
    let edit = user_rows(&id, cx).await[0].0;
    let (editing, release, _entered) =
        hold_edit(&fixture, crate::workspace::Hold::Start, &id, edit, cx);
    stop(&id, cx).await;
    release.send(()).await.unwrap();
    stopped_unchanged(&id, editing, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    assert!(!agent_runs(&fixture, &id), "an agent runs after Stop");
}

#[gpui::test]
async fn an_edit_launch_that_fails_after_stop_leaves_the_thread_stopped(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (agent, id) = chat_with_a_reply(&fixture, "ses_stop_gone", cx).await;
    let edit = user_rows(&id, cx).await[0].0;
    let (editing, release, _entered) =
        hold_edit(&fixture, crate::workspace::Hold::Start, &id, edit, cx);
    stop(&id, cx).await;
    drop_step(&fixture, crate::workspace::Hold::Start, cx);
    std::fs::rename(&agent.program, agent.program.with_extension("gone")).unwrap();
    release.send(()).await.unwrap();
    stopped_unchanged(&id, editing, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
}

#[gpui::test]
async fn a_stopped_edit_does_not_replace_the_agent_started_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (_agent, id) = chat_with_a_reply(&fixture, "ses_stop_again", cx).await;
    let edit = user_rows(&id, cx).await[0].0;
    let (editing, release, _entered) =
        hold_edit(&fixture, crate::workspace::Hold::Start, &id, edit, cx);
    stop(&id, cx).await;
    drop_step(&fixture, crate::workspace::Hold::Start, cx);
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    release.send(()).await.unwrap();
    stopped_unchanged(&id, editing, cx).await;
    assert!(agent_runs(&fixture, &id), "the agent started again is gone");
    stop(&id, cx).await;
}

#[gpui::test]
async fn stop_while_a_claimed_edit_reads_its_message_ends_the_edit(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (_agent, id) = chat_with_a_reply(&fixture, "ses_stop_read", cx).await;
    let edit = user_rows(&id, cx).await[0].0;
    let (editing, release, entered) =
        hold_edit(&fixture, crate::workspace::Hold::EditTarget, &id, edit, cx);
    release.send(()).await.unwrap();
    wait_step(cx, &entered, &editing, "the read under the claim");
    stop(&id, cx).await;
    drop_step(&fixture, crate::workspace::Hold::EditTarget, cx);
    release.send(()).await.unwrap();
    stopped_unchanged(&id, editing, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
}

async fn sending_a_waiting_message(
    fixture: &Fixture,
    cx: &mut TestAppContext,
) -> (Agent, ThreadId, async_channel::Sender<()>) {
    let agent = Agent::new(
        &["ses_stop_sending"],
        &[holding(), turn(&["two reply"], "end_turn")],
    );
    let id = started(fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    said(&id, "two", cx).await;
    let (release, entered) = hold_step(fixture, crate::workspace::Hold::Queue, cx);
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    entered.recv().await.unwrap();
    (agent, id, release)
}

#[gpui::test]
async fn acp_prompt_is_saved_before_the_agent_is_asked(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_prompt_order"], &[holding()]);
    let id = started(&fixture, &agent, cx).await;
    let (release, entered) = hold_step(&fixture, crate::workspace::Hold::EventSaved, cx);
    let sending = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Input {
                id: id.clone(),
                terminal: None,
                attachments: Vec::new(),
                text: "save me first".into(),
            }),
            cx,
        )
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if entered.try_recv().is_ok() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the prompt never reached its save hold"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    let stored = store
        .events(&id, kg_store::SeqRange::ALL, None, Order::Asc, None)
        .unwrap();
    assert!(
        stored.iter().any(|event| matches!(
            &event.kind,
            EventKind::Message { role: Role::User, text, .. } if text == "save me first"
        )),
        "the user message is persisted before the RPC goes: {stored:?}"
    );
    assert!(
        stored
            .iter()
            .any(|event| matches!(event.kind, EventKind::TurnStarted)),
        "turn.started is persisted before the RPC goes: {stored:?}"
    );
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(
        !agent.path("prompt").exists(),
        "the agent was asked before the prompt was saved"
    );
    drop_step(&fixture, crate::workspace::Hold::EventSaved, cx);
    release.try_send(()).ok();
    drive(&sending, cx);
    sending.await.unwrap();
    wait_for_condition(cx, "the agent never received the prompt", || {
        agent.path("prompt").exists()
    });
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_draining_prompt_holds_its_send_claim_until_the_turn_opens(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_send_claim"],
        &[holding(), turn(&["two reply"], "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    said(&id, "two", cx).await;
    let (release, entered) = hold_step(&fixture, crate::workspace::Hold::Prompt, cx);
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if entered.try_recv().is_ok() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the draining prompt never reached its hold"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(20));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let handle = fixture.workspace.handle();
    assert!(
        !handle
            .read_thread(&id, |thread| thread.turn.open())
            .unwrap(),
        "the prompt is held before opening its turn"
    );
    assert!(
        crate::thread::queue::draining(&handle, &id),
        "the drain keeps its sending claim until the turn opens"
    );
    drop_step(&fixture, crate::workspace::Hold::Prompt, cx);
    release.try_send(()).ok();
    wait_for_users(&id, &["one", "two"], cx).await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn stop_flushes_buffered_thought_chunks(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_flush_chunks"],
        &[json!({
            "updates": [
                {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "one "}},
                {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "two "}},
            ],
            "hold": true,
        })],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "go", cx).await;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
        let logged = store
            .events(&id, kg_store::SeqRange::ALL, None, Order::Asc, None)
            .unwrap();
        if logged.iter().any(|event| {
            matches!(
                &event.kind,
                EventKind::Thought { text, .. } if text.contains("one ")
            )
        }) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the first thought chunk never reached the log"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(1));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    for _ in 0..10 {
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(1));
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    stop(&id, cx).await;
    let thoughts: String = kinds_of(&id, cx)
        .await
        .into_iter()
        .filter_map(|kind| match kind {
            EventKind::Thought { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    assert!(
        thoughts.contains("two "),
        "Stop flushed the buffered thought chunk: {thoughts:?}"
    );
}

#[gpui::test]
async fn stop_while_a_waiting_message_is_sent_puts_it_back(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (_agent, id, release) = sending_a_waiting_message(&fixture, cx).await;
    stop(&id, cx).await;
    drop_step(&fixture, crate::workspace::Hold::Queue, cx);
    drop(release);
    cx.run_until_parked();
    assert_eq!(waiting(&rows(&id, cx).await), ["two"]);
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert_eq!(store.queued_messages().unwrap().len(), 1, "the row is kept");
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for(&id, |kinds| agent_said(kinds).contains("two reply"), cx).await;
    assert_eq!(users(&kinds_of(&id, cx).await), ["one", "two"]);
    stop(&id, cx).await;
}

#[gpui::test(iterations = 30)]
async fn stop_as_a_waiting_message_goes_out_never_loses_it(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (_agent, id, release) = sending_a_waiting_message(&fixture, cx).await;
    release.send(()).await.unwrap();
    stop(&id, cx).await;
    cx.run_until_parked();
    let waits = waiting(&rows(&id, cx).await).len();
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    assert_eq!(store.queued_messages().unwrap().len(), waits);
    let shown = users(&kinds_of(&id, cx).await).len() - 1;
    assert_eq!(waits + shown, 1, "waiting {waits}, in the chat {shown}");
}

#[gpui::test]
async fn stop_while_a_failed_edit_restarts_the_old_agent_keeps_it_stopped(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (agent, id) = chat_with_a_reply(&fixture, "ses_stop_restore", cx).await;
    std::fs::write(agent.path("modes"), "fork\ncursors\nrefuse_fork\n").unwrap();
    let edit = user_rows(&id, cx).await[0].0;
    let (editing, release, _entered) =
        hold_edit(&fixture, crate::workspace::Hold::Restart, &id, edit, cx);
    stop(&id, cx).await;
    release.send(()).await.unwrap();
    drive(&editing, cx);
    assert!(editing.await.is_err());
    cx.run_until_parked();
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    assert!(!agent_runs(&fixture, &id), "an agent runs after Stop");
}

#[gpui::test]
async fn stop_as_the_rewind_is_saved_says_the_chat_rewound(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (_agent, id) = chat_with_a_reply(&fixture, "ses_stop_rewind", cx).await;
    let edit = user_rows(&id, cx).await[0].0;
    let (editing, release, _entered) =
        hold_edit(&fixture, crate::workspace::Hold::Rewind, &id, edit, cx);
    let handle = fixture.workspace.handle();
    let before = handle.update(|w, _| w.run_mut(&id).stops).unwrap();
    let stop = Op::Thread(ThreadOp::Stop { id: id.clone() });
    let stopping = cx.update(|cx| Workspace::dispatch(stop, cx));
    while handle.update(|w, _| w.run_mut(&id).stops).unwrap() == before {
        cx.executor().tick();
    }
    release.send(()).await.unwrap();
    stopping.await.unwrap();
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("stopping the edit fails it")
    };
    cx.run_until_parked();
    let rewound = users(&kinds_of(&id, cx).await).is_empty();
    assert_eq!(error.contains("rewound"), rewound, "{error}");
}

#[gpui::test]
async fn a_drain_of_an_empty_queue_keeps_an_edits_claim(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let handle = fixture.workspace.handle();
    let id = ThreadId("thr_claim".into());
    let done = std::sync::atomic::AtomicBool::new(false);
    let both = std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut poll = std::task::Context::from_waker(std::task::Waker::noop());
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                let drain = std::pin::pin!(crate::thread::queue::drain(&handle, &id));
                assert!(drain.poll(&mut poll).is_ready());
            }
        });
        let both = (0..100_000)
            .filter(|_| {
                crate::thread::queue::hold_for_edit(&handle, &id).unwrap();
                let second = crate::thread::queue::hold_for_edit(&handle, &id).is_ok();
                crate::thread::queue::release(&handle, &id);
                second
            })
            .count();
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        both
    });
    assert_eq!(both, 0, "two edits held the thread at once");
}

#[gpui::test]
async fn stop_during_an_edit_before_the_rewind_keeps_the_agent_stopped(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (agent, id) = chat_with_a_reply(&fixture, "ses_stop_before", cx).await;
    std::fs::write(agent.path("modes"), "hang_init\n").unwrap();
    std::fs::remove_file(agent.path("pid")).ok();
    let handle = fixture.workspace.handle();
    let edit = user_rows(&id, cx).await[0].0;
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    wait_for_condition(cx, "the edit never started a new agent", || {
        std::fs::read_to_string(agent.path("pid"))
            .is_ok_and(|text| text.trim().parse::<u32>().is_ok())
            && handle
                .update(|workspace, _| workspace.runs.get(&id).is_some_and(|run| run.acp.is_some()))
                .unwrap_or(false)
    });
    let error = stop_edit_with_waiting(&id, editing, cx).await;
    assert!(error.contains("nothing changed"), "{error}");
    assert!(!error.contains("rewound"), "{error}");
    cx.run_until_parked();
    assert_eq!(waiting(&rows(&id, cx).await), ["later"]);
    let kinds = kinds_of(&id, cx).await;
    assert_eq!(users(&kinds), ["one"]);
    assert_eq!(
        count(&kinds, |kind| matches!(kind, EventKind::TurnStarted)),
        1
    );
}

#[gpui::test]
async fn stop_during_an_edit_after_the_rewind_says_it_rewound_and_keeps_the_agent_stopped(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let (_agent, id) = chat_with_a_reply(&fixture, "ses_stop_after", cx).await;
    let (release, entered) = super::hold_refresh(&fixture, cx);
    let edit = user_rows(&id, cx).await[0].0;
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    entered.recv().await.unwrap();
    let error = stop_edit_with_waiting(&id, editing, cx).await;
    assert!(error.contains("rewound"), "{error}");
    assert!(!error.contains("nothing changed"), "{error}");
    cx.run_until_parked();
    assert_eq!(waiting(&rows(&id, cx).await), ["later"]);
    let kinds = kinds_of(&id, cx).await;
    assert!(
        users(&kinds) == Vec::<String>::new(),
        "the rewound message is gone and later waits: {kinds:?}"
    );
    super::release_refresh(&fixture, &release, cx);
    cx.run_until_parked();
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_failed_edit_during_the_old_session_start_keeps_new_messages_queued(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_edit_old_start"],
        &[holding(), turn(&["two reply"], "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_turn(&id, cx).await;
    wait_for_condition(cx, "the agent never took its turn", || {
        agent.path("turns-taken").exists()
    });
    wait_for_points(&fixture, &id, cx);
    let OpResult::Text(told) = said(&id, "two", cx).await else {
        panic!("a send while a reply runs queues")
    };
    assert!(told.contains("Queued"), "{told}");
    std::fs::write(agent.path("modes"), "fork\ncursors\nrefuse_fork\n").unwrap();
    let (release, entered) = hold_step(&fixture, crate::workspace::Hold::Start, cx);
    let edit = user_rows(&id, cx).await[0].0;
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    wait_step(cx, &entered, &editing, "the edit start hold");
    release.send(()).await.unwrap();
    wait_step(cx, &entered, &editing, "the old session start hold");
    std::fs::write(agent.path("modes"), "hang_init\n").unwrap();
    drop_step(&fixture, crate::workspace::Hold::Start, cx);
    release.send(()).await.unwrap();
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("a refused fork fails the edit")
    };
    assert!(error.contains("could not edit"), "{error}");
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Starting);
    let OpResult::Text(told) = said(&id, "three", cx).await else {
        panic!("a send while the old session starts waits behind the queue")
    };
    assert!(told.contains("Queued"), "{told}");
    assert_eq!(waiting(&rows(&id, cx).await), ["two", "three"]);
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_failure_after_the_rewind_is_reported_as_after_the_rewind(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_rewind_fail"], &[turn(&["first"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    wait_for_points(&fixture, &id, cx);
    let edit = user_rows(&id, cx).await[0].0;
    let db = fixture.dir.path().join("kagan.sqlite3");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER fail_started BEFORE INSERT ON events
             WHEN json_extract(NEW.kind, '$.type') = 'started'
             BEGIN SELECT RAISE(ABORT, 'injected start failure'); END;",
        )
        .unwrap();
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("a failed start after the rewind fails the edit")
    };
    assert!(error.contains("rewound"), "{error}");
    assert!(error.contains("could not be sent"), "{error}");
    assert!(!error.contains("nothing changed"), "{error}");
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch("DROP TRIGGER fail_started")
        .unwrap();
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_reply_that_ends_while_an_edit_holds_keeps_the_message_until_the_claim_lets_go(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_edit_held_queue"],
        &[
            holding(),
            turn(&["two reply"], "end_turn"),
            turn(&["three reply"], "end_turn"),
        ],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_turn(&id, cx).await;
    said(&id, "two", cx).await;
    said(&id, "three", cx).await;
    let handle = fixture.workspace.handle();
    crate::thread::queue::hold_for_edit(&handle, &id).unwrap();
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Interrupted), cx).await;
    cx.run_until_parked();
    assert_eq!(
        waiting(&rows(&id, cx).await),
        ["two", "three"],
        "a reply ending while an edit holds sends nothing"
    );
    assert_eq!(users(&kinds_of(&id, cx).await), ["one"]);
    crate::thread::release_edit(&handle, &id).await;
    wait_for(&id, |kinds| agent_said(kinds).contains("three reply"), cx).await;
    assert_eq!(users(&kinds_of(&id, cx).await), ["one", "two", "three"]);
    assert!(rows(&id, cx).await.is_empty(), "each row sends once");
    stop(&id, cx).await;
}

#[gpui::test]
async fn a_reply_that_ends_while_an_edit_holds_does_not_let_a_second_edit_start(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_edit_held_second"],
        &[holding(), turn(&["edited reply"], "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_turn(&id, cx).await;
    wait_for_points(&fixture, &id, cx);
    let edit = user_rows(&id, cx).await[0].0;
    let handle = fixture.workspace.handle();
    crate::thread::queue::hold_for_edit(&handle, &id).unwrap();
    let before = thread(&id, cx).await.status;
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Interrupted), cx).await;
    cx.run_until_parked();
    let second = dispatch_edit_sent(&id, edit, "one edited again", cx);
    drive(&second, cx);
    let Err(OpError::Invalid(error)) = second.await else {
        panic!("the reply ending between the hold and the stop refuses the second edit")
    };
    assert!(error.contains("an edit is already starting"), "{error}");
    assert_eq!(thread(&id, cx).await.status, before);
    crate::thread::release_edit(&handle, &id).await;
    stop(&id, cx).await;
}

#[gpui::test]
async fn waiting_messages_send_in_order_and_once_after_a_failed_edit_past_the_rewind(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_after_rewind", "ses_after_rewind_edit"],
        &[
            holding(),
            turn(&["two reply"], "end_turn"),
            turn(&["three reply"], "end_turn"),
        ],
    );
    write_initialize(&agent, &json!({ "promptCapabilities": {"image": true} }));
    let id = started(&fixture, &agent, cx).await;
    op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            terminal: None,
            text: "one".into(),
            attachments: vec![image_attachment()],
        }),
        cx,
    )
    .await
    .unwrap();
    wait_for_turn(&id, cx).await;
    said(&id, "two", cx).await;
    said(&id, "three", cx).await;
    wait_for_condition(cx, "the agent never took its turn", || {
        agent.path("turns-taken").exists()
    });
    stop_and_wait(&id, cx).await;
    let edit = user_rows(&id, cx).await[0].0;
    write_initialize(&agent, &json!({}));
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("the image is refused after the rewind")
    };
    assert!(error.contains("rewound"), "{error}");
    wait_for(&id, |kinds| agent_said(kinds).contains("three reply"), cx).await;
    let kinds = kinds_of(&id, cx).await;
    assert_eq!(users(&kinds), ["two", "three"]);
    assert!(
        rows(&id, cx).await.is_empty(),
        "each waiting row sends once"
    );
    stop(&id, cx).await;
}

#[gpui::test]
async fn steer_on_a_stopped_thread_after_a_refused_edit_says_the_agent_is_not_running(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(
        &["ses_steer_stopped"],
        &[holding(), turn(&["b"], "end_turn")],
    );
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for_turn(&id, cx).await;
    said(&id, "two", cx).await;
    wait_for_points(&fixture, &id, cx);
    stop_and_wait(&id, cx).await;
    std::fs::write(agent.path("modes"), "fork\ncursors\nrefuse_fork\n").unwrap();
    let edit = user_rows(&id, cx).await[0].0;
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("a refused fork fails the edit")
    };
    assert!(error.contains("could not edit"), "{error}");
    let row = rows(&id, cx).await[0].id;
    let request = Op::Thread(ThreadOp::Steer {
        id: id.clone(),
        text: None,
        message: Some(row),
        attachments: Vec::new(),
    });
    let refused = op(request, cx).await.unwrap_err();
    assert!(refused.to_string().contains("not running"), "{refused}");
    assert_eq!(waiting(&rows(&id, cx).await), ["two"]);
}

#[gpui::test]
async fn a_failed_edit_holds_the_thread_until_the_old_session_starts_again(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_abandon_claim"], &[turn(&["hi"], "end_turn")]);
    std::fs::write(agent.path("modes"), "fork\ncursors\nrefuse_fork\n").unwrap();
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    let edit = user_rows(&id, cx).await[0].0;
    let (release, held) = async_channel::bounded(2);
    let (reached, entered) = async_channel::bounded(2);
    cx.update(|cx| {
        fixture.workspace.update(cx, |workspace, _| {
            workspace.holds.insert(crate::workspace::Hold::Start, held);
            workspace
                .hold_reached
                .insert(crate::workspace::Hold::Start, reached);
        });
    });
    let editing = dispatch_edit_sent(&id, edit, "one edited", cx);
    entered.recv().await.unwrap();
    release.send(()).await.unwrap();
    entered.recv().await.unwrap();
    let second = dispatch_edit_sent(&id, edit, "one edited again", cx);
    drive(&second, cx);
    let Err(OpError::Invalid(error)) = second.await else {
        panic!("the claim is held while the old session starts again")
    };
    assert!(error.contains("an edit is already starting"), "{error}");
    release.send(()).await.unwrap();
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("a refused fork fails the edit")
    };
    assert!(error.contains("could not edit"), "{error}");
    cx.update(|cx| {
        fixture.workspace.update(cx, |workspace, _| {
            workspace.holds.remove(&crate::workspace::Hold::Start);
            workspace
                .hold_reached
                .remove(&crate::workspace::Hold::Start);
        });
    });
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    stop(&id, cx).await;
}
