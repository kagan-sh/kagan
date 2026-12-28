use std::path::Path;
use std::sync::Arc;

use kg_domain::{
    Environment, EnvironmentId, EnvironmentProvider, EnvironmentStatus, EventKind, Link, Op,
    OpResult, ProgramOp, Project, ProjectId, ProjectKind, ProjectOp, SavedProgram, Thread,
    ThreadId, ThreadMark, ThreadNotify, ThreadStatus, Timestamp, Visibility,
};

use crate::runtime::tokio_runtime;
use crate::workspace::GRACE;
use crate::workspace::test_support::{TestWorkspace, open_test, reset};

struct Open {
    dir: tempfile::TempDir,
    workspace: TestWorkspace,
    project: ProjectId,
}

fn thread(id: &str, project: &ProjectId) -> Thread {
    Thread {
        id: ThreadId(id.into()),
        project_id: project.clone(),
        environment_id: None,
        title: id.into(),
        title_locked: false,
        provider: "claude-code".into(),
        link: Link::Terminal,
        status: ThreadStatus::Idle,
        visibility: Visibility::Visible,
        parent_thread_id: None,
        quiet: false,
        notify: ThreadNotify::Default,
        lifecycle_owner_thread_id: None,
        section_id: None,
        pinned: false,
        last_read_at: None,
        latest_attention_at: Timestamp(1),
        mark: ThreadMark::None,
        archived_at: None,
        created_at: Timestamp(1),
        updated_at: Timestamp(1),
    }
}

fn environment(id: &str, project: &ProjectId, status: EnvironmentStatus) -> Environment {
    Environment {
        id: EnvironmentId(id.into()),
        project_id: project.clone(),
        path: format!("/missing/{id}").into(),
        status,
        provider: EnvironmentProvider::Worktree,
        branch: None,
        base_branch: None,
        retire_at: None,
        error: None,
    }
}

fn open(seed: impl FnOnce(&mut kg_store::Store, &Path) + Send + 'static) -> Open {
    let dir = tempfile::tempdir().expect("tempdir");
    let project = ProjectId("project".into());
    let mut store = kg_store::Store::open(dir.path().join("kagan.sqlite3")).expect("store");
    store
        .put_project(&Project {
            id: project.clone(),
            kind: ProjectKind::Standard,
            name: "Project".into(),
            path: dir.path().to_path_buf(),
            git_remote_url: None,
            sort: 0,
            program: None,
        })
        .expect("project");
    seed(&mut store, dir.path());
    drop(store);
    let runtime = tokio_runtime();
    let workspace = futures::executor::block_on(open_test(
        dir.path().to_path_buf(),
        std::env::current_exe().expect("current exe"),
        Some(dir.path().join("kagan.sock").into_os_string()),
        runtime,
        |_| {},
    ))
    .expect("workspace opens");
    Open {
        dir,
        workspace,
        project,
    }
}

#[test]
fn sweep_due_ignores_idle_and_tracks_environment_transitions() {
    let open = open(|_, _| {});
    let at = Timestamp(100_000);
    assert!(
        !open
            .workspace
            .read_with(&(), |workspace, ()| workspace.sweep_due(at))
    );

    let id = EnvironmentId("env_1".into());
    let record = environment("env_1", &open.project, EnvironmentStatus::Ready);
    open.workspace.update(&mut (), |workspace, _cx| {
        workspace
            .environments
            .insert(id.clone(), crate::Environment { record });
    });
    assert!(
        open.workspace
            .read_with(&(), |workspace, ()| workspace.sweep_due(at))
    );

    let thread_id = ThreadId("thr_live".into());
    let mut live = thread("thr_live", &open.project);
    live.environment_id = Some(id.clone());
    open.workspace.update(&mut (), |workspace, _cx| {
        workspace
            .threads
            .insert(thread_id.clone(), crate::Thread::new(live));
    });
    assert!(
        !open
            .workspace
            .read_with(&(), |workspace, ()| workspace.sweep_due(at)),
        "a worktree used by a live thread with no pending retirement is idle"
    );

    open.workspace.update(&mut (), |workspace, _cx| {
        workspace
            .environments
            .get_mut(&id)
            .unwrap()
            .record
            .retire_at = Some(Timestamp(at.0 + GRACE));
    });
    assert!(
        open.workspace
            .read_with(&(), |workspace, ()| workspace.sweep_due(at))
    );

    open.workspace.update(&mut (), |workspace, _cx| {
        workspace.threads.remove(&thread_id);
    });
    assert!(
        !open
            .workspace
            .read_with(&(), |workspace, ()| workspace.sweep_due(at))
    );
    assert!(open.workspace.read_with(&(), |workspace, ()| {
        workspace.sweep_due(Timestamp(at.0 + GRACE))
    }));
    reset();
}

#[test]
fn sweep_due_tracks_archived_threads_that_still_hold_state() {
    let open = open(|_, _| {});
    let at = Timestamp(100_000);
    let mut old = thread("thr_old", &open.project);
    old.archived_at = Some(Timestamp(at.0 - GRACE));
    open.workspace.update(&mut (), |workspace, _cx| {
        workspace
            .threads
            .insert(old.id.clone(), crate::Thread::new(old.clone()));
        workspace.runs.entry(old.id.clone()).or_default();
    });
    assert!(
        !open
            .workspace
            .read_with(&(), |workspace, ()| workspace.sweep_due(at)),
        "an archived thread whose screen and extras were already released is idle"
    );

    let mut ended = old.clone();
    ended.status = ThreadStatus::Idle;
    let finished = kg_terminal::Finished::restore(80, 24, b"done").expect("finished screen");
    open.workspace.update(&mut (), |workspace, _cx| {
        workspace
            .threads
            .insert(ended.id.clone(), crate::Thread::new(ended.clone()));
        workspace.runs.entry(ended.id.clone()).or_default().shown =
            Some(crate::thread::Shown::Ended(finished));
    });
    assert!(
        open.workspace
            .read_with(&(), |workspace, ()| workspace.sweep_due(at)),
        "an archived thread that still holds an ended screen is due"
    );
    reset();
}

#[cfg(unix)]
#[test]
fn sweep_due_counts_an_archived_thread_with_open_extras() {
    let project = ProjectId("project".into());
    let seeded = project.clone();
    let id = ThreadId("thr_extra".into());
    let thread_id = id.clone();
    let open = open(move |store, dir| {
        let environment = Environment {
            path: dir.to_path_buf(),
            id: EnvironmentId("env_1".into()),
            project_id: seeded.clone(),
            status: EnvironmentStatus::Ready,
            provider: EnvironmentProvider::Worktree,
            branch: None,
            base_branch: None,
            retire_at: None,
            error: None,
        };
        store.put_environment(&environment).unwrap();
        let mut record = thread("thr_extra", &seeded);
        record.environment_id = Some(environment.id.clone());
        store.put_thread(&record).unwrap();
    });
    let handle = open.workspace.handle();
    let opened = handle.dispatch(Op::Thread(kg_domain::ThreadOp::Terminal(
        kg_domain::TerminalOp::New {
            id: thread_id.clone(),
        },
    )));
    assert!(matches!(
        futures::executor::block_on(opened),
        Ok(OpResult::Terminals(_))
    ));
    let at = Timestamp(100_000);
    open.workspace.update(&mut (), |workspace, _cx| {
        workspace
            .threads
            .get_mut(&thread_id)
            .unwrap()
            .record
            .archived_at = Some(Timestamp(at.0 - GRACE));
    });
    assert!(
        open.workspace
            .read_with(&(), |workspace, ()| workspace.sweep_due(at)),
        "an archived thread with an open extra terminal is due"
    );
    reset();
}

#[test]
fn a_thread_event_patches_an_unheld_snapshot_in_place() {
    let project = ProjectId("project".into());
    let seeded = project.clone();
    let open = open(move |store, _| {
        store.put_thread(&thread("thr_clock", &seeded)).unwrap();
    });
    let id = ThreadId("thr_clock".into());
    let before = open
        .workspace
        .read_with(&(), |workspace, ()| workspace.snapshot());
    let ptr = Arc::as_ptr(&before);
    let generation = before.generation;
    let updated = before
        .threads
        .iter()
        .find(|thread| thread.id == id)
        .unwrap()
        .updated_at;
    drop(before);

    let at = Timestamp(updated.0 + 5);
    let handle = open.workspace.handle();
    let id = id.clone();
    futures::executor::block_on(async {
        handle
            .events_at(id.clone(), at, vec![EventKind::Usage { used: 1, size: 2 }])
            .await
    })
    .unwrap();

    let after = open
        .workspace
        .read_with(&(), |workspace, ()| workspace.snapshot());
    assert_eq!(Arc::as_ptr(&after), ptr);
    assert_eq!(after.generation, generation + 1);
    assert_eq!(
        after
            .threads
            .iter()
            .find(|thread| thread.id == id)
            .unwrap()
            .updated_at,
        at
    );
    reset();
}

#[test]
fn event_writes_on_different_threads_do_not_hold_one_lock() {
    let project = ProjectId("project".into());
    let seeded = project.clone();
    let open = open(move |store, _| {
        store.put_thread(&thread("thr_a", &seeded)).unwrap();
        store.put_thread(&thread("thr_b", &seeded)).unwrap();
    });
    let handle = open.workspace.handle();
    let (release, held) = async_channel::bounded(1);
    let (reached, entered) = async_channel::bounded(1);
    handle
        .update(|workspace, _cx| {
            workspace
                .holds
                .insert(crate::workspace::Hold::EventSaved, held);
            workspace
                .hold_reached
                .insert(crate::workspace::Hold::EventSaved, reached);
        })
        .unwrap();
    let runtime = tokio_runtime();
    let first = {
        let handle = handle.clone();
        runtime.spawn(async move {
            handle
                .events(
                    ThreadId("thr_a".into()),
                    vec![EventKind::Usage { used: 1, size: 2 }],
                )
                .await
        })
    };
    futures::executor::block_on(entered.recv()).unwrap();
    handle
        .update(|workspace, _cx| {
            workspace.holds.remove(&crate::workspace::Hold::EventSaved);
            workspace
                .hold_reached
                .remove(&crate::workspace::Hold::EventSaved);
        })
        .unwrap();
    let (done_tx, done_rx) = async_channel::bounded(1);
    let second = {
        let handle = handle.clone();
        runtime.spawn(async move {
            let result = handle
                .events(
                    ThreadId("thr_b".into()),
                    vec![EventKind::Usage { used: 1, size: 2 }],
                )
                .await;
            let _ = done_tx.send(result.is_ok()).await;
            result
        })
    };
    let done = futures::executor::block_on(async {
        futures::future::select(Box::pin(second), Box::pin(done_rx.recv())).await
    });
    assert!(
        matches!(
            done,
            futures::future::Either::Left((Ok(()), _))
                | futures::future::Either::Right((Ok(true), _))
        ),
        "another thread's event write is not blocked by the held writer"
    );
    release.try_send(()).ok();
    futures::executor::block_on(first).unwrap();
    reset();
}

#[test]
fn refresh_reuses_unchanged_saved_icons_and_single_entities_patch_in_place() {
    let open = open(|store, dir| {
        let icon = dir.join("agent.svg");
        std::fs::write(&icon, "<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>").unwrap();
        store
            .upsert_saved_program(&SavedProgram {
                name: "Agent".into(),
                line: "claude --acp".into(),
                pinned: false,
                acp: true,
                icon: Some(icon),
            })
            .unwrap();
    });
    let icon = dunce::canonicalize(open.dir.path().join("agent.svg")).unwrap();
    let first = open
        .workspace
        .read_with(&(), |workspace, ()| workspace.saved_icon(&icon))
        .expect("icon loaded");
    let handle = open.workspace.handle();
    futures::executor::block_on(async { handle.refresh().await }).unwrap();
    let second = open
        .workspace
        .read_with(&(), |workspace, ()| workspace.saved_icon(&icon))
        .expect("icon loaded");
    assert!(
        Arc::ptr_eq(&first, &second),
        "an unchanged icon is reused across a refresh"
    );

    let handle = open.workspace.handle();
    let set_program = handle.dispatch(Op::Project(ProjectOp::SetProgram {
        id: open.project.clone(),
        program: Some("claude".into()),
    }));
    let OpResult::Project(saved) = futures::executor::block_on(set_program).unwrap() else {
        panic!("project");
    };
    assert_eq!(saved.program.as_deref(), Some("claude"));
    let saved = handle.dispatch(Op::Program(ProgramOp::Save {
        name: "Other".into(),
        line: "claude".into(),
        acp: true,
        icon: None,
    }));
    futures::executor::block_on(saved).unwrap();
    assert!(open.workspace.read_with(&(), |workspace, ()| {
        workspace
            .saved_programs
            .iter()
            .any(|program| program.name == "Other")
    }));
    reset();
}
