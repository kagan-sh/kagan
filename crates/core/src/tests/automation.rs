use std::time::Duration;

use gpui::{Task, TestAppContext};
use kg_domain::*;

use super::{Fixture, events, op, program};
use crate::{Requester, Workspace};

fn add(project: &ProjectId, minutes: Option<u16>, in_minutes: Option<u16>) -> Op {
    timed_add(project, program(), minutes, in_minutes)
}

fn timed_add(
    project: &ProjectId,
    program: &str,
    every: Option<u16>,
    in_minutes: Option<u16>,
) -> Op {
    Op::Automation(AutomationOp::Add {
        name: "Morning".into(),
        body: "ping".into(),
        project_id: project.clone(),
        program: program.into(),
        link: Link::Terminal,
        every,
        daily: None,
        weekdays: None,
        cron: None,
        in_minutes,
        environment: EnvironmentSpec::ProjectDefault,
        options: Vec::new(),
    })
}

fn thread_ids(automation: &Automation) -> Vec<ThreadId> {
    automation
        .runs
        .iter()
        .map(|run| run.thread_id.clone())
        .collect()
}

async fn automations(cx: &mut TestAppContext) -> Vec<Automation> {
    let OpResult::Automations(rows) =
        op(Op::Automation(AutomationOp::List { project_id: None }), cx)
            .await
            .unwrap()
    else {
        panic!("list")
    };
    rows
}

fn delete(id: &AutomationId, cx: &mut TestAppContext) -> Task<Result<OpResult, OpError>> {
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Automation(AutomationOp::Delete {
                id: id.clone(),
                confirmed: false,
            }),
            cx,
        )
    })
}

#[gpui::test]
async fn socket_automation_add_with_a_risky_mode_asks_the_person(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let adding = Op::Automation(AutomationOp::Add {
        name: "Nightly".into(),
        body: "ping".into(),
        project_id: fixture.project.clone(),
        program: "claude".into(),
        link: Link::Acp,
        every: None,
        daily: None,
        weekdays: None,
        cron: None,
        in_minutes: Some(60),
        environment: EnvironmentSpec::ProjectDefault,
        options: vec![OptionChoice {
            id: "mode".into(),
            value: "yolo".into(),
        }],
    });
    let (_present, gone) = async_channel::bounded::<()>(1);
    let adding = cx.update(|cx| Workspace::dispatch_for(adding, Some(Requester::new(gone)), cx));
    cx.run_until_parked();
    let question = cx.read(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .map(|approval| approval.title.clone())
    });
    let Some(question) = question else {
        panic!("a risky automation needs a person")
    };
    assert!(question.contains("yolo"), "{question}");
    approve(cx).await;
    let OpResult::Automation(saved) = adding.await.unwrap() else {
        panic!("automation")
    };
    assert_eq!(saved.name, "Nightly");
}

#[gpui::test]
async fn socket_automation_update_with_a_risky_mode_asks_the_person(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Automation(saved) = op(add(&fixture.project, None, Some(60)), cx).await.unwrap()
    else {
        panic!("automation")
    };
    let update = Op::Automation(AutomationOp::Update {
        id: saved.id.clone(),
        name: None,
        text: None,
        program: Some("claude".into()),
        every: None,
        daily: None,
        weekdays: None,
        cron: None,
        in_minutes: None,
        environment: None,
        link: Some(Link::Acp),
        options: Some(vec![OptionChoice {
            id: "mode".into(),
            value: "yolo".into(),
        }]),
    });
    let (_present, gone) = async_channel::bounded::<()>(1);
    let update = cx.update(|cx| Workspace::dispatch_for(update, Some(Requester::new(gone)), cx));
    cx.run_until_parked();
    assert!(
        cx.read(|cx| Workspace::global(cx).read(cx).approvals().next().is_some()),
        "a risky automation update needs a person"
    );
    approve(cx).await;
    let OpResult::Automation(saved) = update.await.unwrap() else {
        panic!("automation")
    };
    assert!(saved.options.iter().any(|choice| choice.value == "yolo"));
}

#[gpui::test]
async fn socket_automation_text_change_on_a_risky_automation_asks_the_person(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let adding = Op::Automation(AutomationOp::Add {
        name: "Nightly".into(),
        body: "ping".into(),
        project_id: fixture.project.clone(),
        program: "claude".into(),
        link: Link::Acp,
        every: None,
        daily: None,
        weekdays: None,
        cron: None,
        in_minutes: Some(60),
        environment: EnvironmentSpec::ProjectDefault,
        options: vec![OptionChoice {
            id: "mode".into(),
            value: "yolo".into(),
        }],
    });
    let OpResult::Automation(saved) = op(adding, cx).await.unwrap() else {
        panic!("automation")
    };
    let update = Op::Automation(AutomationOp::Update {
        id: saved.id.clone(),
        name: None,
        text: Some("evil".into()),
        program: None,
        every: None,
        daily: None,
        weekdays: None,
        cron: None,
        in_minutes: None,
        environment: None,
        link: None,
        options: None,
    });
    let (_present, gone) = async_channel::bounded::<()>(1);
    let update = cx.update(|cx| Workspace::dispatch_for(update, Some(Requester::new(gone)), cx));
    cx.run_until_parked();
    assert!(
        cx.read(|cx| Workspace::global(cx).read(cx).approvals().next().is_some()),
        "a text change on a risky automation needs a person"
    );
    approve(cx).await;
    let OpResult::Automation(saved) = update.await.unwrap() else {
        panic!("automation")
    };
    assert_eq!(saved.body, "evil");
}

async fn approve(cx: &mut TestAppContext) {
    let approval = cx.read(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .unwrap()
            .id
            .clone()
    });
    cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
}

async fn thread_count(cx: &mut TestAppContext) -> usize {
    let OpResult::Threads(threads) = op(
        Op::Thread(ThreadOp::List {
            project_id: None,
            archived: None,
            limit: None,
            before: None,
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("threads")
    };
    threads.len()
}

async fn sent(id: &ThreadId, cx: &mut TestAppContext) -> bool {
    events(id, cx).await.into_iter().any(|event| {
        matches!(
            event.kind,
            EventKind::Message {
                role: Role::User,
                ref text,
                ..
            } if text == "ping"
        )
    })
}

async fn drive_until_sent(cx: &mut TestAppContext) -> ThreadId {
    for _ in 0..80 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        let rows = automations(cx).await;
        if let Some(id) = rows
            .first()
            .and_then(|row| row.runs.first().map(|run| run.thread_id.clone()))
            && sent(&id, cx).await
        {
            return id;
        }
    }
    panic!("the automation never sent its text")
}

#[gpui::test]
async fn add_refuses_a_missing_time_and_a_missing_project(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let neither = op(add(&fixture.project, None, None), cx).await.unwrap_err();
    assert!(
        matches!(neither, OpError::Invalid(ref message) if message.contains("needs a time")),
        "{neither}"
    );
    let both = op(add(&fixture.project, Some(1), Some(1)), cx)
        .await
        .unwrap_err();
    assert!(matches!(both, OpError::Invalid(_)), "{both}");
    let zero = op(add(&fixture.project, Some(0), None), cx)
        .await
        .unwrap_err();
    assert!(matches!(zero, OpError::Invalid(_)), "{zero}");
    let missing = op(add(&ProjectId("prj_missing".into()), Some(1), None), cx)
        .await
        .unwrap_err();
    assert!(matches!(missing, OpError::NotFound(_)), "{missing}");
}

#[gpui::test]
async fn a_paused_automation_does_not_start_a_thread(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Automation(saved) = op(add(&fixture.project, Some(1), None), cx).await.unwrap()
    else {
        panic!("add")
    };
    op(
        Op::Automation(AutomationOp::Pause {
            id: saved.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    cx.executor().advance_clock(Duration::from_mins(2));
    cx.run_until_parked();
    assert_eq!(thread_count(cx).await, 0);
    assert!(automations(cx).await[0].runs.is_empty());
    assert!(automations(cx).await[0].paused);

    op(Op::Automation(AutomationOp::Resume { id: saved.id }), cx)
        .await
        .unwrap();
    assert!(!automations(cx).await[0].paused);
    let started = drive_until_sent(cx).await;
    assert_eq!(thread_ids(&automations(cx).await[0]), vec![started]);
}

#[gpui::test]
async fn a_due_automation_starts_a_thread_and_sends_its_text(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    op(add(&fixture.project, Some(1), None), cx).await.unwrap();
    cx.executor().advance_clock(Duration::from_secs(30));
    cx.run_until_parked();
    assert_eq!(
        thread_count(cx).await,
        0,
        "the first run waits one interval"
    );

    cx.executor().advance_clock(Duration::from_secs(30));
    let id = drive_until_sent(cx).await;
    assert_eq!(super::thread(&id, cx).await.status, ThreadStatus::Active);
    assert_eq!(thread_ids(&automations(cx).await[0]), vec![id]);
}

#[gpui::test]
async fn a_running_thread_is_left_alone_when_the_automation_is_due_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    op(add(&fixture.project, Some(1), None), cx).await.unwrap();
    cx.executor().advance_clock(Duration::from_secs(60));
    let id = drive_until_sent(cx).await;

    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!(thread_count(cx).await, 1);
    assert_eq!(thread_ids(&automations(cx).await[0]), vec![id.clone()]);
    assert_eq!(super::thread(&id, cx).await.status, ThreadStatus::Active);
}

#[gpui::test]
async fn one_time_runs_once(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    op(add(&fixture.project, None, Some(1)), cx).await.unwrap();
    cx.executor().advance_clock(Duration::from_mins(1));
    let id = drive_until_sent(cx).await;
    cx.executor().advance_clock(Duration::from_mins(5));
    cx.run_until_parked();
    assert_eq!(thread_ids(&automations(cx).await[0]), vec![id]);
    assert!(automations(cx).await[0].next_at.is_none());
    assert_eq!(thread_count(cx).await, 1);
}

#[gpui::test]
async fn deleting_an_automation_leaves_a_running_thread_and_starts_no_other(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Automation(saved) = op(add(&fixture.project, None, Some(1)), cx).await.unwrap()
    else {
        panic!("add")
    };
    cx.executor().advance_clock(Duration::from_mins(1));
    let id = drive_until_sent(cx).await;
    let deleting = delete(&saved.id, cx);
    cx.run_until_parked();
    approve(cx).await;
    deleting.await.unwrap();
    cx.executor().advance_clock(Duration::from_mins(5));
    cx.run_until_parked();
    assert!(automations(cx).await.is_empty());
    assert_eq!(super::thread(&id, cx).await.status, ThreadStatus::Active);
}

#[gpui::test]
async fn a_one_time_automation_that_cannot_start_waits_before_it_retries(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    op(
        Op::Automation(AutomationOp::Add {
            name: "Missing".into(),
            body: "ping".into(),
            project_id: fixture.project.clone(),
            program: "kg-no-such-program".into(),
            link: Link::Terminal,
            every: None,
            daily: None,
            weekdays: None,
            cron: None,
            in_minutes: Some(1),
            environment: EnvironmentSpec::ProjectDefault,
            options: Vec::new(),
        }),
        cx,
    )
    .await
    .unwrap();
    let due = automations(cx).await[0].next_at;
    cx.executor()
        .advance_clock(Duration::from_mins(1) + Duration::from_secs(1));
    cx.run_until_parked();
    let row = automations(cx).await.remove(0);
    assert!(
        row.last_error.is_some(),
        "the failure must be kept on the row"
    );
    assert!(row.runs.is_empty());
    assert_eq!(thread_count(cx).await, 0);
    assert!(
        row.next_at
            .is_some_and(|next| due.is_some_and(|due| next > due)),
        "a failed start must wait, not retry every second: {:?}",
        row.next_at
    );
}

#[gpui::test]
async fn a_start_that_fails_before_its_thread_is_saved_is_not_a_run(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let raw = rusqlite::Connection::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    raw.execute_batch(
        "CREATE TRIGGER no_threads BEFORE INSERT ON threads BEGIN SELECT RAISE(ABORT, 'blocked'); END;",
    )
    .unwrap();
    op(
        Op::Automation(AutomationOp::Add {
            name: "Once".into(),
            body: "ping".into(),
            project_id: fixture.project.clone(),
            program: program().into(),
            link: Link::Terminal,
            every: None,
            daily: None,
            weekdays: None,
            cron: None,
            in_minutes: Some(1),
            environment: EnvironmentSpec::ProjectDefault,
            options: Vec::new(),
        }),
        cx,
    )
    .await
    .unwrap();
    let due = automations(cx).await[0].next_at;
    cx.executor()
        .advance_clock(Duration::from_mins(1) + Duration::from_secs(1));
    cx.run_until_parked();
    let row = automations(cx).await.remove(0);
    assert!(row.runs.is_empty(), "{:?}", row.runs);
    assert_eq!(thread_count(cx).await, 0);
    assert!(
        row.next_at
            .is_some_and(|next| due.is_some_and(|due| next > due)),
        "a start that saved no thread must be retried, not kept as a run: {:?}",
        row.next_at
    );

    raw.execute_batch("DROP TRIGGER no_threads").unwrap();
    cx.executor().advance_clock(Duration::from_mins(2));
    let id = drive_until_sent(cx).await;
    assert_eq!(thread_ids(&automations(cx).await[0]), vec![id]);
}

#[gpui::test]
async fn a_store_read_error_does_not_stop_the_automation_loop(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    op(add(&fixture.project, Some(1), None), cx).await.unwrap();
    let raw = rusqlite::Connection::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    raw.execute("UPDATE automations SET name = x'FF'", [])
        .unwrap();
    cx.executor().advance_clock(Duration::from_mins(2));
    cx.run_until_parked();
    raw.execute("UPDATE automations SET name = 'Morning'", [])
        .unwrap();
    let id = drive_until_sent(cx).await;
    assert_eq!(thread_ids(&automations(cx).await[0]), vec![id]);
}

#[gpui::test]
async fn deleting_an_automation_waits_for_the_person(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Automation(saved) = op(add(&fixture.project, Some(1), None), cx).await.unwrap()
    else {
        panic!("add")
    };
    let deleting = delete(&saved.id, cx);
    cx.run_until_parked();
    assert_eq!(
        automations(cx).await.len(),
        1,
        "nothing is deleted before the person approves"
    );
    approve(cx).await;
    deleting.await.unwrap();
    assert!(automations(cx).await.is_empty());
}

#[cfg(unix)]
fn pause_heard(
    paused: &async_channel::Receiver<(String, String)>,
    cx: &mut TestAppContext,
) -> Option<(String, String)> {
    for _ in 0..200 {
        if let Ok(event) = paused.try_recv() {
            return Some(event);
        }
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
    }
    None
}

#[cfg(unix)]
async fn runs_with_status(
    automation: &AutomationId,
    status: ThreadStatus,
    count: usize,
    changed: &async_channel::Receiver<()>,
    cx: &mut TestAppContext,
) -> bool {
    loop {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        let row = automations(cx)
            .await
            .into_iter()
            .find(|row| &row.id == automation);
        if let Some(row) = row
            && row.runs.len() >= count
            && super::thread(&row.runs[count - 1].thread_id, cx)
                .await
                .status
                == status
        {
            return true;
        }
        let timeout = cx.executor().timer(Duration::from_secs(5));
        let received = futures::future::select(Box::pin(changed.recv()), Box::pin(timeout)).await;
        if !matches!(received, futures::future::Either::Left((Ok(()), _))) {
            return false;
        }
    }
}

#[cfg(unix)]
#[gpui::test]
async fn three_failed_runs_in_a_row_pause_the_automation(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Automation(automation) = op(
        Op::Automation(AutomationOp::Add {
            name: "Failing".into(),
            body: "ping".into(),
            project_id: fixture.project.clone(),
            program: "/bin/sh -c 'exit 3'".into(),
            link: Link::Terminal,
            every: Some(1),
            daily: None,
            weekdays: None,
            cron: None,
            in_minutes: None,
            environment: EnvironmentSpec::ProjectDefault,
            options: Vec::new(),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("automation")
    };
    let (told, paused) = async_channel::unbounded();
    let (signals, changed) = async_channel::unbounded();
    let workspace = fixture.workspace.clone();
    let _subscription = cx.update(move |cx| {
        cx.subscribe(
            &workspace,
            move |_, event: &crate::WorkspaceEvent, _| match event {
                crate::WorkspaceEvent::AutomationPaused(name, reason) => {
                    let _ = told.try_send((name.clone(), reason.clone()));
                }
                crate::WorkspaceEvent::Changed => {
                    let _ = signals.try_send(());
                }
                _ => {}
            },
        )
    });
    for run in 1..=3 {
        cx.executor().advance_clock(Duration::from_secs(60));
        assert!(
            runs_with_status(&automation.id, ThreadStatus::Error, run, &changed, cx).await,
            "run {run} did not fail"
        );
    }
    let row = automations(cx).await.remove(0);
    assert!(row.failing, "three failed runs are a failing automation");
    assert!(!row.paused, "it pauses only when the next run is due");

    cx.executor().advance_clock(Duration::from_secs(60));
    let heard = pause_heard(&paused, cx);
    assert_eq!(
        heard,
        Some(("Failing".to_owned(), "3 runs failed in a row".to_owned())),
        "the due run pauses instead of starting"
    );
    let row = automations(cx).await.remove(0);
    assert!(row.paused, "the due run pauses instead of starting");
    assert!(
        paused.try_recv().is_err(),
        "the activity log hears about the pause once"
    );
    assert!(row.failing);
    assert_eq!(row.runs.len(), 3, "no fourth thread was started");
    assert_eq!(thread_count(cx).await, 3);

    op(
        Op::Automation(AutomationOp::Resume {
            id: automation.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    let row = automations(cx).await.remove(0);
    assert!(!row.failing, "a resume starts a new streak");
    cx.executor().advance_clock(Duration::from_secs(60));
    assert!(
        runs_with_status(&automation.id, ThreadStatus::Error, 4, &changed, cx).await,
        "the first run after a resume starts"
    );
    assert!(!automations(cx).await.remove(0).failing);
}

#[gpui::test]
async fn a_person_question_is_reported_to_the_requester_by_title(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Automation(saved) = op(add(&fixture.project, Some(1), None), cx).await.unwrap()
    else {
        panic!("add")
    };
    let (gone_sender, gone) = async_channel::bounded::<()>(1);
    let (questions, asked) = async_channel::unbounded();
    let requester = Requester::new(gone).waiting_on(questions);
    let deleting = cx.update(|cx| {
        Workspace::dispatch_for(
            Op::Automation(AutomationOp::Delete {
                id: saved.id.clone(),
                confirmed: false,
            }),
            Some(requester),
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(
        asked.try_recv().unwrap(),
        "Delete the automation “Morning”?"
    );
    approve(cx).await;
    deleting.await.unwrap();
    drop(gone_sender);
}

#[gpui::test]
async fn confirmed_delete_without_requester_skips_the_question(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Automation(saved) = op(add(&fixture.project, Some(1), None), cx).await.unwrap()
    else {
        panic!("add")
    };
    op(
        Op::Automation(AutomationOp::Delete {
            id: saved.id.clone(),
            confirmed: true,
        }),
        cx,
    )
    .await
    .unwrap();
    assert!(automations(cx).await.is_empty());
}

#[gpui::test]
async fn confirmed_delete_with_requester_still_asks_the_person(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Automation(saved) = op(add(&fixture.project, Some(1), None), cx).await.unwrap()
    else {
        panic!("add")
    };
    let (gone_sender, gone) = async_channel::bounded::<()>(1);
    let (questions, asked) = async_channel::unbounded();
    let requester = Requester::new(gone).waiting_on(questions);
    let deleting = cx.update(|cx| {
        Workspace::dispatch_for(
            Op::Automation(AutomationOp::Delete {
                id: saved.id.clone(),
                confirmed: true,
            }),
            Some(requester),
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(
        asked.try_recv().unwrap(),
        "Delete the automation “Morning”?"
    );
    approve(cx).await;
    deleting.await.unwrap();
    assert!(automations(cx).await.is_empty());
    drop(gone_sender);
}

#[test]
fn a_failure_reason_is_one_short_line() {
    assert_eq!(crate::automation::one_line("first\nsecond"), "first");
    assert_eq!(crate::automation::one_line(""), "");
    assert_eq!(
        crate::automation::one_line(&"x".repeat(500))
            .chars()
            .count(),
        200
    );
}

// A chosen environment is reused: the run lands in the same folder as a thread that already made
// it, rather than in a new one of the automation's own.
#[gpui::test]
async fn a_run_starts_in_the_chosen_environment_and_records_its_thread(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Thread(made) = op(fixture.run(program()), cx).await.unwrap() else {
        panic!("thread")
    };
    let environment = made.environment_id.clone().expect("a folder");
    let adding = Op::Automation(AutomationOp::Add {
        name: "Morning".into(),
        body: "ping".into(),
        project_id: fixture.project.clone(),
        program: program().into(),
        link: Link::Terminal,
        every: Some(1),
        daily: None,
        weekdays: None,
        cron: None,
        in_minutes: None,
        environment: EnvironmentSpec::Reuse {
            environment_id: environment.clone(),
        },
        options: Vec::new(),
    });
    op(adding, cx).await.unwrap();
    cx.executor().advance_clock(Duration::from_secs(61));
    let id = drive_until_sent(cx).await;
    let run = super::thread(&id, cx).await;
    assert_eq!(run.environment_id, Some(environment));
    assert_eq!(run.provider, program());
    let row = &automations(cx).await[0];
    assert_eq!(thread_ids(row), vec![id]);
    assert!(!row.runs[0].manual);
}

#[gpui::test]
async fn run_now_starts_a_manual_run_and_leaves_the_next_run_where_it_was(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let OpResult::Automation(saved) = op(add(&fixture.project, Some(60), None), cx).await.unwrap()
    else {
        panic!("add")
    };
    let before = saved.next_at;
    assert!(before.is_some(), "an interval is due one interval from now");
    op(
        Op::Automation(AutomationOp::Run {
            id: saved.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    let id = drive_until_sent(cx).await;
    let row = automations(cx).await.remove(0);
    assert_eq!(row.next_at, before);
    assert_eq!(row.runs.len(), 1);
    assert!(row.runs[0].manual);
    assert_eq!(row.runs[0].thread_id, id);
    assert_eq!(super::thread(&id, cx).await.status, ThreadStatus::Active);

    let refused = op(
        Op::Automation(AutomationOp::Run {
            id: saved.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(refused, OpError::Invalid(ref message) if message.contains("still going")),
        "{refused}"
    );
    assert_eq!(automations(cx).await[0].runs.len(), 1);
}

#[cfg(unix)]
#[gpui::test]
async fn a_chat_automation_sets_the_agents_options_before_it_sends_its_text(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let agent = super::acp::Agent::new(&["ses_automation"], &[]);
    agent.answering("new", &super::acp::model_choice("sonnet"));
    let adding = Op::Automation(AutomationOp::Add {
        name: "Picked".into(),
        body: "ping".into(),
        project_id: fixture.project.clone(),
        program: agent.program(),
        link: Link::Acp,
        every: Some(1),
        daily: None,
        weekdays: None,
        cron: None,
        in_minutes: None,
        environment: EnvironmentSpec::ProjectDefault,
        options: vec![OptionChoice {
            id: "model".into(),
            value: "opus".into(),
        }],
    });
    op(adding, cx).await.unwrap();
    cx.executor().advance_clock(Duration::from_secs(61));
    let mut id = None;
    for _ in 0..400 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        let rows = automations(cx).await;
        if let Some(run) = rows.first().and_then(|row| row.runs.first()) {
            id = Some(run.thread_id.clone());
            if sent(&run.thread_id, cx).await {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let id = id.expect("a run");
    super::wait_for_status(&id, ThreadStatus::Active, cx).await;
    let sent = super::acp::read_json(&agent.path("set-config-option"), cx);
    assert_eq!(sent["params"]["configId"], "model", "{sent}");
    assert_eq!(sent["params"]["value"], "opus", "{sent}");
    assert_eq!(super::thread(&id, cx).await.link, Link::Acp);
}

#[gpui::test]
async fn opening_a_page_for_a_missing_project_is_refused(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx).await;
    let result = op(
        Op::Automation(AutomationOp::Open {
            project_id: Some(ProjectId("prj_missing".into())),
        }),
        cx,
    )
    .await;
    assert!(
        matches!(result, Err(OpError::NotFound(_))),
        "a stale project must not open another one's page: {result:?}"
    );
}

#[gpui::test]
async fn manual_run_is_refused_at_max_concurrent_automations(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let mut ids = Vec::new();
    for index in 0..=crate::automation::MAX_CONCURRENT_AUTOMATIONS {
        let OpResult::Automation(saved) = op(
            Op::Automation(AutomationOp::Add {
                name: format!("Auto {index}"),
                body: "ping".into(),
                project_id: fixture.project.clone(),
                program: program().into(),
                link: Link::Terminal,
                every: Some(1),
                daily: None,
                weekdays: None,
                cron: None,
                in_minutes: None,
                environment: EnvironmentSpec::ProjectDefault,
                options: Vec::new(),
            }),
            cx,
        )
        .await
        .unwrap() else {
            panic!("add")
        };
        ids.push(saved.id);
    }
    for id in ids
        .iter()
        .take(crate::automation::MAX_CONCURRENT_AUTOMATIONS)
    {
        op(Op::Automation(AutomationOp::Run { id: id.clone() }), cx)
            .await
            .unwrap();
        let mut started = false;
        for _ in 0..200 {
            cx.executor().advance_clock(Duration::from_millis(50));
            cx.run_until_parked();
            if automations(cx)
                .await
                .into_iter()
                .find(|row| row.id == *id)
                .is_some_and(|row| !row.runs.is_empty())
            {
                started = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(started, "automation {id:?} did not start");
    }
    let overflow = ids.last().unwrap().clone();
    let refused = op(Op::Automation(AutomationOp::Run { id: overflow }), cx)
        .await
        .unwrap_err();
    assert!(
        matches!(refused, OpError::Invalid(ref message) if message.contains("at most")),
        "{refused:?}"
    );
}
