use crate::Workspace;
use crate::lifecycle::recovery::resume_threads;
pub(super) use crate::tests::acp_common::{
    Agent, answer_question, count, dispatch_edit_sent, edit_sent, failed, fork_agent, holding,
    image_attachment, kagan_said, pending_once, rows, run_fake_agent, said, seconds, send, started,
    turn, under, user_rows, users, wait_for_first_turn, wait_for_points, wait_for_turn,
    wait_for_users, waiting, write_initialize,
};
#[cfg(unix)]
pub(super) use crate::tests::acp_common::{model_choice, steer_text};
use crate::tests::test_support::{TestAppContext, kg_test};
use kg_domain::*;
use serde_json::{Value, json};

use super::{
    Fixture, agent_said, assert_quit_leaves_the_turn, drive, ended, finish_quit, kinds_of, op,
    outcome, program, stop, stop_and_wait, thread, wait_for, wait_for_status, wake_shown,
};

#[test]
fn fake_agent() {
    run_fake_agent();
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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
        let _ = cx.executor().tick();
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
async fn a_failure_after_the_rewind_is_reported_as_after_the_rewind(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let agent = fork_agent(&["ses_rewind_fail"], &[turn(&["first"], "end_turn")]);
    let id = started(&fixture, &agent, cx).await;
    send(&id, "one", cx).await;
    wait_for(&id, |kinds| ended(kinds, TurnOutcome::Completed), cx).await;
    wait_for_points(&fixture, &id, cx);
    let edit = user_rows(&id, cx).await[0].0;
    let db = fixture.dir.path().join("kagan.sqlite3");
    kg_store::Store::open(&db)
        .unwrap()
        .test_execute_batch(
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
    kg_store::Store::open(&db)
        .unwrap()
        .test_execute_batch("DROP TRIGGER fail_started")
        .unwrap();
    stop(&id, cx).await;
}

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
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

#[kg_test]
async fn a_new_run_forgets_the_saved_screen_of_the_last_one(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = super::started(&fixture, program(), cx).await;
    fixture.workspace.update(cx, |workspace, _| {
        workspace.run_mut(&id).saved = true;
    });
    stop_and_wait(&id, cx).await;
    op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap();

    let saved = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.runs[&id].saved);
    assert!(!saved);
}
