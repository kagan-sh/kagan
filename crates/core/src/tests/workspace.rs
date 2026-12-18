use gpui::TestAppContext;
use kg_domain::*;

use super::{Fixture, program, started};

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

#[cfg(unix)]
#[gpui::test]
async fn a_refresh_does_not_overwrite_a_thread_changed_while_it_loaded(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, _reap) = started(&fixture, r#"/bin/sh -c "sleep 30""#, cx).await;
    cx.run_until_parked();
    let this = fixture.workspace.downgrade();
    let refresh =
        cx.update(|cx| cx.spawn(async move |cx| crate::Workspace::refresh(&this, cx).await));
    for _ in 0..4 {
        assert!(cx.dispatcher.tick(false));
    }
    fixture.workspace.update(cx, |workspace, cx| {
        workspace
            .threads
            .get(&id)
            .unwrap()
            .update(cx, |thread, cx| {
                thread.record.status = ThreadStatus::Error;
                cx.notify();
            });
    });
    while !refresh.is_ready() {
        assert!(cx.dispatcher.tick(false));
    }
    refresh.await.unwrap();
    let status = fixture.workspace.read_with(cx, |workspace, cx| {
        workspace.threads.get(&id).unwrap().read(cx).record.status
    });
    assert_eq!(
        status,
        ThreadStatus::Error,
        "a refresh must not put back a status a thread already left"
    );
}
