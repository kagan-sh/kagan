use std::collections::BTreeSet;
use std::time::Duration;

use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::kg_test;
use kg_domain::*;

use crate::Workspace;
use crate::host::database::Result;
use crate::thread::resting::resume_threads;

use super::acp::{
    Agent, holding, rows, said, send, started as started_chat, steer_text, turn, users,
};
use super::{
    Fixture, answer_approve, archive, dispatch_delete, dispatch_send, drive, events, finish_quit,
    first_approval, kinds_of, op, pid_of, program, script, sent_text, started, stop, stop_and_wait,
    thread, wait_for, wait_for_status, wake_shown,
};

fn left_to_resume(fixture: &Fixture) -> BTreeSet<ThreadId> {
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    resume_threads(&store).unwrap()
}

fn started_count(kinds: &[EventKind]) -> usize {
    kinds
        .iter()
        .filter(|kind| **kind == EventKind::Started)
        .count()
}

fn edit_sent(
    id: &ThreadId,
    edit: u64,
    cx: &mut TestAppContext,
) -> crate::RuntimeTask<Result<OpResult>> {
    let id = id.clone();
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::EditSent {
                id,
                seq: edit,
                text: "one edited".into(),
            }),
            cx,
        )
    })
}

fn reader(dir: &std::path::Path, name: &str, out: &std::path::Path) -> String {
    script(
        dir,
        name,
        &format!(
            "printf ready\\n\nwhile IFS= read -r line; do printf '%s\\n' \"$line\" >> '{}'; done",
            out.display()
        ),
    )
}

async fn wait_for_file(path: &std::path::Path, want: &str, cx: &mut TestAppContext) -> String {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        let text = std::fs::read_to_string(path).unwrap_or_default();
        if text.contains(want) {
            return text;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{} never held {want:?}: {text:?}",
            path.display()
        );
        let pause = cx.executor().timer(Duration::from_millis(10));
        pause.await;
    }
}

async fn crash_restart(fixture: Fixture, cx: &mut TestAppContext) -> Fixture {
    let fixture = fixture.restart(cx, |_| {}).await;
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    fixture
}

fn never_reads(fixture: &Fixture, name: &str, ready: &std::path::Path) -> String {
    script(
        fixture.dir.path(),
        name,
        &format!(
            "stty raw -echo\nprintf ready > '{}'\nsleep 60",
            ready.display()
        ),
    )
}

async fn wait_until_send_blocks(id: &ThreadId, cx: &mut TestAppContext) {
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        sent_text(&events(id, cx).await).is_empty(),
        "the long send should still be blocked"
    );
}

async fn stop_other_while(
    id: &ThreadId,
    other: &ThreadId,
    op: ThreadOp,
    pending: crate::RuntimeTask<Result<OpResult>>,
    cx: &mut TestAppContext,
) -> Result<OpResult> {
    let first = cx.update(|cx| Workspace::dispatch(Op::Thread(op), cx));
    let stop =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Stop { id: other.clone() }), cx));
    drive(&first, cx);
    let result = first.await;
    drive(&stop, cx);
    stop.await.unwrap();
    stop_and_wait(id, cx).await;
    let _ = pending.await;
    result
}

async fn stuck_send_with(
    cx: &mut TestAppContext,
    name: &str,
    op: impl FnOnce(&ThreadId) -> ThreadOp,
) -> Result<OpResult> {
    let fixture = Fixture::new(cx).await;
    let ready = fixture.dir.path().join("ready");
    let stuck = never_reads(&fixture, name, &ready);
    let (id, _reap) = started(&fixture, &stuck, cx).await;
    let _ = wait_for_file(&ready, "ready", cx).await;
    let (other, _other_reap) = started(&fixture, program(), cx).await;
    let pending = dispatch_send(&id, &"x".repeat(256 * 1024), cx);
    wait_until_send_blocks(&id, cx).await;
    let result = stop_other_while(&id, &other, op(&id), pending, cx).await;
    drop(fixture);
    result
}

#[kg_test]
async fn opening_rests_threads_without_queued_work(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (first, _first_reap) = started(&fixture, program(), cx).await;
    cx.executor().advance_clock(Duration::from_secs(1));
    let (second, _second_reap) = started(&fixture, program(), cx).await;
    let first_before = thread(&first, cx).await;
    let first_events = kinds_of(&first, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    for id in [&first, &second] {
        assert_eq!(thread(id, cx).await.status, ThreadStatus::Idle);
        assert!(pid_of(id, cx).is_none(), "{id} started at open");
    }
    assert_eq!(kinds_of(&first, cx).await, first_events);
    assert_eq!(
        thread(&first, cx).await.latest_attention_at,
        first_before.latest_attention_at
    );
    let saved = left_to_resume(&fixture);
    assert!(saved.contains(&first), "{saved:?}");
    assert!(saved.contains(&second), "{saved:?}");
    drop(fixture);
}

#[kg_test]
async fn opening_starts_a_chat_with_queued_messages(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_queued"], &[holding(), turn(&["done"], "end_turn")]);
    let id = started_chat(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    let _ = wait_for(&id, |kinds| !users(kinds).is_empty(), cx).await;
    said(&id, "two", cx).await;
    let fixture = crash_restart(fixture, cx).await;
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    let kinds = wait_for(&id, |kinds| users(kinds) == ["one", "two"], cx).await;
    assert_eq!(started_count(&kinds), 2);
    assert!(!left_to_resume(&fixture).contains(&id));
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[kg_test]
async fn a_shown_resting_thread_starts(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    wake_shown(&id, cx).await.unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    assert!(pid_of(&id, cx).is_some());
    assert_eq!(started_count(&kinds_of(&id, cx).await), 2);
    assert!(!left_to_resume(&fixture).contains(&id));
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[kg_test]
async fn a_shown_resting_chat_starts(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_shown"], &[holding()]);
    let id = started_chat(&fixture, &agent, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    wake_shown(&id, cx).await.unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    assert_eq!(started_count(&kinds_of(&id, cx).await), 2);
    assert!(!left_to_resume(&fixture).contains(&id));
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[kg_test]
async fn mark_read_leaves_a_resting_thread_resting(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    op(Op::Thread(ThreadOp::MarkRead { id: id.clone() }), cx)
        .await
        .unwrap();
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    assert!(pid_of(&id, cx).is_none());
    assert!(
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.is_resting(&id))
    );
    assert!(left_to_resume(&fixture).contains(&id));
    drop(fixture);
}

#[kg_test]
async fn text_wakes_a_resting_terminal_once_in_order(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let out = fixture.dir.path().join("lines");
    let reader = reader(fixture.dir.path(), "read-lines", &out);
    let (id, _reap) = started(&fixture, &reader, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    let first = dispatch_send(&id, "first", cx);
    let second = dispatch_send(&id, "second", cx);
    let (first, second) = futures::future::join(first, second).await;
    first.unwrap();
    second.unwrap();
    let lines = wait_for_file(&out, "second", cx).await;
    assert_eq!(lines, "first\nsecond\n");
    assert_eq!(started_count(&kinds_of(&id, cx).await), 2);
    let sent: Vec<String> = sent_text(&events(&id, cx).await)
        .into_iter()
        .map(str::to_owned)
        .collect();
    assert_eq!(sent, ["first", "second"]);
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

fn wait_for_bytes(path: &std::path::Path, len: usize, cx: &mut TestAppContext) -> Vec<u8> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        let received = std::fs::read(path).unwrap_or_default();
        if received.len() >= len || std::time::Instant::now() >= deadline {
            return received;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn delayed_brackets(fixture: &Fixture, name: &str, setup: &str, got: &std::path::Path) -> String {
    script(
        fixture.dir.path(),
        name,
        &format!(
            "stty raw -echo\n{setup}\nprintf '\\033[?2004h'\ndd bs=1 of='{}' 2>/dev/null",
            got.display()
        ),
    )
}

async fn wake_wrapped(
    cx: &mut TestAppContext,
    pause: &str,
    operation: impl FnOnce(&ThreadId) -> ThreadOp,
    expected: &[u8],
) -> Vec<String> {
    let fixture = Fixture::new(cx).await;
    let got = fixture.dir.path().join("got");
    let listen = delayed_brackets(&fixture, "delayed-brackets", pause, &got);
    let (id, _reap) = started(&fixture, &listen, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    op(Op::Thread(operation(&id)), cx).await.unwrap();
    let received = wait_for_bytes(&got, expected.len(), cx);
    assert_eq!(received, expected);
    let sent = sent_text(&events(&id, cx).await)
        .into_iter()
        .map(str::to_owned)
        .collect();
    stop_and_wait(&id, cx).await;
    drop(fixture);
    sent
}

async fn wake_send_wrapped(cx: &mut TestAppContext, pause: &str) -> Vec<String> {
    wake_wrapped(
        cx,
        pause,
        |id| ThreadOp::Send {
            id: id.clone(),
            text: Some("first\nsecond".into()),
            file: None,
        },
        b"\x1b[200~first\nsecond\x1b[201~\r",
    )
    .await
}

#[kg_test]
async fn sending_waits_for_a_resting_terminal_to_enable_bracketed_paste(cx: &mut TestAppContext) {
    let sent = wake_send_wrapped(cx, "sleep 0.5").await;
    assert_eq!(sent, ["first\nsecond"]);
}

#[kg_test]
async fn pasting_waits_for_a_resting_terminal_to_enable_bracketed_paste(cx: &mut TestAppContext) {
    let sent = wake_wrapped(
        cx,
        "sleep 0.5",
        |id| ThreadOp::Paste {
            id: id.clone(),
            terminal: None,
            text: Some("first\nsecond".into()),
            file: None,
        },
        b"\x1b[200~first\nsecond\x1b[201~",
    )
    .await;
    assert!(sent.is_empty());
}

#[kg_test]
async fn sending_waits_for_a_slow_resting_terminal_to_enable_bracketed_paste(
    cx: &mut TestAppContext,
) {
    let sent = wake_send_wrapped(cx, "sleep 1.4").await;
    assert_eq!(sent, ["first\nsecond"]);
}

#[kg_test]
async fn wake_shown_then_send_waits_for_bracketed_paste(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let got = fixture.dir.path().join("got");
    let ready = fixture.dir.path().join("ready");
    let setup = format!("printf started > '{}'\nsleep 0.5", ready.display());
    let listen = delayed_brackets(&fixture, "wake-then-send", &setup, &got);
    let (id, _reap) = started(&fixture, &listen, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    let waking = cx.update(|cx| Workspace::wake_shown(&id, cx));
    let _ = wait_for_file(&ready, "started", cx).await;
    let sending = dispatch_send(&id, "first\nsecond", cx);
    drive(&sending, cx);
    sending.await.unwrap();
    drive(&waking, cx);
    waking.await.unwrap();
    let received = wait_for_bytes(&got, b"\x1b[200~first\nsecond\x1b[201~\r".len(), cx);
    assert_eq!(received, b"\x1b[200~first\nsecond\x1b[201~\r");
    let sent = sent_text(&events(&id, cx).await)
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert_eq!(sent, ["first\nsecond"]);
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[kg_test]
async fn stopping_during_the_ready_wait_fails_the_send(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let ready = fixture.dir.path().join("ready");
    let typed = fixture.dir.path().join("typed");
    let silent = script(
        fixture.dir.path(),
        "silent-stop",
        &format!(
            "trap '' TERM\nstty raw -echo\nprintf started > '{}'\ndd bs=1 of='{}' 2>/dev/null",
            ready.display(),
            typed.display()
        ),
    );
    let (id, _reap) = started(&fixture, &silent, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    let sending = dispatch_send(&id, "typed", cx);
    let _ = wait_for_file(&ready, "started", cx).await;
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    cx.run_until_parked();
    stop(&id, cx).await;
    drive(&sending, cx);
    let error = sending.await.unwrap_err();
    assert!(
        matches!(&error, OpError::Failed(text) if text == "the agent was stopped while starting"),
        "{error}"
    );
    assert!(std::fs::read(&typed).unwrap_or_default().is_empty());
    drop(fixture);
}

#[kg_test]
async fn input_and_paste_wake_a_resting_terminal(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (input, _input_reap) = started(&fixture, program(), cx).await;
    let (paste, _paste_reap) = started(&fixture, program(), cx).await;
    let fixture = crash_restart(fixture, cx).await;
    super::type_in(&input, "printf INPUT-OK\n", cx).await;
    wait_for_status(&input, ThreadStatus::Active, cx).await;
    let frame = super::screen_with(&input, "INPUT-OK", cx).await;
    assert!(frame.contains("INPUT-OK"), "{frame:?}");
    op(
        Op::Thread(ThreadOp::Paste {
            id: paste.clone(),
            terminal: None,
            text: Some("PASTE-OK".into()),
            file: None,
        }),
        cx,
    )
    .await
    .unwrap();
    wait_for_status(&paste, ThreadStatus::Active, cx).await;
    assert_eq!(started_count(&kinds_of(&paste, cx).await), 2);
    stop_and_wait(&input, cx).await;
    stop_and_wait(&paste, cx).await;
    drop(fixture);
}

#[kg_test]
async fn a_resting_chat_wakes_on_send_and_delivers_in_order(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_wake"],
        &[holding(), turn(&["second reply"], "end_turn")],
    );
    let id = started_chat(&fixture, &agent, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    send(&id, "first", cx).await;
    wait_for(&id, |kinds| users(kinds) == ["first"], cx).await;
    assert_eq!(started_count(&kinds_of(&id, cx).await), 2);
    said(&id, "second", cx).await;
    op(Op::Thread(ThreadOp::Cancel { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for(&id, |kinds| users(kinds) == ["first", "second"], cx).await;
    assert_eq!(started_count(&kinds_of(&id, cx).await), 2);
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[kg_test]
async fn concurrent_send_if_idle_on_a_resting_chat_sends_one_and_refuses_the_other(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(
        &["ses_if_idle_wake"],
        &[holding(), turn(&["reply"], "end_turn")],
    );
    let id = started_chat(&fixture, &agent, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    let (release, entered) = super::acp::hold_step(&fixture, crate::workspace::Hold::Restart, cx);
    let send_if_idle = |text: &str, cx: &mut TestAppContext| {
        cx.update(|cx| {
            Workspace::dispatch(
                Op::Thread(ThreadOp::SendIfIdle {
                    id: id.clone(),
                    text: text.into(),
                    queue_if_busy: false,
                }),
                cx,
            )
        })
    };
    let first = send_if_idle("one", cx);
    entered.recv().await.unwrap();
    let second = send_if_idle("two", cx);
    cx.run_until_parked();
    release.try_send(()).ok();
    let (first, second) = futures::future::join(first, second).await;
    let results = [first.unwrap(), second.unwrap()];
    let sent = results
        .iter()
        .filter(|result| matches!(result, OpResult::SendIfIdle { sent: true, .. }))
        .count();
    let queued = results
        .iter()
        .filter(|result| matches!(result, OpResult::SendIfIdle { queued: true, .. }))
        .count();
    let busy = results
        .iter()
        .filter(|result| {
            matches!(
                result,
                OpResult::SendIfIdle {
                    reason: Some(reason),
                    ..
                } if reason == "busy"
            )
        })
        .count();
    assert_eq!((sent, queued, busy), (1, 0, 1), "{results:?}");
    assert_eq!(users(&kinds_of(&id, cx).await), ["one"]);
    assert!(
        rows(&id, cx).await.is_empty(),
        "the refused message was queued"
    );
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[kg_test]
async fn steer_wakes_a_resting_chat(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_steer_wake"], &[turn(&["reply"], "end_turn")]);
    let id = started_chat(&fixture, &agent, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    let steered = steer_text(&id, "now", cx).await;
    assert!(matches!(steered, OpResult::Text(_)), "{steered:?}");
    wait_for(&id, |kinds| users(kinds) == ["now"], cx).await;
    assert_eq!(started_count(&kinds_of(&id, cx).await), 2);
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[kg_test]
async fn two_wakes_start_one_program(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let out = fixture.dir.path().join("lines");
    let reader = reader(fixture.dir.path(), "read-lines", &out);
    let (id, _reap) = started(&fixture, &reader, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    let (release, held) = async_channel::bounded(4);
    let (reached, entered) = async_channel::bounded(1);
    cx.update(|cx| {
        fixture.workspace.update(cx, |workspace, _| {
            workspace
                .holds
                .insert(crate::workspace::Hold::Restart, held);
            workspace
                .hold_reached
                .insert(crate::workspace::Hold::Restart, reached);
        });
    });
    let first = dispatch_send(&id, "one", cx);
    entered.recv().await.unwrap();
    let second = dispatch_send(&id, "two", cx);
    cx.run_until_parked();
    release.send(()).await.unwrap();
    release.send(()).await.unwrap();
    let (first, second) = futures::future::join(first, second).await;
    first.unwrap();
    second.unwrap();
    let lines = wait_for_file(&out, "two", cx).await;
    assert_eq!(lines, "one\ntwo\n");
    assert_eq!(started_count(&kinds_of(&id, cx).await), 2);
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

async fn child_on_gate(
    fixture: &Fixture,
    parent: &ThreadId,
    cx: &mut TestAppContext,
) -> (ThreadId, std::path::PathBuf) {
    let gate = fixture.dir.path().join("child-gate");
    let program = script(
        fixture.dir.path(),
        "child",
        &format!(
            "printf ready\\n\nwhile [ ! -f '{}' ]; do sleep 0.05; done\nexit 0",
            gate.display()
        ),
    );
    let Op::Thread(ThreadOp::Run(mut run)) = fixture.run(&program) else {
        panic!("a run")
    };
    run.parent_thread_id = Some(parent.clone());
    let child = super::expect_thread(Op::Thread(ThreadOp::Run(run)), cx).await;
    (child.id, gate)
}

async fn finish_child(child: &ThreadId, gate: &std::path::Path, cx: &mut TestAppContext) {
    wake_shown(child, cx).await.unwrap();
    wait_for_status(child, ThreadStatus::Active, cx).await;
    std::fs::write(gate, "").unwrap();
    wait_for_status(child, ThreadStatus::Idle, cx).await;
}

#[kg_test]
async fn a_resting_chat_parent_receives_a_child_notice(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_parent"], &[turn(&["noted"], "end_turn")]);
    let parent = started_chat(&fixture, &agent, cx).await;
    let (child, gate) = child_on_gate(&fixture, &parent, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&parent, cx).await.status, ThreadStatus::Idle);
    assert_eq!(thread(&child, cx).await.status, ThreadStatus::Idle);
    finish_child(&child, &gate, cx).await;
    let kinds = wait_for(
        &parent,
        |kinds| {
            users(kinds)
                .iter()
                .any(|text| text.contains("[kagan]") && text.contains(&child.to_string()))
        },
        cx,
    )
    .await;
    assert_eq!(users(&kinds).len(), 1, "{kinds:?}");
    assert_eq!(started_count(&kinds), 2);
    stop_and_wait(&parent, cx).await;
    drop(fixture);
}

#[kg_test]
async fn a_resting_terminal_parent_receives_a_child_notice(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let out = fixture.dir.path().join("parent-lines");
    let parent_program = reader(fixture.dir.path(), "read-parent", &out);
    let (parent, _parent_reap) = started(&fixture, &parent_program, cx).await;
    let (child, gate) = child_on_gate(&fixture, &parent, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&parent, cx).await.status, ThreadStatus::Idle);
    assert_eq!(started_count(&kinds_of(&parent, cx).await), 1);
    finish_child(&child, &gate, cx).await;
    let lines = wait_for_file(&out, &child.to_string(), cx).await;
    assert_eq!(lines.lines().count(), 1, "{lines:?}");
    assert!(lines.starts_with("[kagan] child"), "{lines:?}");
    assert!(lines.contains("exited with code 0"), "{lines:?}");
    assert_eq!(started_count(&kinds_of(&parent, cx).await), 2);
    stop_and_wait(&parent, cx).await;
    drop(fixture);
}

#[kg_test]
async fn a_send_wakes_a_resting_terminal_after_its_startup_output_settles(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let out = fixture.dir.path().join("lines");
    let reader = script(
        fixture.dir.path(),
        "banner-lines",
        &format!(
            "printf 'banner\\n'\nwhile IFS= read -r line; do printf '%s\\n' \"$line\" >> '{}'; done",
            out.display()
        ),
    );
    let (id, _reap) = started(&fixture, &reader, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    let (release, _entered) =
        super::acp::hold_step(&fixture, crate::workspace::Hold::EventSaved, cx);
    let sending = dispatch_send(&id, "one", cx);
    cx.run_until_parked();
    let frame = super::screen_with(&id, "banner", cx).await;
    assert!(frame.contains("banner"), "{frame:?}");
    super::acp::drop_step(&fixture, crate::workspace::Hold::EventSaved, cx);
    let _ = release.try_send(());
    for _ in 0..80 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        if sending.is_ready() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(sending.is_ready(), "the wake waited for the ready deadline");
    sending.await.unwrap();
    let lines = wait_for_file(&out, "one", cx).await;
    assert_eq!(lines, "one\n");
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[kg_test]
async fn stop_archive_and_delete_remove_a_resting_thread(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (stopped, _s_reap) = started(&fixture, program(), cx).await;
    let (archived, _a_reap) = started(&fixture, program(), cx).await;
    let (deleted, _d_reap) = started(&fixture, program(), cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert!(left_to_resume(&fixture).contains(&stopped));
    stop(&stopped, cx).await;
    assert!(!left_to_resume(&fixture).contains(&stopped));
    let refused = op(
        Op::Thread(ThreadOp::Send {
            id: stopped.clone(),
            text: Some("x".into()),
            file: None,
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(refused, OpError::NotFound(_) | OpError::Invalid(_)),
        "{refused}"
    );
    archive(&archived, cx).await;
    assert!(!left_to_resume(&fixture).contains(&archived));
    let deleting = dispatch_delete(&deleted, cx);
    cx.run_until_parked();
    let approval = first_approval(cx);
    answer_approve(approval, cx).await;
    deleting.await.unwrap();
    assert!(!left_to_resume(&fixture).contains(&deleted));
    drop(fixture);
}

#[kg_test]
async fn a_failed_start_keeps_the_error_and_removes_the_resume_mark(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let environment = thread(&id, cx).await.environment_id.unwrap();
    let fixture = fixture
        .restart(cx, move |store| {
            let mut folder = store.environment(&environment).unwrap().unwrap();
            folder.status = EnvironmentStatus::Error;
            store.put_environment(&folder).unwrap();
        })
        .await;
    cx.run_until_parked();
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Error);
    assert!(kinds_of(&id, cx).await.iter().any(|kind| matches!(
        kind,
        EventKind::Failed { error: Some(text) }
            if text == "kagan quit while the program was running"
    )));
    assert!(!left_to_resume(&fixture).contains(&id));
    drop(fixture);
}

#[kg_test]
async fn quit_keeps_resting_threads_resting(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    assert!(left_to_resume(&fixture).contains(&id));
    let stopping = cx.update(Workspace::stop_for_quit);
    finish_quit(cx, stopping).await;
    let fixture = fixture.restart(cx, |_| {}).await;
    cx.run_until_parked();
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    assert!(left_to_resume(&fixture).contains(&id));
    assert!(pid_of(&id, cx).is_none());
    drop(fixture);
}

async fn refuse_send(id: &ThreadId, cx: &mut TestAppContext) {
    let refused = op(
        Op::Thread(ThreadOp::Send {
            id: id.clone(),
            text: Some("x".into()),
            file: None,
        }),
        cx,
    )
    .await;
    assert!(refused.is_err(), "{id} accepted a send");
}

#[kg_test]
async fn stopping_a_resting_thread_after_an_abandoned_quit_clears_its_resume_mark(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert!(left_to_resume(&fixture).contains(&id));
    let stopping = cx.update(Workspace::stop_for_quit);
    finish_quit(cx, stopping).await;
    fixture
        .workspace
        .update(cx, |workspace, _| workspace.quit_abandoned());
    stop(&id, cx).await;
    assert!(!left_to_resume(&fixture).contains(&id));
    drop(fixture);
}

#[kg_test]
async fn stopped_and_exited_threads_are_not_resting(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (stopped, _stop_reap) = started(&fixture, program(), cx).await;
    stop_and_wait(&stopped, cx).await;
    let exited = super::expect_thread(fixture.run(r#"/bin/sh -c "exit 0""#), cx).await;
    wait_for_status(&exited.id, ThreadStatus::Idle, cx).await;
    for id in [&stopped, &exited.id] {
        assert!(!left_to_resume(&fixture).contains(id));
        refuse_send(id, cx).await;
    }
    let fixture = crash_restart(fixture, cx).await;
    for id in [&stopped, &exited.id] {
        assert_eq!(thread(id, cx).await.status, ThreadStatus::Idle);
        assert!(pid_of(id, cx).is_none());
        assert!(!left_to_resume(&fixture).contains(id));
        refuse_send(id, cx).await;
    }
    drop(fixture);
}

#[kg_test]
async fn resting_threads_have_an_idle_mark_and_no_ended_line(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_rest_mark"], &[turn(&["reply"], "end_turn")]);
    let id = started_chat(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| super::ended(kinds, TurnOutcome::Completed), cx).await;
    let stopping = cx.update(Workspace::stop_for_quit);
    finish_quit(cx, stopping).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    let (end, stopped, indicator, ended) = fixture.workspace.read_with(cx, |workspace, _| {
        let record = workspace.thread(&id).unwrap().record().clone();
        assert_eq!(record.mark, ThreadMark::Done);
        assert!(workspace.is_resting(&id));
        (
            workspace.end_line(&id),
            workspace.stopped_line(&id),
            workspace.thread_indicator(&record),
            workspace.program_ended(&id),
        )
    });
    assert!(end.is_none(), "{end:?}");
    assert!(stopped.is_none(), "{stopped:?}");
    assert_eq!(indicator, ThreadIndicator::Idle);
    assert!(!ended);
    let recovery = fixture.workspace.update(cx, |workspace, _| {
        workspace.run_mut(&id).end = Some(crate::end::End::Exited(1));
        workspace.recovery(&id)
    });
    assert!(!recovery);
    drop(fixture);
}

#[kg_test]
async fn editing_a_resting_chat_then_sending_a_follow_up_wakes_it_once(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = super::acp::fork_agent(
        &["ses_edit_resting"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
            turn(&["third"], "end_turn"),
        ],
    );
    let id = started_chat(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| super::ended(kinds, TurnOutcome::Completed), cx).await;
    super::acp::wait_for_points(&fixture, &id, cx);
    let edit = super::acp::user_rows(&id, cx).await[0].0;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    assert!(
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.is_resting(&id))
    );
    super::acp::edit_sent(&id, edit, "one edited", cx).await;
    wait_for(
        &id,
        |kinds| super::agent_said(kinds).contains("edited reply"),
        cx,
    )
    .await;
    assert!(
        !fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.is_resting(&id))
    );
    send(&id, "later", cx).await;
    wait_for(&id, |kinds| super::agent_said(kinds).contains("third"), cx).await;
    let kinds = kinds_of(&id, cx).await;
    assert_eq!(users(&kinds), ["one edited", "later"]);
    assert_eq!(started_count(&kinds), 2);
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[kg_test]
async fn a_failed_edit_of_a_resting_chat_leaves_it_resting(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = super::acp::fork_agent(
        &["ses_edit_resting_fail"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["second"], "end_turn"),
            turn(&["third"], "end_turn"),
        ],
    );
    let id = started_chat(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| super::ended(kinds, TurnOutcome::Completed), cx).await;
    super::acp::wait_for_points(&fixture, &id, cx);
    let edit = super::acp::user_rows(&id, cx).await[0].0;
    let fixture = crash_restart(fixture, cx).await;
    std::fs::write(agent.path("modes"), "fork\ncursors\nrefuse_fork\n").unwrap();
    let editing = edit_sent(&id, edit, cx);
    drive(&editing, cx);
    let Err(OpError::Failed(error)) = editing.await else {
        panic!("a refused fork fails the edit");
    };
    assert!(error.contains("could not edit"), "{error}");
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    assert!(
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.is_resting(&id))
    );
    std::fs::write(agent.path("modes"), "fork\ncursors\n").unwrap();
    send(&id, "later", cx).await;
    wait_for(&id, |kinds| users(kinds) == ["one", "later"], cx).await;
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[kg_test]
async fn quitting_during_a_wake_keeps_the_thread_resting_on_next_open(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert!(
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.is_resting(&id))
    );
    let (release, held) = async_channel::bounded(4);
    let (reached, entered) = async_channel::bounded(4);
    cx.update(|cx| {
        fixture.workspace.update(cx, |workspace, _| {
            workspace.holds.insert(crate::workspace::Hold::Start, held);
            workspace
                .hold_reached
                .insert(crate::workspace::Hold::Start, reached);
        });
    });
    let waking = cx.update(|cx| Workspace::wake_shown(&id, cx));
    entered.recv().await.unwrap();
    let quitting = cx.update(Workspace::stop_for_quit);
    cx.run_until_parked();
    for _ in 0..4 {
        let _ = release.try_send(());
    }
    finish_quit(cx, quitting).await;
    assert!(left_to_resume(&fixture).contains(&id));
    let _ = waking.await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    assert!(
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.is_resting(&id))
    );
    assert!(left_to_resume(&fixture).contains(&id));
    assert!(pid_of(&id, cx).is_none());
    drop(fixture);
}

async fn stop_while_waking(which: crate::workspace::Hold, cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    let (release, entered) = super::acp::hold_step(&fixture, which, cx);
    let waking = cx.update(|cx| Workspace::wake_shown(&id, cx));
    entered.recv().await.unwrap();
    stop(&id, cx).await;
    release.send(()).await.unwrap();
    drive(&waking, cx);
    let error = waking.await.unwrap_err();
    assert!(matches!(error, OpError::Failed(_)), "{error}");
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    assert_eq!(started_count(&kinds_of(&id, cx).await), 1);
    assert!(pid_of(&id, cx).is_none());
    assert!(!left_to_resume(&fixture).contains(&id));
    drop(fixture);
}

#[kg_test]
async fn stopping_during_a_terminal_wake_leaves_it_idle_with_no_process(cx: &mut TestAppContext) {
    stop_while_waking(crate::workspace::Hold::Start, cx).await;
}

#[kg_test]
async fn stopping_after_a_restart_check_leaves_it_idle_with_no_process(cx: &mut TestAppContext) {
    stop_while_waking(crate::workspace::Hold::Restart, cx).await;
}

#[kg_test]
async fn start_again_beside_a_wake_starts_one_program_and_keeps_the_text(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let out = fixture.dir.path().join("lines");
    let reader = reader(fixture.dir.path(), "read-lines", &out);
    let (id, _reap) = started(&fixture, &reader, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    let (release, entered) = super::acp::hold_step(&fixture, crate::workspace::Hold::Restart, cx);
    let first = dispatch_send(&id, "one", cx);
    entered.recv().await.unwrap();
    let second = cx
        .update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx));
    cx.run_until_parked();
    for _ in 0..4 {
        let _ = release.try_send(());
    }
    let (first, second) = futures::future::join(first, second).await;
    first.unwrap();
    let refused = second.unwrap_err();
    assert!(refused.to_string().contains("still running"), "{refused}");
    let lines = wait_for_file(&out, "one", cx).await;
    assert_eq!(lines, "one\n");
    assert_eq!(started_count(&kinds_of(&id, cx).await), 2);
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[kg_test]
async fn a_stuck_send_does_not_freeze_mark_read_or_stop(cx: &mut TestAppContext) {
    let result = stuck_send_with(cx, "never-reads", |id| ThreadOp::MarkRead {
        id: id.clone(),
    })
    .await;
    result.unwrap();
}

#[kg_test]
async fn a_stuck_send_that_woke_a_resting_thread_does_not_freeze_mark_read_or_stop(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let ready = fixture.dir.path().join("ready");
    let stuck = never_reads(&fixture, "never-reads-resting", &ready);
    let (id, _reap) = started(&fixture, &stuck, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    let (other, _other_reap) = started(&fixture, program(), cx).await;
    let (release, _entered) =
        super::acp::hold_step(&fixture, crate::workspace::Hold::EventSaved, cx);
    let pending = dispatch_send(&id, &"x".repeat(256 * 1024), cx);
    let _ = wait_for_file(&ready, "ready", cx).await;
    super::acp::drop_step(&fixture, crate::workspace::Hold::EventSaved, cx);
    let _ = release.try_send(());
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    wait_until_send_blocks(&id, cx).await;
    let result = stop_other_while(
        &id,
        &other,
        ThreadOp::MarkRead { id: id.clone() },
        pending,
        cx,
    )
    .await;
    result.unwrap();
    drop(fixture);
}

#[kg_test]
async fn a_stuck_send_does_not_freeze_start_again_or_stop(cx: &mut TestAppContext) {
    let result = stuck_send_with(cx, "never-reads-again", |id| ThreadOp::StartAgain {
        id: id.clone(),
    })
    .await;
    assert!(matches!(result, Err(OpError::Invalid(_))), "{result:?}");
}

#[kg_test]
async fn a_wake_op_starts_a_resting_thread_and_clears_its_runtime_state(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let fixture = crash_restart(fixture, cx).await;
    let runtime = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.thread_runtime(&id))
        .expect("thread runtime");
    assert!(runtime.resting);
    assert!(!runtime.busy);
    assert!(!runtime.ended);
    assert!(runtime.end_line.is_none());
    assert!(runtime.stopped_line.is_none());
    assert_eq!(runtime.queued, 0);
    assert!(runtime.extras.is_empty());
    assert_eq!(runtime.forks, 0);
    op(
        Op::Thread(ThreadOp::Wake {
            thread_id: id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    assert!(
        !fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.is_resting(&id))
    );
    assert!(!left_to_resume(&fixture).contains(&id));
    let runtimes = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.thread_runtimes());
    assert!(runtimes.contains_key(&id));
    stop_and_wait(&id, cx).await;
    let stopped = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.thread_runtime(&id))
        .expect("thread runtime");
    assert!(stopped.ended);
    assert!(stopped.recovery.is_none());
    assert_eq!(stopped.end_line.as_deref(), Some("Stopped."));
    assert_eq!(stopped.stopped_line.as_deref(), Some("stopped."));
    assert!(!stopped.resting);
    drop(fixture);
}

#[kg_test]
async fn edit_waiting_on_the_agent_releases_the_wake_lock(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = super::acp::fork_agent(
        &["ses_edit_lock"],
        &[
            turn(&["first"], "end_turn"),
            turn(&["edited reply"], "end_turn"),
        ],
    );
    let id = started_chat(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| super::ended(kinds, TurnOutcome::Completed), cx).await;
    super::acp::wait_for_points(&fixture, &id, cx);
    let edit = super::acp::user_rows(&id, cx).await[0].0;
    let fixture = crash_restart(fixture, cx).await;
    let (other, _reap) = started(&fixture, program(), cx).await;
    let (release, entered) = super::acp::hold_step(&fixture, crate::workspace::Hold::Rewind, cx);
    let editing = edit_sent(&id, edit, cx);
    entered.recv().await.unwrap();
    let waking = cx.update(|cx| Workspace::wake_shown(&id, cx));
    drive(&waking, cx);
    waking.await.unwrap();
    let again = cx
        .update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx));
    drive(&again, cx);
    assert!(matches!(again.await, Err(OpError::Invalid(_))));
    let stopping =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Stop { id: other.clone() }), cx));
    drive(&stopping, cx);
    stopping.await.unwrap();
    for _ in 0..4 {
        let _ = release.try_send(());
    }
    drive(&editing, cx);
    editing.await.unwrap();
    assert_eq!(started_count(&kinds_of(&id, cx).await), 2);
    stop_and_wait(&id, cx).await;
    drop(fixture);
}
