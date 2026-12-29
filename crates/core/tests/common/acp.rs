use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};

use super::kg_core::Workspace;
use super::kg_core::test_support::TestAppContext;
use kg_domain::*;
use serde_json::{Value, json};

use super::FAKE_AGENT_TEST;
use super::acp_shared::{drive, events, wait_for};
use super::common::{Fixture, Result, expect_thread, op, wait_for_status};

pub(crate) fn turn(chunks: &[&str], stop: &str) -> Value {
    json!({ "chunks": chunks, "stopReason": stop })
}

pub(crate) fn holding() -> Value {
    json!({ "chunks": [], "hold": true })
}

pub(crate) struct Agent {
    pub(crate) dir: tempfile::TempDir,
    pub(crate) program: PathBuf,
}

impl Agent {
    pub(crate) fn new(sessions: &[&str], turns: &[Value]) -> Self {
        Self::named("opencode", sessions, turns, None)
    }

    pub(crate) fn named(
        agent: &str,
        sessions: &[&str],
        turns: &[Value],
        refuse: Option<Value>,
    ) -> Self {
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
                    "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}/args'\nexec '{}' -q --exact {FAKE_AGENT_TEST} --nocapture\n",
                    dir.path().display(),
                    program.display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(&npx, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self { dir, program }
    }

    pub(crate) fn program(&self) -> String {
        format!(
            "\"{}\" -q --exact {FAKE_AGENT_TEST} --nocapture",
            self.program.display()
        )
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    // What the agent answers `session/new` or `session/load` with, besides the session id.
    pub(crate) fn answering(&self, which: &str, answer: &Value) {
        std::fs::write(
            self.path(&format!("answer-{which}.json")),
            answer.to_string(),
        )
        .unwrap();
    }
}

pub(crate) async fn started(fixture: &Fixture, agent: &Agent, cx: &mut TestAppContext) -> ThreadId {
    let started = expect_thread(fixture.run_acp(&agent.program()), cx).await;
    wait_for_status(&started.id, ThreadStatus::Active, cx).await;
    started.id
}

pub(crate) fn count(kinds: &[EventKind], want: impl Fn(&EventKind) -> bool) -> usize {
    kinds.iter().filter(|kind| want(kind)).count()
}

pub(crate) fn failed(kinds: &[EventKind]) -> Option<String> {
    kinds.iter().find_map(|kind| match kind {
        EventKind::Failed { error } => error.clone(),
        _ => None,
    })
}

pub(crate) fn kagan_said(kinds: &[EventKind]) -> Vec<String> {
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

pub(crate) async fn under(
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

pub(crate) async fn send(id: &ThreadId, text: &str, cx: &mut TestAppContext) {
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

// What `kg thread send` sends, which is the op a person or an agent reaches for.
pub(crate) async fn said(id: &ThreadId, text: &str, cx: &mut TestAppContext) -> OpResult {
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

pub(crate) async fn rows(id: &ThreadId, cx: &mut TestAppContext) -> Vec<QueuedMessage> {
    let OpResult::Queued(rows) = op(Op::Thread(ThreadOp::Queue { id: id.clone() }), cx)
        .await
        .unwrap()
    else {
        panic!("queue")
    };
    rows
}

pub(crate) fn waiting(rows: &[QueuedMessage]) -> Vec<String> {
    rows.iter().map(|row| row.text.clone()).collect()
}

pub(crate) fn users(kinds: &[EventKind]) -> Vec<String> {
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

pub(crate) async fn wait_for_users(
    id: &ThreadId,
    want: &[&str],
    cx: &mut TestAppContext,
) -> Vec<EventKind> {
    let want: Vec<String> = want.iter().map(|text| (*text).to_owned()).collect();
    wait_for(id, |kinds| users(kinds) == want, cx).await
}

pub(crate) fn reply(id: &Value, result: &Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub(crate) fn update(session: &str, kind: &str, text: &str, message_id: Option<&str>) -> Value {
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

pub(crate) fn permission_request(session: &str, permission: &Value) -> Value {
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

pub(crate) const PERMISSION_ID: i64 = 7;

pub(crate) fn sleep_child(dir: &Path) {
    let child = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    std::fs::write(dir.join("sleep.pid"), child.id().to_string()).unwrap();
    // The agent's own process tree ends the child; the test never waits for it.
    std::mem::forget(child);
}

pub(crate) fn cancel(dir: &Path, out: &mut std::io::Stdout, open: &mut Option<(Value, Value)>) {
    std::fs::write(dir.join("cancelled"), "").unwrap();
    if let Some((id, _record)) = open.take() {
        write(out, &reply(&id, &json!({ "stopReason": "cancelled" })));
    }
}

pub(crate) fn ends(record: &Value) -> bool {
    for line in record["stderr"].as_array().cloned().unwrap_or_default() {
        super::kg_core::log::error(format_args!("{}", line.as_str().unwrap_or_default()));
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

pub(crate) fn turn_chunks(out: &mut std::io::Stdout, session: &str, record: &Value, dir: &Path) {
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

pub(crate) struct After {
    pub(crate) hold: Option<(Value, Value)>,
    pub(crate) quit: bool,
}

// Turns are global across the agent's processes: a later process replays the same turns file
// from the start, so a counter hands each prompt the next turn in order. Prompts never overlap a
// restart, so no lock guards it.
pub(crate) fn take_turn(dir: &Path) -> Value {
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

pub(crate) fn prompted(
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
        close_stdin_then_print();
    }
    After {
        hold: hold.then(|| (id.clone(), record.clone())),
        quit: record["quit"].as_bool() == Some(true) || ends(&record),
    }
}

// Closes the read end kagan writes to, then prints two lines of its own. Kagan cannot answer
// either one: the agent's stdin is gone.
#[cfg(unix)]
pub(crate) fn close_stdin_then_print() {
    use std::os::unix::process::CommandExt as _;

    let script = "exec 0<&-; printf '%s\\n' 'noise one'; sleep 0.3; printf '%s\\n' 'noise two'";
    let error = std::process::Command::new("/bin/sh")
        .args(["-c", script])
        .exec();
    super::kg_core::log::error(format_args!(
        "could not close the fake agent's stdin: {error}"
    ));
    std::process::exit(1);
}

#[cfg(not(unix))]
pub(crate) fn close_stdin_then_print() {}

pub(crate) fn capabilities(dir: &Path) -> Value {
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
pub(crate) fn live(dir: &Path, name: &str) -> bool {
    std::fs::read_to_string(dir.join("modes"))
        .unwrap_or_default()
        .lines()
        .any(|line| line == name)
}

// The session's own person's messages, kept across processes so a later process forks or replays
// them: each entry names its message, its cursor, and its text.
pub(crate) fn history(dir: &Path, session: &str) -> Vec<Value> {
    serde_json::from_str(
        &std::fs::read_to_string(dir.join("histories").join(format!("{session}.json")))
            .unwrap_or_default(),
    )
    .unwrap_or_default()
}

pub(crate) fn save_history(dir: &Path, session: &str, messages: &[Value]) {
    let _ = std::fs::create_dir_all(dir.join("histories"));
    let _ = std::fs::write(
        dir.join("histories").join(format!("{session}.json")),
        Value::Array(messages.to_vec()).to_string(),
    );
}

pub(crate) fn prompt_text(request: &str) -> String {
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
pub(crate) fn record_prompt(dir: &Path, out: &mut std::io::Stdout, session: &str, request: &str) {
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
pub(crate) fn forked(
    dir: &Path,
    out: &mut std::io::Stdout,
    id: &Value,
    line: &str,
) -> Option<String> {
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
            .filter_map(std::result::Result::ok)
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

pub(crate) fn cursor_message(cursor: &str) -> String {
    cursor.replacen('c', "u", 1)
}

pub(crate) fn loaded(
    dir: &Path,
    out: &mut std::io::Stdout,
    id: &Value,
    line: &str,
) -> Option<String> {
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

pub(crate) fn replay_updates(dir: &Path) -> Vec<Value> {
    std::fs::read_to_string(dir.join("replay.ndjson"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect()
}

// A second catalog after the session starts, so a test can prove a run waits for one.
pub(crate) fn late_catalog(dir: &Path, session: &str, out: &mut std::io::Stdout) {
    let Ok(text) = std::fs::read_to_string(dir.join("late-options.json")) else {
        return;
    };
    let Ok(update) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    std::thread::sleep(std::time::Duration::from_millis(150));
    write(out, &notice(session, &update));
}

pub(crate) fn notice(session: &str, update: &Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {"sessionId": session, "update": update},
    })
}

pub(crate) fn permission_step(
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

pub(crate) fn new_session(dir: &Path, out: &mut std::io::Stdout, id: &Value) -> Option<String> {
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
pub(crate) fn set_reply(method: &str) -> Value {
    if method == "session/set_config_option" {
        json!({ "configOptions": [] })
    } else {
        json!({})
    }
}

// One call kagan sent to change a mode or an option, kept for the test to read.
pub(crate) fn set_call(dir: &Path, method: &str, line: &str) {
    let name = method.trim_start_matches("session/set_").replace('_', "-");
    let _ = std::fs::write(dir.join(format!("set-{name}")), line);
}

// The answer's own body when the test wrote one, with the session id it just handed out.
pub(crate) fn answered(dir: &Path, which: &str, session: &str) -> Value {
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

pub(crate) fn take_session(dir: &Path) -> String {
    let text = std::fs::read_to_string(dir.join("sessions")).unwrap_or_default();
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default().to_owned();
    let rest: Vec<&str> = lines.collect();
    std::fs::write(dir.join("sessions"), rest.join("\n") + "\n").unwrap();
    first
}

pub(crate) fn write(out: &mut std::io::Stdout, message: &Value) {
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

// A forking agent: every prompt lands in the session's history with the cursor before it, so a
// later process forks or replays the same messages.
pub(crate) fn fork_agent(sessions: &[&str], turns: &[Value]) -> Agent {
    let agent = Agent::new(sessions, turns);
    std::fs::write(agent.path("modes"), "fork\ncursors\n").unwrap();
    agent
}

pub(crate) async fn user_rows(id: &ThreadId, cx: &mut TestAppContext) -> Vec<(u64, String)> {
    let mut rows = Vec::new();
    for event in events(id, cx).await {
        if let EventKind::Message {
            role: Role::User,
            text,
            ..
        } = event.kind
        {
            rows.push((event.seq, text));
        }
    }
    rows
}

pub(crate) fn forks_of(fixture: &Fixture, id: &ThreadId) -> Forks {
    kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3"))
        .unwrap()
        .forks_all()
        .unwrap()
        .remove(id)
        .unwrap_or(Forks::None)
}

pub(crate) fn wait_for_points(fixture: &Fixture, id: &ThreadId, cx: &mut TestAppContext) {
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

pub(crate) fn write_initialize(agent: &Agent, capabilities: &Value) {
    std::fs::write(agent.path("initialize.json"), capabilities.to_string()).unwrap();
}

pub(crate) async fn pending_once(id: &ThreadId, cx: &mut TestAppContext) -> PendingInteraction {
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

pub(crate) async fn answer_question(
    id: &ThreadId,
    open: &PendingInteraction,
    option: &str,
    cx: &mut TestAppContext,
) {
    cx.update(|cx| Workspace::answer(id, open.id.clone(), option.into(), cx))
        .await
        .unwrap();
}

pub(crate) fn image_attachment() -> Attachment {
    Attachment::Image {
        name: "shot.png".into(),
        mime_type: "image/png".into(),
        data: "AA==".into(),
        uri: None,
        size: 1,
    }
}

pub(crate) async fn wait_for_first_turn(id: &ThreadId, cx: &mut TestAppContext) -> Vec<EventKind> {
    wait_for(
        id,
        |kinds| count(kinds, |kind| matches!(kind, EventKind::TurnStarted)) == 1,
        cx,
    )
    .await
}

pub(crate) async fn wait_for_turn(id: &ThreadId, cx: &mut TestAppContext) -> Vec<EventKind> {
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

pub(crate) fn dispatch_edit_sent(
    id: &ThreadId,
    seq: u64,
    text: &str,
    cx: &mut TestAppContext,
) -> super::kg_core::RuntimeTask<Result<OpResult>> {
    let id = id.clone();
    let text = text.to_owned();
    cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::EditSent { id, seq, text }), cx))
}

pub(crate) async fn edit_sent(id: &ThreadId, seq: u64, text: &str, cx: &mut TestAppContext) {
    let editing = dispatch_edit_sent(id, seq, text, cx);
    drive(&editing, cx);
    editing.await.unwrap();
}

pub(crate) fn run_fake_agent() {
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let Some(dir) = program.parent().map(Path::to_path_buf) else {
        return;
    };
    if !dir.join("turns.ndjson").is_file() {
        return;
    }
    std::fs::write(dir.join("pid"), std::process::id().to_string()).unwrap();
    let mut open: Option<(Value, Value)> = None;
    let mut session = String::new();
    let mut out = std::io::stdout();
    let stdin = std::io::stdin();
    let stdin = stdin.lock();
    let mut lines = stdin.lines().map_while(std::result::Result::ok);
    while let Some(line) = lines.next() {
        super::kg_core::log::error(format_args!(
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
                    super::kg_core::log::error(format_args!("the agent cannot start"));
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

pub(crate) async fn steer_text(id: &ThreadId, text: &str, cx: &mut TestAppContext) -> OpResult {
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

pub(crate) fn model_choice(current: &str) -> Value {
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

pub(crate) fn seconds(cx: &mut TestAppContext, count: u64) {
    for _ in 0..count * 20 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
