use std::collections::BTreeSet;
use std::time::Duration;

use gpui::TestAppContext;
use kg_domain::*;

use crate::Workspace;
use crate::thread::resting::resume_threads;

use super::acp::{Agent, holding, said, send, started as started_chat, turn, users};
use super::{
    Fixture, answer_approve, archive, dispatch_delete, dispatch_send, events, finish_quit,
    first_approval, kinds_of, op, pid_of, program, script, sent_text, started, stop, stop_and_wait,
    thread, wait_for, wait_for_status,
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

fn reader(dir: &std::path::Path, name: &str, out: &std::path::Path) -> String {
    script(
        dir,
        name,
        &format!(
            "while IFS= read -r line; do printf '%s\\n' \"$line\" >> '{}'; done",
            out.display()
        ),
    )
}

fn wait_for_file(path: &std::path::Path, want: &str, cx: &mut TestAppContext) -> String {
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
        cx.executor().advance_clock(Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(10));
    }
}

async fn crash_restart(fixture: Fixture, cx: &mut TestAppContext) -> Fixture {
    let fixture = fixture.restart(cx, |_| {}).await;
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    fixture
}

#[gpui::test]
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

#[gpui::test]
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

#[gpui::test]
async fn a_shown_resting_thread_starts(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    op(Op::Thread(ThreadOp::MarkRead { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    assert!(pid_of(&id, cx).is_some());
    assert_eq!(started_count(&kinds_of(&id, cx).await), 2);
    assert!(!left_to_resume(&fixture).contains(&id));
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[gpui::test]
async fn a_shown_resting_chat_starts(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = Agent::new(&["ses_shown"], &[holding()]);
    let id = started_chat(&fixture, &agent, cx).await;
    let fixture = crash_restart(fixture, cx).await;
    assert_eq!(thread(&id, cx).await.status, ThreadStatus::Idle);
    op(Op::Thread(ThreadOp::MarkRead { id: id.clone() }), cx)
        .await
        .unwrap();
    wait_for_status(&id, ThreadStatus::Active, cx).await;
    assert_eq!(started_count(&kinds_of(&id, cx).await), 2);
    assert!(!left_to_resume(&fixture).contains(&id));
    stop_and_wait(&id, cx).await;
    drop(fixture);
}

#[gpui::test]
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
    let lines = wait_for_file(&out, "second", cx);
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

#[gpui::test]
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

#[gpui::test]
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

#[gpui::test]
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
    let lines = wait_for_file(&out, "two", cx);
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
            "while [ ! -f '{}' ]; do sleep 0.05; done\nexit 0",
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
    op(Op::Thread(ThreadOp::MarkRead { id: child.clone() }), cx)
        .await
        .unwrap();
    wait_for_status(child, ThreadStatus::Active, cx).await;
    std::fs::write(gate, "").unwrap();
    wait_for_status(child, ThreadStatus::Idle, cx).await;
}

#[gpui::test]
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

#[gpui::test]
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
    let lines = wait_for_file(&out, &child.to_string(), cx);
    assert_eq!(lines.lines().count(), 1, "{lines:?}");
    assert!(lines.starts_with("[kagan] child"), "{lines:?}");
    assert!(lines.contains("exited with code 0"), "{lines:?}");
    assert_eq!(started_count(&kinds_of(&parent, cx).await), 2);
    stop_and_wait(&parent, cx).await;
    drop(fixture);
}

#[gpui::test]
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

#[gpui::test]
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

#[gpui::test]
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

#[gpui::test]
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

#[gpui::test]
async fn resting_threads_have_an_idle_mark_and_no_ended_line(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let fixture = crash_restart(fixture, cx).await;
    let (end, stopped, indicator) = fixture.workspace.read_with(cx, |workspace, _| {
        let record = workspace.thread(&id).unwrap().record().clone();
        (
            workspace.end_line(&id),
            workspace.stopped_line(&id),
            workspace.thread_indicator(&record),
        )
    });
    assert!(end.is_none());
    assert!(stopped.is_none());
    assert_eq!(indicator, ThreadIndicator::Idle);
    drop(fixture);
}
