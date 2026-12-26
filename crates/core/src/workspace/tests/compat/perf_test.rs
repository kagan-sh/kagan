use std::path::Path;
use std::sync::Arc;

use gpui::TestAppContext;
use kg_domain::{
    Environment, EnvironmentId, EnvironmentOp, EnvironmentProvider, EnvironmentStatus, EventKind,
    Link, Op, OpResult, ProgramOp, Project, ProjectId, ProjectKind, ProjectOp, SavedProgram,
    Thread, ThreadId, ThreadMark, ThreadNotify, ThreadStatus, Timestamp, Visibility,
};

use crate::workspace::GRACE;

use super::{TestWorkspace, open_test, pumped, reset};

struct Open {
    dir: tempfile::TempDir,
    workspace: TestWorkspace,
    project: ProjectId,
}

async fn open(
    cx: &mut TestAppContext,
    seed: impl FnOnce(&mut kg_store::Store, &Path) + Send + 'static,
) -> Open {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap_or_else(|error| panic!("tempdir: {error}"));
    let project = ProjectId("project".into());
    let mut store = kg_store::Store::open(dir.path().join("kagan.sqlite3"))
        .unwrap_or_else(|error| panic!("store: {error}"));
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
        .unwrap_or_else(|error| panic!("project: {error}"));
    seed(&mut store, dir.path());
    drop(store);
    let runtime = crate::test_runtime!(
        gpui,
        cx.background_executor.clone(),
        cx.foreground_executor.to_send()
    );
    let workspace = open_test(
        dir.path().to_path_buf(),
        std::env::current_exe().unwrap_or_else(|error| panic!("current exe: {error}")),
        Some(dir.path().join("kagan.sock").into_os_string()),
        runtime,
        |_| {},
    )
    .await
    .unwrap_or_else(|error| panic!("workspace: {error}"));
    Open {
        dir,
        workspace,
        project,
    }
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

#[gpui::test]
async fn sweep_due_ignores_idle_and_tracks_environment_transitions(cx: &mut TestAppContext) {
    let open = open(cx, |_, _| {}).await;
    let at = Timestamp(100_000);
    assert!(
        !open
            .workspace
            .read_with(cx, |workspace, _| workspace.sweep_due(at))
    );

    let id = EnvironmentId("env_1".into());
    let record = environment("env_1", &open.project, EnvironmentStatus::Ready);
    open.workspace.update(cx, |workspace, _| {
        workspace
            .environments
            .insert(id.clone(), crate::Environment { record });
    });
    assert!(
        open.workspace
            .read_with(cx, |workspace, _| workspace.sweep_due(at))
    );

    let thread_id = ThreadId("thr_live".into());
    let mut live = thread("thr_live", &open.project);
    live.environment_id = Some(id.clone());
    open.workspace.update(cx, |workspace, _| {
        workspace
            .threads
            .insert(thread_id.clone(), crate::Thread::new(live));
    });
    assert!(
        !open
            .workspace
            .read_with(cx, |workspace, _| workspace.sweep_due(at)),
        "a worktree used by a live thread with no pending retirement is idle"
    );

    open.workspace.update(cx, |workspace, _| {
        workspace
            .environments
            .get_mut(&id)
            .unwrap()
            .record
            .retire_at = Some(Timestamp(at.0 + GRACE));
    });
    assert!(
        open.workspace
            .read_with(cx, |workspace, _| workspace.sweep_due(at))
    );

    open.workspace.update(cx, |workspace, _| {
        workspace.threads.remove(&thread_id);
    });
    assert!(
        !open
            .workspace
            .read_with(cx, |workspace, _| workspace.sweep_due(at))
    );
    assert!(open.workspace.read_with(cx, |workspace, _| {
        workspace.sweep_due(Timestamp(at.0 + GRACE))
    }));
    reset();
}

#[gpui::test]
async fn sweep_due_tracks_archived_threads_that_still_hold_state(cx: &mut TestAppContext) {
    let open = open(cx, |_, _| {}).await;
    let at = Timestamp(100_000);
    let mut old = thread("thr_old", &open.project);
    old.archived_at = Some(Timestamp(at.0 - GRACE));
    open.workspace.update(cx, |workspace, _| {
        workspace
            .threads
            .insert(old.id.clone(), crate::Thread::new(old.clone()));
        workspace.runs.entry(old.id.clone()).or_default();
    });
    assert!(
        !open
            .workspace
            .read_with(cx, |workspace, _| workspace.sweep_due(at)),
        "an archived thread whose screen and extras were already released is idle"
    );

    let mut ended = old.clone();
    ended.status = ThreadStatus::Idle;
    let finished = kg_terminal::Finished::restore(80, 24, b"done").expect("finished screen");
    open.workspace.update(cx, |workspace, _| {
        workspace
            .threads
            .insert(ended.id.clone(), crate::Thread::new(ended.clone()));
        workspace.runs.entry(ended.id.clone()).or_default().shown =
            Some(crate::thread::Shown::Ended(finished));
    });
    assert!(
        open.workspace
            .read_with(cx, |workspace, _| workspace.sweep_due(at)),
        "an archived thread that still holds an ended screen is due"
    );
    open.workspace.update(cx, |workspace, _| {
        workspace.runs.clear();
        workspace.threads.remove(&ended.id);
    });

    let mut running = old.clone();
    running.status = ThreadStatus::Active;
    open.workspace.update(cx, |workspace, _| {
        workspace
            .threads
            .insert(running.id.clone(), crate::Thread::new(running.clone()));
    });
    assert!(
        open.workspace
            .read_with(cx, |workspace, _| workspace.sweep_due(at)),
        "an archived thread whose program is still running is due"
    );

    let marked = Timestamp(1_000);
    open.workspace.update(cx, |workspace, _| {
        assert!(workspace.archive_purge_due(marked));
        workspace.mark_archive_purge(marked);
        assert!(!workspace.archive_purge_due(Timestamp(marked.0 + 59_999)));
        assert!(workspace.archive_purge_due(Timestamp(marked.0 + 60_000)));
    });
    reset();
}

#[cfg(unix)]
#[gpui::test]
async fn sweep_due_counts_an_archived_thread_with_open_extras(cx: &mut TestAppContext) {
    let project = ProjectId("project".into());
    let seeded = project.clone();
    let id = ThreadId("thr_extra".into());
    let thread_id = id.clone();
    let open = open(cx, move |store, dir| {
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
    })
    .await;
    let handle = open.workspace.handle();
    let opened = pumped(handle.dispatch(Op::Thread(kg_domain::ThreadOp::Terminal(
        kg_domain::TerminalOp::New {
            id: thread_id.clone(),
        },
    ))));
    assert!(matches!(opened.await, Ok(OpResult::Terminals(_))));
    let at = Timestamp(100_000);
    open.workspace.update(cx, |workspace, _| {
        workspace
            .threads
            .get_mut(&thread_id)
            .unwrap()
            .record
            .archived_at = Some(Timestamp(at.0 - GRACE));
    });
    assert!(
        open.workspace
            .read_with(cx, |workspace, _| workspace.sweep_due(at)),
        "an archived thread with an open extra terminal is due"
    );
    reset();
}

#[gpui::test]
async fn a_thread_event_patches_an_unheld_snapshot_in_place(cx: &mut TestAppContext) {
    let project = ProjectId("project".into());
    let seeded = project.clone();
    let open = open(cx, move |store, _| {
        store.put_thread(&thread("thr_clock", &seeded)).unwrap();
    })
    .await;
    let id = ThreadId("thr_clock".into());
    let before = open
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot());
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
    let logged = {
        let id = id.clone();
        cx.update(|cx| {
            cx.spawn(async move |_| {
                handle
                    .events_at(id, at, vec![EventKind::Usage { used: 1, size: 2 }])
                    .await
            })
        })
    };
    logged.await.unwrap();

    let after = open
        .workspace
        .read_with(cx, |workspace, _| workspace.snapshot());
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

#[gpui::test]
async fn event_writes_on_different_threads_do_not_hold_one_lock(cx: &mut TestAppContext) {
    let project = ProjectId("project".into());
    let seeded = project.clone();
    let open = open(cx, move |store, _| {
        store.put_thread(&thread("thr_a", &seeded)).unwrap();
        store.put_thread(&thread("thr_b", &seeded)).unwrap();
    })
    .await;
    let handle = open.workspace.handle();
    let (release, held) = async_channel::bounded(1);
    let (reached, entered) = async_channel::bounded(1);
    handle
        .update(|workspace, _| {
            workspace
                .holds
                .insert(crate::workspace::Hold::EventSaved, held);
            workspace
                .hold_reached
                .insert(crate::workspace::Hold::EventSaved, reached);
        })
        .unwrap();
    let first = {
        let handle = handle.clone();
        cx.update(|cx| {
            cx.spawn(async move |_| {
                handle
                    .events(
                        ThreadId("thr_a".into()),
                        vec![EventKind::Usage { used: 1, size: 2 }],
                    )
                    .await
            })
        })
    };
    entered.recv().await.unwrap();
    handle
        .update(|workspace, _| {
            workspace.holds.remove(&crate::workspace::Hold::EventSaved);
            workspace
                .hold_reached
                .remove(&crate::workspace::Hold::EventSaved);
        })
        .unwrap();
    let (done_tx, done_rx) = async_channel::bounded(1);
    let second = {
        let handle = handle.clone();
        cx.update(|cx| {
            cx.spawn(async move |_| {
                let result = handle
                    .events(
                        ThreadId("thr_b".into()),
                        vec![EventKind::Usage { used: 1, size: 2 }],
                    )
                    .await;
                let _ = done_tx.send(result.is_ok()).await;
                result
            })
        })
    };
    cx.run_until_parked();
    assert_eq!(
        done_rx.try_recv(),
        Ok(true),
        "another thread's event write is not blocked by the held writer"
    );
    release.send(()).await.unwrap();
    first.await.unwrap();
    second.await.unwrap();
    reset();
}

#[gpui::test]
async fn refresh_reuses_unchanged_saved_icons(cx: &mut TestAppContext) {
    let open = open(cx, |store, dir| {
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
    })
    .await;
    let icon = dunce::canonicalize(open.dir.path().join("agent.svg")).unwrap();
    let first = open
        .workspace
        .read_with(cx, |workspace, _| workspace.saved_icon(&icon))
        .expect("icon loaded");
    let handle = open.workspace.handle();
    let refreshed = cx.update(|cx| cx.spawn(async move |_| handle.refresh().await));
    refreshed.await.unwrap();
    let second = open
        .workspace
        .read_with(cx, |workspace, _| workspace.saved_icon(&icon))
        .expect("icon loaded");
    assert!(
        Arc::ptr_eq(&first, &second),
        "an unchanged icon is reused across a refresh"
    );
    reset();
}

#[gpui::test]
async fn single_entity_ops_patch_workspace_without_a_full_refresh(cx: &mut TestAppContext) {
    let project = ProjectId("project".into());
    let seeded = project.clone();
    let open = open(cx, move |store, _| {
        let record = environment("env_1", &seeded, EnvironmentStatus::Destroyed);
        store.put_environment(&record).unwrap();
    })
    .await;
    let before = open
        .workspace
        .read_with(cx, |workspace, _| workspace.refresh.calls);
    let handle = open.workspace.handle();

    let set_program = pumped(handle.dispatch(Op::Project(ProjectOp::SetProgram {
        id: open.project.clone(),
        program: Some("claude".into()),
    })));
    let OpResult::Project(saved) = set_program.await.unwrap() else {
        panic!("project");
    };
    assert_eq!(saved.program.as_deref(), Some("claude"));
    assert_eq!(
        open.workspace
            .read_with(cx, |workspace, _| workspace.refresh.calls),
        before
    );
    assert_eq!(
        open.workspace.read_with(cx, |workspace, _| {
            workspace
                .projects
                .get(&open.project)
                .unwrap()
                .record
                .program
                .clone()
        }),
        Some("claude".into())
    );

    let env_id = EnvironmentId("env_1".into());
    let set_base = pumped(handle.dispatch(Op::Environment(EnvironmentOp::SetBase {
        id: env_id.clone(),
        base: "main".into(),
    })));
    let OpResult::Environment(updated) = set_base.await.unwrap() else {
        panic!("environment");
    };
    assert_eq!(updated.base_branch.as_deref(), Some("main"));
    assert_eq!(
        open.workspace.read_with(cx, |workspace, _| {
            workspace
                .environments
                .get(&env_id)
                .unwrap()
                .record
                .base_branch
                .clone()
        }),
        Some("main".into())
    );
    assert_eq!(
        open.workspace
            .read_with(cx, |workspace, _| workspace.refresh.calls),
        before
    );

    let saved = pumped(handle.dispatch(Op::Program(ProgramOp::Save {
        name: "Agent".into(),
        line: "claude --acp".into(),
        acp: true,
        icon: None,
    })));
    saved.await.unwrap();
    assert!(open.workspace.read_with(cx, |workspace, _| {
        workspace
            .saved_programs
            .iter()
            .any(|program| program.name == "Agent")
    }));
    assert_eq!(
        open.workspace
            .read_with(cx, |workspace, _| workspace.refresh.calls),
        before
    );
    reset();
}
