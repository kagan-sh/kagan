use std::time::Duration;

use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::kg_test;
use kg_domain::*;

use crate::Workspace;
use crate::thread::Shown;

use super::{
    Fixture, Reap, ask_options, begin_wait, busy_of, events, expect_thread, op, outcome,
    screen_with, script, sent_text, started, stop_and_wait, wait_for_status, wait_for_waiting,
    wait_until_busy, waiting_count,
};

const SLEEP: &str = r#"/bin/sh -c "sleep 30""#;

fn finishing(dir: &std::path::Path, name: &str) -> String {
    script(
        dir,
        name,
        "printf '\\033]0;\\342\\240\\213 working\\007'\nsleep 1\nprintf '\\033]0;ready\\007'\nsleep 30",
    )
}

async fn child(
    fixture: &Fixture,
    program: &str,
    parent: &ThreadId,
    quiet: bool,
    cx: &mut TestAppContext,
) -> (ThreadId, Reap) {
    titled_child(fixture, program, parent, None, quiet, cx).await
}

async fn titled_child(
    fixture: &Fixture,
    program: &str,
    parent: &ThreadId,
    title: Option<&str>,
    quiet: bool,
    cx: &mut TestAppContext,
) -> (ThreadId, Reap) {
    let request = Op::Thread(ThreadOp::Run(Box::new(Run {
        link: kg_domain::Link::Terminal,
        project_id: fixture.project.clone(),
        program: program.into(),
        title: title.map(str::to_owned),
        environment: EnvironmentSpec::ProjectDefault,
        visibility: None,
        parent_thread_id: Some(parent.clone()),
        quiet,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    })));
    let started = expect_thread(request, cx).await;
    let reap = Reap::of(&started.id, cx);
    (started.id, reap)
}

async fn sent_to(parent: &ThreadId, cx: &mut TestAppContext) -> Vec<String> {
    for _ in 0..400 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        let recorded = events(parent, cx).await;
        let sent: Vec<String> = sent_text(&recorded)
            .into_iter()
            .map(str::to_owned)
            .collect();
        if !sent.is_empty() {
            return sent;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Vec::new()
}

#[kg_test]
async fn a_finished_turn_is_typed_into_an_idle_parent(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (parent, _parent_run) = started(&fixture, SLEEP, cx).await;
    let program = finishing(fixture.dir.path(), "finish");
    let (child_id, _child_run) = child(&fixture, &program, &parent, false, cx).await;
    wait_for_waiting(&child_id, 1, cx).await;
    let sent = sent_to(&parent, cx).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(&child_id.to_string()), "{}", sent[0]);
    assert!(sent[0].contains("finished its turn"), "{}", sent[0]);
    assert!(
        sent[0].contains(&format!("kg thread screen {child_id}")),
        "{}",
        sent[0]
    );
}

#[kg_test]
async fn a_busy_parent_gets_one_message_for_two_children(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let flag = fixture.dir.path().join("parent-done");
    let parent_program = script(
        fixture.dir.path(),
        "parent",
        &format!(
            "printf '\\033]0;\\342\\240\\213 working\\007'\nwhile [ ! -f '{}' ]; do sleep 0.02; done\nprintf '\\033]0;ready\\007'\nsleep 30",
            flag.display()
        ),
    );
    let (parent, _parent_run) = started(&fixture, &parent_program, cx).await;
    wait_until_busy(&fixture, &parent, cx);
    let first = finishing(fixture.dir.path(), "first");
    let second = finishing(fixture.dir.path(), "second");
    let (first_id, _first_run) = child(&fixture, &first, &parent, false, cx).await;
    let (second_id, _second_run) = child(&fixture, &second, &parent, false, cx).await;
    wait_for_waiting(&first_id, 1, cx).await;
    wait_for_waiting(&second_id, 1, cx).await;
    let before = events(&parent, cx).await;
    assert!(sent_text(&before).is_empty(), "{:?}", sent_text(&before));
    std::fs::write(&flag, "").unwrap();
    let sent = sent_to(&parent, cx).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(&first_id.to_string()), "{}", sent[0]);
    assert!(sent[0].contains(&second_id.to_string()), "{}", sent[0]);
}

#[kg_test]
async fn a_quiet_child_sends_nothing_and_its_sibling_still_does(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (parent, _parent_run) = started(&fixture, SLEEP, cx).await;
    let program = finishing(fixture.dir.path(), "finish");
    let (quiet_id, _quiet_run) = child(&fixture, &program, &parent, true, cx).await;
    let (loud_id, _loud_run) = child(&fixture, &program, &parent, false, cx).await;
    wait_for_waiting(&quiet_id, 1, cx).await;
    wait_for_waiting(&loud_id, 1, cx).await;
    let sent = sent_to(&parent, cx).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(&loud_id.to_string()), "{}", sent[0]);
    assert!(!sent[0].contains(&quiet_id.to_string()), "{}", sent[0]);
}

#[kg_test]
async fn a_stop_sends_nothing_and_a_sibling_finish_still_does(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (parent, _parent_run) = started(&fixture, SLEEP, cx).await;
    let spinning = script(
        fixture.dir.path(),
        "spin",
        "printf '\\033]0;\\342\\240\\213 working\\007'\nsleep 30",
    );
    let (stopped_id, _stopped_run) = child(&fixture, &spinning, &parent, false, cx).await;
    wait_until_busy(&fixture, &stopped_id, cx);
    stop_and_wait(&stopped_id, cx).await;
    assert!(!busy_of(&fixture, &stopped_id, cx));
    let program = finishing(fixture.dir.path(), "finish");
    let (done_id, _done_run) = child(&fixture, &program, &parent, false, cx).await;
    wait_for_waiting(&done_id, 1, cx).await;
    let sent = sent_to(&parent, cx).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(&done_id.to_string()), "{}", sent[0]);
    assert!(!sent[0].contains(&stopped_id.to_string()), "{}", sent[0]);
}

#[kg_test]
async fn a_parent_that_has_ended_gets_nothing(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let ended = expect_thread(fixture.run(r#"/bin/sh -c "exit 0""#), cx).await;
    wait_for_status(&ended.id, ThreadStatus::Idle, cx).await;
    let (running, _running_run) = started(&fixture, SLEEP, cx).await;
    let program = finishing(fixture.dir.path(), "finish");
    let (orphan_id, _orphan_run) = child(&fixture, &program, &ended.id, false, cx).await;
    let (kept_id, _kept_run) = child(&fixture, &program, &running, false, cx).await;
    wait_for_waiting(&orphan_id, 1, cx).await;
    wait_for_waiting(&kept_id, 1, cx).await;
    let sent = sent_to(&running, cx).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(&kept_id.to_string()), "{}", sent[0]);
    let ended_events = events(&ended.id, cx).await;
    assert!(sent_text(&ended_events).is_empty());
}

#[kg_test]
async fn a_question_from_a_child_is_typed_as_needs_you(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (parent, _parent_run) = started(&fixture, SLEEP, cx).await;
    let (child_id, _child_run) = child(&fixture, SLEEP, &parent, false, cx).await;
    let _asking = cx.update(|cx| {
        Workspace::ask_for_person(
            Some(&child_id),
            None,
            "Keep going?".into(),
            ask_options(),
            cx,
        )
    });
    cx.run_until_parked();
    let sent = sent_to(&parent, cx).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("needs you"), "{}", sent[0]);
    assert!(sent[0].contains(&child_id.to_string()), "{}", sent[0]);
}

fn parent_until(dir: &std::path::Path, flag: &std::path::Path) -> String {
    script(
        dir,
        "parent",
        &format!(
            "printf '\\033]0;\\342\\240\\213 working\\007'\nwhile [ ! -f '{}' ]; do sleep 0.02; done\nprintf '\\033]0;ready\\007'\nsleep 30",
            flag.display()
        ),
    )
}

async fn typed(id: &ThreadId, text: &str, cx: &mut TestAppContext) {
    op(
        Op::Thread(ThreadOp::Input {
            id: id.clone(),
            text: text.into(),
            terminal: None,
            attachments: Vec::new(),
        }),
        cx,
    )
    .await
    .unwrap();
}

fn wait_until_idle(fixture: &Fixture, id: &ThreadId, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        if !busy_of(fixture, id, cx) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the parent did not end its turn"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

async fn assert_no_sent_to(parent: &ThreadId, cx: &mut TestAppContext) {
    for _ in 0..30 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        let recorded = events(parent, cx).await;
        let sent = sent_text(&recorded);
        assert!(sent.is_empty(), "{sent:?}");
    }
}

async fn child_notice_after_parent_ends(
    fixture: &Fixture,
    parent: &ThreadId,
    child_id: &ThreadId,
    flag: &std::path::Path,
    cx: &mut TestAppContext,
) {
    std::fs::write(flag, "").unwrap();
    wait_until_idle(fixture, parent, cx);
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert!(sent_text(&events(parent, cx).await).is_empty());
    cx.executor().advance_clock(Duration::from_secs(30));
    let sent = sent_to(parent, cx).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(&child_id.to_string()), "{}", sent[0]);
}

#[kg_test]
async fn a_line_waits_while_the_person_has_an_unsent_draft(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let flag = fixture.dir.path().join("parent-done");
    let (parent, _parent_run) =
        started(&fixture, &parent_until(fixture.dir.path(), &flag), cx).await;
    wait_until_busy(&fixture, &parent, cx);
    let program = finishing(fixture.dir.path(), "finish");
    let (child_id, _child_run) = child(&fixture, &program, &parent, false, cx).await;
    wait_for_waiting(&child_id, 1, cx).await;
    typed(&parent, "half", cx).await;
    child_notice_after_parent_ends(&fixture, &parent, &child_id, &flag, cx).await;
}

#[kg_test]
async fn enter_ends_the_wait_for_a_draft(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let flag = fixture.dir.path().join("parent-done");
    let (parent, _parent_run) =
        started(&fixture, &parent_until(fixture.dir.path(), &flag), cx).await;
    wait_until_busy(&fixture, &parent, cx);
    let program = finishing(fixture.dir.path(), "finish");
    let (child_id, _child_run) = child(&fixture, &program, &parent, false, cx).await;
    wait_for_waiting(&child_id, 1, cx).await;
    typed(&parent, "half", cx).await;
    cx.executor().advance_clock(Duration::from_secs(3));
    typed(&parent, "\r", cx).await;
    std::fs::write(&flag, "").unwrap();
    wait_until_idle(&fixture, &parent, cx);
    cx.executor().advance_clock(Duration::from_secs(2));
    let sent = sent_to(&parent, cx).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(&child_id.to_string()), "{}", sent[0]);
}

#[kg_test]
async fn a_paste_counts_as_a_draft_too(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let flag = fixture.dir.path().join("parent-done");
    let (parent, _parent_run) =
        started(&fixture, &parent_until(fixture.dir.path(), &flag), cx).await;
    wait_until_busy(&fixture, &parent, cx);
    let program = finishing(fixture.dir.path(), "finish");
    let (child_id, _child_run) = child(&fixture, &program, &parent, false, cx).await;
    wait_for_waiting(&child_id, 1, cx).await;
    op(
        Op::Thread(ThreadOp::Paste {
            id: parent.clone(),
            text: Some("half".into()),
            terminal: None,
            file: None,
        }),
        cx,
    )
    .await
    .unwrap();
    child_notice_after_parent_ends(&fixture, &parent, &child_id, &flag, cx).await;
}

#[kg_test]
async fn a_title_that_lands_before_its_wake_is_set_still_opens_a_turn(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (parent, _parent_run) = started(&fixture, SLEEP, cx).await;
    let gate = fixture.dir.path().join("gate");
    let ready = fixture.dir.path().join("ready");
    let program = script(
        fixture.dir.path(),
        "unwoken",
        &format!(
            "while [ ! -f '{}' ]; do sleep 0.05; done\n\
             printf '\\033]0;\\342\\240\\213 working\\007'\n\
             printf 'spinner\\n'\n\
             while [ ! -f '{}' ]; do sleep 0.05; done\n\
             printf '\\033]0;ready\\007'\n\
             sleep 30",
            gate.display(),
            ready.display(),
        ),
    );
    let (child_id, _child_run) = child(&fixture, &program, &parent, false, cx).await;
    cx.run_until_parked();
    // The reader can publish before the terminal sets its wake; hold it back, then set it
    // after the spinner title is on the screen, as the start race leaves it.
    fixture.workspace.update(cx, |workspace, _| {
        let Some(Shown::Running(terminal)) = workspace
            .runs
            .get(&child_id)
            .and_then(|run| run.shown.as_ref())
        else {
            panic!("the child terminal is running");
        };
        terminal.view().on_wake(|| {});
    });
    std::fs::write(&gate, "").unwrap();
    screen_with(&child_id, "spinner", cx).await;
    let wake = cx.read(|cx| fixture.workspace.read(cx).watch.tx.clone());
    fixture.workspace.update(cx, |workspace, cx| {
        let Some(Shown::Running(terminal)) = workspace
            .runs
            .get(&child_id)
            .and_then(|run| run.shown.as_ref())
        else {
            panic!("the child terminal is running");
        };
        crate::thread::terminal::wake_on(terminal.view(), wake);
        crate::thread::terminal::follow_terminals(workspace, cx);
    });
    wait_until_busy(&fixture, &child_id, cx);
    std::fs::write(&ready, "").unwrap();
    wait_for_waiting(&child_id, 1, cx).await;
}

#[kg_test]
async fn a_wait_on_the_child_drops_the_line_it_already_told_the_parent(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let flag = fixture.dir.path().join("parent-done");
    let (parent, _parent_run) =
        started(&fixture, &parent_until(fixture.dir.path(), &flag), cx).await;
    wait_until_busy(&fixture, &parent, cx);
    // The child stays alive on stdin after its turn, so its exit cannot send a second unwaited line.
    let gate = fixture.dir.path().join("child-ready");
    let program = script(
        fixture.dir.path(),
        "linger",
        &format!(
            "printf '\\033]0;\\342\\240\\213 working\\007'\nwhile [ ! -f '{}' ]; do sleep 0.02; done\nprintf '\\033]0;ready\\007'\nread _",
            gate.display()
        ),
    );
    let (child_id, _child_run) = child(&fixture, &program, &parent, false, cx).await;
    wait_until_busy(&fixture, &child_id, cx);
    let waited = begin_wait(&child_id, 20_000, cx);
    std::fs::write(&gate, "").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while !waited.is_ready() {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        assert!(
            std::time::Instant::now() < deadline,
            "the child wait never settled"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(outcome(&waited.await.unwrap()), WaitOutcome::Waiting);
    std::fs::write(&flag, "").unwrap();
    wait_until_idle(&fixture, &parent, cx);
    assert_no_sent_to(&parent, cx).await;
}

#[kg_test]
async fn a_wait_for_the_child_exit_drops_the_line_it_already_told_the_parent(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let flag = fixture.dir.path().join("parent-done");
    let (parent, _parent_run) =
        started(&fixture, &parent_until(fixture.dir.path(), &flag), cx).await;
    wait_until_busy(&fixture, &parent, cx);
    let (child_id, _child_run) =
        child(&fixture, r#"/bin/sh -c "exit 0""#, &parent, false, cx).await;
    wait_for_status(&child_id, ThreadStatus::Idle, cx).await;
    op(
        Op::Thread(ThreadOp::WaitEvent {
            id: child_id.clone(),
            kind: "exited".into(),
            after_seq: None,
            timeout_ms: 1_000,
        }),
        cx,
    )
    .await
    .unwrap();
    std::fs::write(&flag, "").unwrap();
    wait_until_idle(&fixture, &parent, cx);
    assert_no_sent_to(&parent, cx).await;
}

#[kg_test]
async fn a_child_title_names_it_in_plain_words_only(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (parent, _parent_run) = started(&fixture, SLEEP, cx).await;
    let program = finishing(fixture.dir.path(), "finish");
    let (child_id, _child_run) = titled_child(
        &fixture,
        &program,
        &parent,
        Some("reviewer two \u{202e}\" ; $(echo hi) ; \""),
        false,
        cx,
    )
    .await;
    wait_for_waiting(&child_id, 1, cx).await;
    let sent = sent_to(&parent, cx).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].contains(&format!("reviewer two echo hi ({child_id})")),
        "{}",
        sent[0]
    );
    for shell_or_control in ['"', '$', ';', '(', '\u{202e}'] {
        assert!(
            !sent[0]
                .replace(&format!("({child_id})"), "")
                .contains(shell_or_control),
            "{}",
            sent[0]
        );
    }
}

#[kg_test]
async fn a_child_end_under_a_parent_with_no_run_adds_no_run(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (parent, _parent_run) = started(&fixture, SLEEP, cx).await;
    let program = finishing(fixture.dir.path(), "finish");
    let (child_id, _child_run) = child(&fixture, &program, &parent, false, cx).await;
    fixture.workspace.update(cx, |workspace, _| {
        workspace.runs.remove(&parent);
    });
    wait_for_waiting(&child_id, 1, cx).await;
    assert!(
        !fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.runs.contains_key(&parent))
    );
}

#[test]
fn an_exit_or_a_failure_is_a_report_to_the_parent() {
    use crate::thread::notify::reports_end;
    let event = |kind: EventKind| {
        OpResult::Event(Some(Event {
            thread_id: ThreadId("thr_1".into()),
            seq: 1,
            at: Timestamp(0),
            kind,
        }))
    };
    assert!(reports_end(&event(EventKind::Exited {
        code: Some(1),
        signal: None,
    })));
    assert!(reports_end(&event(EventKind::Failed {
        error: Some("boom".into()),
    })));
    assert!(
        reports_end(&event(EventKind::TurnEnded {
            outcome: TurnOutcome::Failed,
            error: Some("usage limit reached".into()),
        })),
        "a chat agent's failed turn, a provider limit included, is a report"
    );
    assert!(!reports_end(&event(EventKind::TurnEnded {
        outcome: TurnOutcome::Interrupted,
        error: None,
    })));
    assert!(!reports_end(&event(EventKind::Idle)));
}

#[kg_test]
async fn a_second_line_waits_out_the_settle_time(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (parent, _parent_run) = started(&fixture, SLEEP, cx).await;
    let quick = finishing(fixture.dir.path(), "quick");
    let gate = fixture.dir.path().join("gate");
    let slow = script(
        fixture.dir.path(),
        "slow",
        &format!(
            "printf '\\033]0;\\342\\240\\213 working\\007'\nwhile [ ! -f '{}' ]; do sleep 0.05; done\nprintf '\\033]0;ready\\007'\nsleep 30",
            gate.display()
        ),
    );
    let (quick_id, _quick_run) = child(&fixture, &quick, &parent, false, cx).await;
    let (slow_id, _slow_run) = child(&fixture, &slow, &parent, false, cx).await;
    wait_for_waiting(&quick_id, 1, cx).await;
    let sent = sent_to(&parent, cx).await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    let first_line = cx.executor().now();
    std::fs::write(&gate, "").unwrap();
    let mut waited_at = None;
    let mut second_at = None;
    for _ in 0..800 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        let elapsed = cx.executor().now().duration_since(first_line);
        if waited_at.is_none() && waiting_count(&slow_id, cx).await == 1 {
            waited_at = Some(elapsed);
        }
        if sent_text(&events(&parent, cx).await).len() == 2 {
            second_at = Some(elapsed);
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let waited_at = waited_at.expect("the slow child never waited");
    let second_at = second_at.expect("the second line never came");
    assert!(
        waited_at < Duration::from_millis(1_900),
        "the slow child waited at {waited_at:?}, too late to test the hold"
    );
    assert!(
        second_at >= Duration::from_millis(1_900),
        "the second line came at {second_at:?}, before the 2 s settle time"
    );
}

#[kg_test]
async fn a_busy_parent_is_not_told_while_its_turn_is_open_or_busy(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let parent_program = script(
        fixture.dir.path(),
        "busy-parent",
        "printf '\\033]0;\\342\\240\\213 working\\007'\nsleep 30",
    );
    let (parent, _parent_run) = started(&fixture, &parent_program, cx).await;
    wait_until_busy(&fixture, &parent, cx);
    let now = cx.executor().now();
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace
                .threads
                .get_mut(&parent)
                .expect("thread")
                .turn
                .apply(crate::thread::turn_state::Signal::Ended, now);
        });
    });
    let program = finishing(fixture.dir.path(), "done");
    let (child_id, _child_run) = child(&fixture, &program, &parent, false, cx).await;
    wait_for_waiting(&child_id, 1, cx).await;
    for _ in 0..100 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
    let told = sent_text(&events(&parent, cx).await).len();
    assert_eq!(told, 0, "a busy parent was told");
}
