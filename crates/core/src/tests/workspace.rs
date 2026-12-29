use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::kg_test;
use kg_domain::*;

use super::{Fixture, hold_refresh, idle_thread, program, release_refresh, run_in, started};
use crate::Workspace;

#[test]
fn a_data_dir_that_cannot_be_made_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("not-a-folder");
    std::fs::write(&file, "x").unwrap();
    let data_dir = file.join("kagan");
    let Err(error) = crate::workspace::open_data(&data_dir) else {
        panic!("opened");
    };
    let message = error.to_string();
    assert!(
        message.contains(&data_dir.display().to_string()),
        "{message}"
    );
}

#[test]
fn a_stop_waits_in_the_queue_and_a_run_does_not() {
    assert!(crate::dispatch::serialized(&Op::Thread(ThreadOp::Stop {
        id: ThreadId("thr_a".into()),
    })));
    let run = Run {
        environment: EnvironmentSpec::Worktree {
            base_branch: None,
            branch: None,
        },
        ..run_in(ProjectId("project".into()), "sh")
    };
    assert!(!crate::dispatch::serialized(&Op::Thread(ThreadOp::Run(
        Box::new(run)
    ))));
}

async fn load_thread(fixture: &Fixture, thread: kg_domain::Thread, cx: &mut TestAppContext) {
    let db = fixture.workspace.read_with(cx, |w, _| w.database.clone());
    db.call(move |store| store.put_thread(&thread))
        .await
        .unwrap();
    let this = fixture.workspace.downgrade();
    cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await))
        .await
        .unwrap();
}

fn store_ended_screen(
    store: &mut kg_store::Store,
    project: &ProjectId,
    id: &ThreadId,
    replay: Vec<u8>,
    screen_kept: bool,
) {
    let record = idle_thread(&id.0, project.clone());
    store.put_thread(&record).unwrap();
    let started = store
        .append_events(id, Timestamp(1), [EventKind::Started])
        .unwrap();
    store
        .append_events(
            id,
            Timestamp(2),
            [EventKind::Exited {
                code: Some(3),
                signal: None,
            }],
        )
        .unwrap();
    store
        .put_screen(&kg_store::ScreenRow {
            thread_id: id.clone(),
            started_seq: started[0].seq,
            cols: 80,
            rows: 24,
            replay,
            history_dropped: 0,
            screen_kept,
        })
        .unwrap();
}

#[kg_test]
async fn the_workspace_lists_the_thread_records_it_loaded(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let records = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.thread_records());
    assert!(records.iter().any(|record| record.id == id));
}

#[kg_test]
async fn a_refresh_does_not_overwrite_a_thread_changed_while_it_loaded(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let (release, entered) = hold_refresh(&fixture, cx);
    let this = fixture.workspace.downgrade();
    let refresh = cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await));
    entered.recv().await.unwrap();
    let exited = cx.update(|cx| {
        fixture
            .workspace
            .read(cx)
            .submit(crate::workspace::Request::Exited {
                thread_id: id.clone(),
                exit: kg_terminal::Exit::Code(3),
            })
    });
    exited.await.unwrap();
    release_refresh(&fixture, &release, cx);
    refresh.await.unwrap();
    let status = fixture.workspace.read_with(cx, |workspace, cx| {
        workspace.threads.get(&id).unwrap().read(cx).record.status
    });
    assert_eq!(
        status,
        ThreadStatus::Error,
        "a refresh must not put back a status a thread already left"
    );
    let ending = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.end_line(&id));
    assert!(
        ending.is_some(),
        "the ended run keeps its ending line across the stale refresh"
    );
}

#[kg_test]
async fn a_skipped_refresh_follows_up_with_the_new_title(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let (release, entered) = hold_refresh(&fixture, cx);
    let renaming = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Rename {
                id: id.clone(),
                title: "Renamed".into(),
            }),
            cx,
        )
    });
    entered.recv().await.unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    let this = fixture.workspace.downgrade();
    let event_id = id.clone();
    let event = cx.update(|cx| {
        cx.spawn(async move |cx| {
            Workspace::events(&this, event_id, vec![EventKind::Waiting], cx).await
        })
    });
    event.await.unwrap();
    release_refresh(&fixture, &release, cx);
    let OpResult::Thread(record) = renaming.await.unwrap() else {
        panic!("thread");
    };
    assert_eq!(record.title, "Renamed");
    let title = fixture.workspace.read_with(cx, |workspace, cx| {
        workspace
            .threads
            .get(&id)
            .unwrap()
            .read(cx)
            .record
            .title
            .clone()
    });
    assert_eq!(title, "Renamed");
}

#[kg_test]
async fn a_thread_created_and_deleted_during_a_load_is_not_resurrected(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let ghost = ThreadId("thr_ghost".into());
    let mut record = idle_thread("thr_ghost", fixture.project.clone());
    record.archived_at = Some(Timestamp(1));
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    store.put_thread(&record).unwrap();
    store
        .set_setting(kg_domain::prefs::DELETE_ARCHIVED, &serde_json::json!(true))
        .unwrap();
    drop(store);
    let (release, entered) = hold_refresh(&fixture, cx);
    let this = fixture.workspace.downgrade();
    let refresh = cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await));
    entered.recv().await.unwrap();
    let this = fixture.workspace.downgrade();
    let swept = cx.update(|cx| {
        cx.spawn(async move |_cx| {
            let handle = this.handle().expect("workspace open");
            crate::thread::archive::sweep_archived(&handle).await
        })
    });
    assert!(swept.await.unwrap());
    assert!(
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.thread(&ghost).is_none()),
        "the stored thread was not in the workspace map"
    );
    release_refresh(&fixture, &release, cx);
    refresh.await.unwrap();
    assert!(
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.thread(&ghost).is_none()),
        "a stale refresh must not resurrect a thread deleted during its load"
    );
}

#[kg_test]
async fn a_local_only_run_change_leaves_the_refresh_snapshot_valid(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let (release, entered) = hold_refresh(&fixture, cx);
    let this = fixture.workspace.downgrade();
    let refresh = cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await));
    entered.recv().await.unwrap();
    fixture.workspace.update(cx, |workspace, _| {
        workspace.run_mut(&id).size = Some((80, 24));
    });
    release.try_send(()).unwrap();
    let mut answered = false;
    for _ in 0..5 {
        cx.run_until_parked();
        if refresh.is_ready() {
            answered = true;
            break;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(10));
    }
    release_refresh(&fixture, &release, cx);
    refresh.await.unwrap();
    assert!(
        answered,
        "a local-only run change must not make the refresh load again"
    );
}

#[kg_test]
async fn applying_a_refresh_leaves_the_generation_alone(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let id = ThreadId("thr_ended".into());
    let mut store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    store_ended_screen(&mut store, &fixture.project, &id, Vec::new(), false);
    drop(store);
    let mut events = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.subscribe_events());
    let before_snapshot = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot());
    let before = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.refresh_generation());
    let this = fixture.workspace.downgrade();
    let refresh = cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await));
    refresh.await.unwrap();
    let after = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.refresh_generation());
    assert_eq!(
        before, after,
        "applying a loaded snapshot must not move the generation"
    );
    let after_snapshot = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot());
    assert!(!std::sync::Arc::ptr_eq(&before_snapshot, &after_snapshot));
    assert!(after_snapshot.generation > before_snapshot.generation);
    let crate::CoreEventItem::Event(changed) = events.recv().await else {
        panic!("expected a workspace change");
    };
    assert_eq!(
        changed.as_ref(),
        &crate::CoreEvent::WorkspaceChanged {
            generation: after_snapshot.generation
        }
    );
    let ending = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.end_line(&id));
    assert!(ending.is_some(), "the loaded ending was applied");
}

#[kg_test]
async fn a_refresh_waits_while_stale_and_converges_when_it_stops(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let (release, entered) = hold_refresh(&fixture, cx);
    let this = fixture.workspace.downgrade();
    let refresh = cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await));

    let mut bumps = 0;
    let mut released = false;
    for _ in 0..200 {
        cx.run_until_parked();
        assert!(
            !refresh.is_ready(),
            "a refresh answered while its loaded snapshot was stale"
        );
        if entered.try_recv().is_ok() {
            if bumps < 2 {
                if bumps == 1 {
                    let store =
                        kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
                    store.set_title(&id, "Fresh").unwrap();
                    drop(store);
                }
                cx.update(|cx| {
                    fixture
                        .workspace
                        .update(cx, |workspace, _| workspace.touch());
                });
                bumps += 1;
                release.try_send(()).unwrap();
            } else {
                release_refresh(&fixture, &release, cx);
                released = true;
                break;
            }
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    assert!(
        released,
        "the refresh never reached a load after activity stopped"
    );
    assert_eq!(bumps, 2, "the waiter outlived three stale loads");
    refresh.await.unwrap();
    let title = fixture.workspace.read_with(cx, |workspace, cx| {
        workspace.thread(&id).unwrap().read(cx).record.title.clone()
    });
    assert_eq!(title, "Fresh", "the fresh load applied on convergence");
}

#[kg_test]
async fn a_refresh_answers_waiters_when_generation_never_settles(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let (release, entered) = hold_refresh(&fixture, cx);
    let this = fixture.workspace.downgrade();
    let refresh = cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await));
    let mut stale = 0;
    let mut answered = false;
    for _ in 0..100 {
        cx.run_until_parked();
        if refresh.is_ready() {
            answered = true;
            break;
        }
        if entered.try_recv().is_ok() {
            cx.update(|cx| {
                fixture
                    .workspace
                    .update(cx, |workspace, _| workspace.touch());
            });
            release.try_send(()).ok();
            stale += 1;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
    }
    assert!(
        answered,
        "a refresh answered while stale activity never pauses"
    );
    assert!(
        (2..=3).contains(&stale),
        "the refresh must stop after a bounded number of stale loads, saw {stale}"
    );
    let error = refresh
        .await
        .expect_err("a refresh that never settles must not report success");
    assert!(error.to_string().contains("refreshed"), "{error}");
    release_refresh(&fixture, &release, cx);
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    store.set_title(&id, "Fresh").unwrap();
    drop(store);
    let this = fixture.workspace.downgrade();
    cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await))
        .await
        .unwrap();
    let title = fixture.workspace.read_with(cx, |workspace, cx| {
        workspace.thread(&id).unwrap().read(cx).record.title.clone()
    });
    assert_eq!(
        title, "Fresh",
        "a refresh after churn stops applies fresh state"
    );
}

#[kg_test]
async fn a_refresh_waiter_never_answers_a_discarded_load(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let (release, entered) = hold_refresh(&fixture, cx);
    let this = fixture.workspace.downgrade();
    let refresh = cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await));
    entered.recv().await.unwrap();
    cx.update(|cx| {
        fixture
            .workspace
            .update(cx, |workspace, _| workspace.touch());
    });
    release.try_send(()).ok();
    let mut reached = false;
    for _ in 0..20 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
        if entered.try_recv().is_ok() {
            reached = true;
            break;
        }
        assert!(
            !refresh.is_ready(),
            "a discarded load answered its refresh waiter"
        );
    }
    assert!(reached, "the stale load never retried");
    cx.update(|cx| {
        fixture
            .workspace
            .update(cx, |workspace, _| workspace.touch());
    });
    release.try_send(()).ok();
    for _ in 0..10 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        cx.run_until_parked();
    }
    assert!(
        !refresh.is_ready(),
        "a refresh waiter must wait for a fresh load that started after its request"
    );
    release_refresh(&fixture, &release, cx);
    refresh.await.unwrap();
    assert!(
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.thread(&id).is_some())
    );
}

#[kg_test]
async fn streaming_events_do_not_bump_refresh_generation(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let id = kg_domain::ThreadId("thr_stream".into());
    let mut thread = idle_thread(&id.0, fixture.project.clone());
    thread.link = kg_domain::Link::Acp;
    thread.status = kg_domain::ThreadStatus::Active;
    load_thread(&fixture, thread, cx).await;

    let before = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.refresh_generation());
    for kind in [
        kg_domain::EventKind::Message {
            role: kg_domain::Role::Agent,
            text: "chunk".into(),
            message_id: Some("m1".into()),
            origin: None,
            attachments: Vec::new(),
        },
        kg_domain::EventKind::Thought {
            text: "thinking".into(),
            message_id: Some("t1".into()),
        },
        kg_domain::EventKind::Tool(kg_domain::ToolCall::default()),
        kg_domain::EventKind::Usage {
            used: 10,
            size: 100,
        },
    ] {
        let this = fixture.workspace.downgrade();
        let id = id.clone();
        cx.update(|cx| {
            cx.spawn(async move |cx| Workspace::events(&this, id, vec![kind], cx).await)
        })
        .await
        .unwrap();
    }
    let after_stream = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.refresh_generation());
    assert_eq!(after_stream, before);

    let this = fixture.workspace.downgrade();
    cx.update(|cx| {
        cx.spawn(async move |cx| {
            Workspace::events(
                &this,
                id,
                vec![kg_domain::EventKind::TurnEnded {
                    outcome: kg_domain::TurnOutcome::Completed,
                    error: None,
                }],
                cx,
            )
            .await
        })
    })
    .await
    .unwrap();
    let after_end = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.refresh_generation());
    assert!(after_end > before);
}

#[kg_test]
async fn needs_count_matches_thread_indicator(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let db = fixture.workspace.read_with(cx, |w, _| w.database.clone());
    db.call(|store| {
        let mut active = idle_thread("thr_idle", kg_domain::ProjectId("project".into()));
        active.status = kg_domain::ThreadStatus::Idle;
        let mut archived = idle_thread("thr_arch", kg_domain::ProjectId("project".into()));
        archived.archived_at = Some(kg_domain::Timestamp(50));
        store.put_thread(&active)?;
        store.put_thread(&archived)?;
        Ok(())
    })
    .await
    .unwrap();
    let this = fixture.workspace.downgrade();
    cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await))
        .await
        .unwrap();

    let (fast, slow) = fixture.workspace.read_with(cx, |workspace, _cx| {
        let slow = workspace
            .sidebar()
            .threads
            .iter()
            .filter(|thread| {
                workspace.thread_indicator(thread) == kg_domain::ThreadIndicator::Needs
            })
            .count();
        (workspace.needs_count(), slow)
    });
    assert_eq!(fast, slow);
}

#[kg_test]
async fn a_snapshot_is_shared_until_the_generation_moves(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let first = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot());
    let second = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot());
    assert!(std::sync::Arc::ptr_eq(&first, &second));
    assert!(
        first
            .projects
            .iter()
            .any(|project| project.id == fixture.project)
    );
    let generation = first.generation;
    fixture
        .workspace
        .update(cx, |workspace, _| workspace.touch());
    let third = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot());
    assert!(!std::sync::Arc::ptr_eq(&second, &third));
    assert_eq!(third.generation, generation + 1);
}

#[kg_test]
async fn an_applied_refresh_invalidates_the_cached_snapshot(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let before = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot());
    assert!(before.threads.is_empty());
    let id = ThreadId("thr_loaded".into());
    let record = idle_thread(&id.0, fixture.project.clone());
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    store.put_thread(&record).unwrap();
    drop(store);
    let this = fixture.workspace.downgrade();
    cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await))
        .await
        .unwrap();
    let after = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot());
    assert!(!std::sync::Arc::ptr_eq(&before, &after));
    assert!(after.generation > before.generation);
    assert_eq!(after.threads.len(), 1);
    assert_eq!(after.threads[0].id, id);
}

#[kg_test]
async fn workspace_events_mirror_to_bus_subscribers(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    assert!(
        !fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.bus.has_subscribers())
    );
    let mut events = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.subscribe_events());
    assert!(
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.bus.has_subscribers())
    );
    let event = kg_domain::Event {
        thread_id: ThreadId("thr_mirror".into()),
        seq: 7,
        at: Timestamp(11),
        kind: EventKind::Usage { used: 1, size: 2 },
    };
    let thread_id = event.thread_id.clone();
    let project_id = fixture.project.clone();
    fixture.workspace.update(cx, |workspace, cx| {
        cx.emit(crate::WorkspaceEvent::Open);
        workspace.touch();
        cx.emit(crate::WorkspaceEvent::Changed);
        cx.emit(crate::WorkspaceEvent::Event {
            event: Box::new(event.clone()),
            project_id: project_id.clone(),
        });
        cx.emit(crate::WorkspaceEvent::Screen(thread_id.clone(), Some(2)));
    });
    let generation = fixture
        .workspace
        .read_with(cx, |workspace, _cx| workspace.snapshot().generation);
    let crate::CoreEventItem::Event(opened) = events.recv().await else {
        panic!("expected the mirrored open");
    };
    assert_eq!(
        opened.as_ref(),
        &crate::CoreEvent::Workspace(crate::WorkspaceEvent::Open)
    );
    let crate::CoreEventItem::Event(changed) = events.recv().await else {
        panic!("expected a workspace change");
    };
    assert_eq!(
        changed.as_ref(),
        &crate::CoreEvent::WorkspaceChanged { generation }
    );
    let crate::CoreEventItem::Event(thread_event) = events.recv().await else {
        panic!("expected a thread event");
    };
    assert_eq!(
        thread_event.as_ref(),
        &crate::CoreEvent::ThreadEvent {
            project_id,
            event: Box::new(event),
        }
    );
    let crate::CoreEventItem::Event(screen) = events.recv().await else {
        panic!("expected a screen change");
    };
    assert_eq!(
        screen.as_ref(),
        &crate::CoreEvent::ScreenDirty {
            thread_id,
            extra: Some(2),
        }
    );
}

#[kg_test]
async fn a_non_structural_thread_event_advances_the_snapshot_generation(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let id = ThreadId("thr_clock".into());
    let record = idle_thread(&id.0, fixture.project.clone());
    load_thread(&fixture, record, cx).await;
    let before = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot());
    let previous_at = before
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .unwrap()
        .updated_at;
    let refresh_before = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.refresh_generation());
    let mut events = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.subscribe_events());
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    let this = fixture.workspace.downgrade();
    let logged = id.clone();
    cx.update(|cx| {
        cx.spawn(async move |cx| {
            Workspace::events(
                &this,
                logged,
                vec![EventKind::Usage {
                    used: 10,
                    size: 100,
                }],
                cx,
            )
            .await
        })
    })
    .await
    .unwrap();
    let after = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot());
    let updated_at = after
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .unwrap()
        .updated_at;
    assert!(!std::sync::Arc::ptr_eq(&before, &after));
    assert!(after.generation > before.generation);
    assert!(updated_at > previous_at);
    assert_eq!(
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.refresh_generation()),
        refresh_before
    );
    let crate::CoreEventItem::Event(thread_event) = events.recv().await else {
        panic!("expected a thread event");
    };
    assert!(matches!(
        thread_event.as_ref(),
        crate::CoreEvent::ThreadEvent { .. }
    ));
    fixture
        .workspace
        .update(cx, |_, cx| cx.emit(crate::WorkspaceEvent::Changed));
    let crate::CoreEventItem::Event(changed) = events.recv().await else {
        panic!("expected a workspace change");
    };
    assert_eq!(
        changed.as_ref(),
        &crate::CoreEvent::WorkspaceChanged {
            generation: after.generation,
        }
    );
}

#[kg_test]
async fn standalone_approvals_are_readable_until_answered(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let before_ask = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot().generation);
    let asked = cx.update(|cx| {
        Workspace::ask_for_person(
            None,
            None,
            "Install plugin?".into(),
            Workspace::confirm_options("Install", crate::ConfirmRole::Primary),
            cx,
        )
    });
    cx.run_until_parked();
    let approvals = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.standalone_approvals());
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0].title, "Install plugin?");
    let before_answer = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot().generation);
    assert!(
        before_answer > before_ask,
        "asking the person advances the snapshot generation"
    );
    cx.update(|cx| Workspace::answer_standalone(approvals[0].id.clone(), "decline".into(), cx))
        .await
        .unwrap();
    assert_eq!(asked.await.unwrap(), "decline");
    assert!(
        fixture
            .workspace
            .read_with(cx, |workspace, _| workspace.standalone_approvals())
            .is_empty()
    );
    let after_answer = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot().generation);
    assert!(
        after_answer > before_answer,
        "answering a standalone approval advances the snapshot generation"
    );
}

#[kg_test]
async fn restoring_a_saved_screen_advances_the_snapshot_generation(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let id = ThreadId("thr_restore".into());
    let mut store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    store_ended_screen(
        &mut store,
        &fixture.project,
        &id,
        b"kept screen\n".to_vec(),
        true,
    );
    drop(store);
    let mut events = fixture
        .workspace
        .read_with(cx, |workspace, _| workspace.subscribe_events());
    let this = fixture.workspace.downgrade();
    cx.update(|cx| cx.spawn(async move |cx| Workspace::refresh(&this, cx).await))
        .await
        .unwrap();
    let crate::CoreEventItem::Event(first) = events.recv().await else {
        panic!("expected the applied refresh change");
    };
    let crate::CoreEventItem::Event(second) = events.recv().await else {
        panic!("expected the restored screen change");
    };
    let crate::CoreEvent::WorkspaceChanged {
        generation: applied,
    } = first.as_ref()
    else {
        panic!("the applied refresh announced a changed workspace");
    };
    let crate::CoreEvent::WorkspaceChanged {
        generation: restored,
    } = second.as_ref()
    else {
        panic!("the restored screen announced a changed workspace");
    };
    assert!(
        restored > applied,
        "restoring a screen advances the generation past the applied load"
    );
}
