use gpui::TestAppContext;
use kg_domain::*;

use super::{Fixture, hold_refresh, idle_thread, program, release_refresh, started};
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
    assert!(!crate::dispatch::serialized(&Op::Thread(ThreadOp::Run(
        Box::new(Run {
            link: kg_domain::Link::Terminal,
            project_id: ProjectId("project".into()),
            program: "sh".into(),
            title: None,
            environment: EnvironmentSpec::Worktree {
                base_branch: None,
                branch: None,
            },
            visibility: None,
            parent_thread_id: None,
            quiet: false,
            lifecycle_owner_thread_id: None,
            options: Vec::new(),
            prompt: None,
            prompt_file: None,
            metadata: None,
        }),
    ))));
}

#[gpui::test]
async fn the_workspace_lists_the_thread_records_it_loaded(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    let records = fixture
        .workspace
        .read_with(cx, crate::Workspace::thread_records);
    assert!(records.iter().any(|record| record.id == id));
}

#[gpui::test]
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

#[gpui::test]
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

#[gpui::test]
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
        cx.spawn(async move |cx| crate::thread::archive::sweep_archived(&this, cx).await)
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
