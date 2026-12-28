use crate::tests::test_support::TestAppContext;
use crate::tests::test_support::kg_test;
use kg_domain::*;

use crate::Workspace;

#[cfg(unix)]
use super::stopped_worktree;
#[cfg(unix)]
use super::wait_until_settled;
use super::{
    Fixture, answer_approve, dispatch_delete, environment_of, expect_project, expect_thread,
    git_in, hold_removal, op, pending_delete, program, run_in, run_self, started, started_personal,
    stop, thread, wait_until_gone,
};
#[cfg(unix)]
use super::{
    archive, empty_repo, hold_run, remove_project, repo_dir, slow_git_status, stop_and_wait,
    unarchive, worktree_run,
};

#[kg_test]
async fn adding_a_folder_makes_one_project(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let folder = fixture.dir.path().join("site");
    std::fs::create_dir(&folder).unwrap();
    let add = |path: std::path::PathBuf| Op::Project(ProjectOp::Add { path });

    let project = expect_project(add(folder.clone()), cx).await;
    assert_eq!(project.name, "site");
    assert_eq!(project.kind, ProjectKind::Standard);
    assert_eq!(project.path, dunce::canonicalize(&folder).unwrap());
    assert!(cx.read(|cx| fixture.workspace.read(cx).project(&project.id).is_some()));

    let again = op(add(folder.clone()), cx).await.unwrap_err();
    assert!(matches!(again, OpError::Invalid(_)), "{again}");
    let file = folder.join("notes.txt");
    std::fs::write(&file, "").unwrap();
    let not_folder = op(add(file), cx).await.unwrap_err();
    assert!(matches!(not_folder, OpError::Invalid(_)), "{not_folder}");
    let missing = op(add(folder.join("gone")), cx).await.unwrap_err();
    assert!(matches!(missing, OpError::Invalid(_)), "{missing}");
    let long = op(add(folder.join("a".repeat(300))), cx).await.unwrap_err();
    assert_eq!(long.to_string(), "the project path is too long");
}

#[kg_test]
async fn adding_a_repo_records_its_origin_url_without_credentials(cx: &mut TestAppContext) {
    if std::env::var_os("KAGAN_SSH_REWRITE_TEST").is_none() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("gitconfig");
        std::fs::write(
            &config,
            "[url \"https://github.com/\"]\n\tinsteadOf = git@github.com:\n",
        )
        .unwrap();
        let config = config.to_string_lossy().into_owned();
        run_self(
            "tests::project::adding_a_repo_records_its_origin_url_without_credentials",
            &[
                ("KAGAN_SSH_REWRITE_TEST", "1"),
                ("GIT_CONFIG_GLOBAL", config.as_str()),
                ("GIT_CONFIG_NOSYSTEM", "1"),
            ],
            &[],
        );
        return;
    }
    let fixture = Fixture::new(cx).await;
    let cases = [
        (
            "https://github.com/example/repo.git",
            "https://github.com/example/repo.git",
        ),
        (
            "https://user:token@github.com/example/repo.git",
            "https://github.com/example/repo.git",
        ),
        (
            "git@github.com:example/app.git",
            "git@github.com:example/app.git",
        ),
        (
            "ssh://git:secret@host:2222/org/repo.git",
            "ssh://git@host:2222/org/repo.git",
        ),
        (
            "ssh://git@host:2222/org/repo.git",
            "ssh://git@host:2222/org/repo.git",
        ),
        (
            "git://user@host/org/repo.git",
            "git://user@host/org/repo.git",
        ),
    ];
    for (index, (origin, stored)) in cases.into_iter().enumerate() {
        let folder = fixture.dir.path().join(format!("repo{index}"));
        std::fs::create_dir(&folder).unwrap();
        git_in(&folder, &["init"]);
        git_in(&folder, &["remote", "add", "origin", origin]);
        let project = expect_project(Op::Project(ProjectOp::Add { path: folder }), cx).await;
        assert_eq!(project.git_remote_url.as_deref(), Some(stored), "{origin}");
    }
}

#[kg_test]
async fn personal_is_last_in_both_sidebars(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let zebra = fixture.dir.path().join("Zebra");
    std::fs::create_dir(&zebra).unwrap();
    op(Op::Project(ProjectOp::Add { path: zebra }), cx)
        .await
        .unwrap();
    let OpResult::Sidebar(from_op) = op(Op::Sidebar, cx).await.unwrap() else {
        panic!("sidebar")
    };
    let OpResult::Projects(from_list) = op(Op::Project(ProjectOp::List), cx).await.unwrap() else {
        panic!("projects")
    };
    let from_workspace = cx.read(|cx| fixture.workspace.read(cx).sidebar(cx));
    for projects in [from_op.projects, from_list, from_workspace.projects] {
        let names: Vec<_> = projects
            .iter()
            .map(|project| project.name.as_str())
            .collect();
        assert_eq!(names, ["Project", "Zebra", "Personal"]);
        assert_eq!(
            projects.last().map(|project| project.kind),
            Some(ProjectKind::Personal)
        );
    }
}

#[kg_test]
async fn reorder_moves_a_standard_project_and_keeps_personal_last(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let zebra = fixture.dir.path().join("Zebra");
    std::fs::create_dir(&zebra).unwrap();
    let zebra = expect_project(Op::Project(ProjectOp::Add { path: zebra }), cx).await;
    op(
        Op::Project(ProjectOp::Reorder {
            id: zebra.id.clone(),
            before: Some(fixture.project.clone()),
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Sidebar(sidebar) = op(Op::Sidebar, cx).await.unwrap() else {
        panic!("sidebar")
    };
    let names: Vec<_> = sidebar
        .projects
        .iter()
        .map(|project| project.name.as_str())
        .collect();
    assert_eq!(names, ["Zebra", "Project", "Personal"]);
    let refused = op(
        Op::Project(ProjectOp::Reorder {
            id: ProjectId("personal".into()),
            before: None,
        }),
        cx,
    )
    .await;
    assert!(matches!(refused, Err(OpError::Invalid(_))), "{refused:?}");
}

#[kg_test]
async fn a_project_cannot_be_added_to_a_folder_that_is_being_removed(cx: &mut TestAppContext) {
    let fixture = Fixture::personal(cx).await;
    let (thread, environment_id) = started_personal(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
    let release = hold_removal(&fixture, cx);
    let deleting = dispatch_delete(&thread, cx);
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    deleting.await.unwrap();
    assert!(folder.exists());
    let error = op(
        Op::Project(ProjectOp::Add {
            path: folder.clone(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("being removed"), "{error}");
    release.try_send(()).unwrap();
    wait_until_gone(&folder, cx);
}

#[kg_test]
async fn a_project_in_a_personal_folder_keeps_it_when_its_thread_is_deleted(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::personal(cx).await;
    let (thread, environment_id) = started_personal(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
    let note = folder.join("valuable-note.txt");
    std::fs::write(&note, "keep me").unwrap();
    let linked = folder.clone();
    let fixture = fixture
        .restart(cx, |store| {
            store
                .put_project(&Project {
                    id: ProjectId("linked".into()),
                    kind: ProjectKind::Standard,
                    name: "Linked".into(),
                    path: linked,
                    git_remote_url: None,
                    sort: 0,
                    program: None,
                })
                .unwrap();
        })
        .await;
    op(
        Op::Thread(ThreadOp::Run(Box::new(Run {
            title: Some("linked".into()),
            ..run_in(ProjectId("linked".into()), program())
        }))),
        cx,
    )
    .await
    .unwrap();
    let deleting = dispatch_delete(&thread, cx);
    cx.run_until_parked();
    let (approval, question) = pending_delete(cx);
    assert!(!question.contains("permanently"), "{question}");
    answer_approve(approval, cx).await;
    deleting.await.unwrap();
    assert_eq!(std::fs::read_to_string(&note).unwrap(), "keep me");
    drop(fixture);
}

#[kg_test]
async fn remove_project_asks_and_keeps_the_folder(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let folder = fixture.dir.path().join("keep.txt");
    std::fs::write(&folder, "keep").unwrap();
    let remove = || {
        Op::Project(ProjectOp::Remove {
            id: fixture.project.clone(),
        })
    };
    let cancel = cx.update(|cx| Workspace::dispatch(remove(), cx));
    cx.run_until_parked();
    let (approval, question) = pending_delete(cx);
    assert!(
        question.contains("Project")
            && !question.contains("0 threads")
            && question.contains("The folder stays on disk."),
        "{question}"
    );
    cx.update(|cx| Workspace::answer_standalone(approval, "decline".into(), cx))
        .await
        .unwrap();
    assert!(cancel.await.is_err());
    assert!(
        op(
            Op::Project(ProjectOp::Get {
                id: fixture.project.clone()
            }),
            cx
        )
        .await
        .is_ok()
    );
    let confirm = cx.update(|cx| Workspace::dispatch(remove(), cx));
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    confirm.await.unwrap();
    assert!(folder.exists());
    assert!(
        op(
            Op::Project(ProjectOp::Get {
                id: fixture.project.clone()
            }),
            cx
        )
        .await
        .is_err()
    );
    assert!(cx.read(|cx| {
        fixture
            .workspace
            .read(cx)
            .project(&fixture.project)
            .is_none()
    }));
}

#[kg_test]
async fn a_serialized_request_runs_while_a_removal_waits_for_a_person(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let remove = Op::Project(ProjectOp::Remove {
        id: fixture.project.clone(),
    });
    assert!(!crate::dispatch::serialized(&remove));
    let preference = Op::Preference(PreferenceOp::Set {
        key: "density".into(),
        value: serde_json::json!("default"),
    });
    assert!(crate::dispatch::serialized(&preference));
    let removing = cx.update(|cx| Workspace::dispatch(remove, cx));
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);

    // The queue is one request wide: a handler that awaited this answer would hold every
    // `kg` command until the person answered.
    assert!(op(Op::Sidebar, cx).await.is_ok());
    assert!(op(preference, cx).await.is_ok());

    cx.update(|cx| Workspace::answer_standalone(approval, "decline".into(), cx))
        .await
        .unwrap();
    assert!(removing.await.is_err());
}

#[kg_test]
async fn a_stopped_command_takes_its_project_removal_question_with_it(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let remove = |requester| {
        let op = Op::Project(ProjectOp::Remove {
            id: fixture.project.clone(),
        });
        move |cx: &mut TestAppContext| Workspace::dispatch_for(op, Some(requester), cx)
    };
    let project = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            Workspace::dispatch(
                Op::Project(ProjectOp::Get {
                    id: fixture.project.clone(),
                }),
                cx,
            )
        })
    };
    let approvals =
        |cx: &TestAppContext| cx.read(|cx| Workspace::global(cx).read(cx).approvals().count());

    let (present, gone) = async_channel::bounded::<()>(1);
    let removing = cx.update(remove(crate::Requester::new(gone)));
    cx.run_until_parked();
    assert_eq!(approvals(cx), 1);
    drop(present);
    cx.run_until_parked();
    assert_eq!(
        approvals(cx),
        0,
        "the card stayed after its command stopped"
    );
    assert!(removing.await.is_err());
    assert!(project(cx).await.is_ok());

    let opened = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let _opens = {
        let opened = opened.clone();
        fixture.workspace.handle().subscribe(move |event| {
            if matches!(event, crate::WorkspaceEvent::Open) {
                opened.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        })
    };
    let (present, gone) = async_channel::bounded::<()>(1);
    let removing = cx.update(remove(crate::Requester::new(gone)));
    drop(present);
    cx.run_until_parked();
    assert_eq!(
        opened.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a card was raised for a command already gone"
    );
    assert!(removing.await.is_err());
    assert!(project(cx).await.is_ok());

    let (_present, gone) = async_channel::bounded::<()>(1);
    let removing = cx.update(remove(crate::Requester::new(gone)));
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    removing.await.unwrap();
    assert!(project(cx).await.is_err());
}

#[kg_test]
async fn remove_project_refuses_personal_and_running_programs(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (thread_id, _reap) = started(&fixture, program(), cx).await;
    let error = op(
        Op::Project(ProjectOp::Remove {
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
    let error = op(
        Op::Project(ProjectOp::Remove {
            id: ProjectId("personal".into()),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("Personal"), "{error}");
    assert_eq!(thread(&thread_id, cx).await.status, ThreadStatus::Active);
}

#[kg_test]
async fn remove_project_is_refused_while_a_moved_thread_runs_in_its_folder(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let folder = fixture.dir.path().join("Target");
    std::fs::create_dir(&folder).unwrap();
    let target = expect_project(Op::Project(ProjectOp::Add { path: folder }), cx).await;
    let started = expect_thread(fixture.run(program()), cx).await;
    op(
        Op::Thread(ThreadOp::Move {
            id: started.id.clone(),
            project_id: target.id,
        }),
        cx,
    )
    .await
    .unwrap();
    let refused = op(
        Op::Project(ProjectOp::Remove {
            id: fixture.project.clone(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(refused, OpError::Invalid(ref message) if message.contains("move it back")),
        "{refused}"
    );
    stop(&started.id, cx).await;
}

#[cfg(unix)]
#[kg_test]
async fn remove_project_is_allowed_once_a_moved_threads_folder_is_retired(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let started = expect_thread(worktree_run(&fixture, Some("moved"), None), cx).await;
    let environment = started.environment_id.clone().expect("worktree");
    let folder = fixture.dir.path().join("Target");
    std::fs::create_dir(&folder).unwrap();
    let target = expect_project(Op::Project(ProjectOp::Add { path: folder }), cx).await;
    op(
        Op::Thread(ThreadOp::Move {
            id: started.id.clone(),
            project_id: target.id,
        }),
        cx,
    )
    .await
    .unwrap();
    stop_and_wait(&started.id, cx).await;
    archive(&started.id, cx).await;
    let fixture = fixture
        .restart(cx, |store| {
            let mut folder = store.environment(&environment).unwrap().unwrap();
            folder.status = EnvironmentStatus::Destroyed;
            folder.retire_at = Some(Timestamp(0));
            store.put_environment(&folder).unwrap();
        })
        .await;
    wait_until_settled(cx);
    let removing = remove_project(&fixture, cx);
    cx.run_until_parked();
    let asked = cx.read(|cx| Workspace::global(cx).read(cx).approvals().count());
    assert_eq!(asked, 1, "removing the project asks once");
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    removing.await.unwrap();
    assert!(repo.exists());
}

#[cfg(unix)]
#[kg_test]
async fn remove_project_removes_worktrees_and_archived_threads(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let started = expect_thread(worktree_run(&fixture, Some("notes"), None), cx).await;
    let folder = environment_of(started.environment_id.as_ref().unwrap(), cx)
        .await
        .path;
    stop_and_wait(&started.id, cx).await;
    archive(&started.id, cx).await;
    let removing = remove_project(&fixture, cx);
    cx.run_until_parked();
    let (approval, question) = pending_delete(cx);
    assert!(question.contains("and its thread"), "{question}");
    answer_approve(approval, cx).await;
    removing.await.unwrap();
    wait_until_gone(&folder, cx);
    wait_until_settled(cx);
    assert!(repo.exists());
    assert!(
        op(Op::Thread(ThreadOp::Get { id: started.id }), cx)
            .await
            .is_err(),
        "the removed project's thread is gone"
    );
}

#[cfg(unix)]
#[kg_test]
async fn remove_project_reports_a_worktree_git_keeps(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let started = expect_thread(worktree_run(&fixture, Some("dirty"), None), cx).await;
    let folder = environment_of(started.environment_id.as_ref().unwrap(), cx)
        .await
        .path;
    std::fs::write(folder.join("valuable.txt"), "keep").unwrap();
    stop_and_wait(&started.id, cx).await;
    let removing = remove_project(&fixture, cx);
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    let OpResult::Warnings(warnings) = removing.await.unwrap() else {
        panic!("warnings")
    };
    let text = warnings.join("; ");
    assert!(text.contains("valuable.txt"), "{warnings:?}");
    assert!(
        text.contains(&format!("git worktree remove {}", folder.display())),
        "{warnings:?}"
    );
    assert!(!text.contains("remove the worktree again"), "{warnings:?}");
    assert!(folder.join("valuable.txt").exists());
    assert!(
        op(Op::Thread(ThreadOp::Get { id: started.id }), cx)
            .await
            .is_err()
    );
}

#[cfg(unix)]
#[kg_test]
async fn a_slow_project_removal_does_not_hold_other_requests(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let started = expect_thread(worktree_run(&fixture, Some("slow"), None), cx).await;
    let folder = environment_of(started.environment_id.as_ref().unwrap(), cx)
        .await
        .path;
    std::fs::write(folder.join("valuable.txt"), "keep").unwrap();
    stop_and_wait(&started.id, cx).await;
    let marker = repo.join("status.marker");
    let done = repo.join("status.done");
    let release = repo.join("status.release");
    let script = slow_git_status(&repo, &marker, &done, &release);
    crate::host::git::set_program(&folder, "git", Some(script));
    let removing = remove_project(&fixture, cx);
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    let mut started_status = false;
    for _ in 0..400 {
        cx.run_until_parked();
        if marker.exists() {
            started_status = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(started_status, "the refusal status never started");
    op(
        Op::Preference(PreferenceOp::Set {
            key: "density".into(),
            value: serde_json::json!("default"),
        }),
        cx,
    )
    .await
    .unwrap();
    assert!(!done.exists(), "the request queue waited for git status");
    assert!(
        op(
            Op::Project(ProjectOp::Get {
                id: fixture.project.clone()
            }),
            cx
        )
        .await
        .is_ok()
    );
    std::fs::write(&release, "go").unwrap();
    let OpResult::Warnings(warnings) = removing.await.unwrap() else {
        panic!("warnings")
    };
    crate::host::git::set_program(&folder, "git", None);
    let text = warnings.join("; ");
    assert!(text.contains("valuable.txt"), "{warnings:?}");
    wait_until_settled(cx);
    assert!(repo.exists());
    drop(fixture);
}

#[cfg(unix)]
#[kg_test]
async fn a_restart_finishes_a_project_removal_cut_between_worktrees(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let (first, first_folder) = stopped_worktree(&fixture, "first", cx).await;
    let (second, second_folder) = stopped_worktree(&fixture, "second", cx).await;
    let mut worktrees = [
        (
            thread(&first, cx).await.environment_id.unwrap(),
            first_folder,
        ),
        (
            thread(&second, cx).await.environment_id.unwrap(),
            second_folder,
        ),
    ];
    worktrees.sort_by(|a, b| a.0.cmp(&b.0));
    let [(_, first), (_, second)] = worktrees;
    let release = hold_removal(&fixture, cx);
    let removing = remove_project(&fixture, cx);
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    release.send(()).await.unwrap();
    wait_until_gone(&first, cx);
    assert!(second.exists());
    drop(removing);
    let fixture = fixture.restart(cx, |_| {}).await;
    wait_until_gone(&second, cx);
    wait_until_settled(cx);
    assert!(repo.exists());
    assert!(
        op(
            Op::Project(ProjectOp::Get {
                id: fixture.project.clone()
            }),
            cx
        )
        .await
        .is_ok()
    );
    let removing = remove_project(&fixture, cx);
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    removing.await.unwrap();
    assert!(
        op(
            Op::Project(ProjectOp::Get {
                id: fixture.project.clone()
            }),
            cx
        )
        .await
        .is_err()
    );
}

#[cfg(unix)]
#[kg_test]
async fn a_run_still_preparing_blocks_the_project_removal(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let release_run = hold_run(&fixture, cx);
    let running =
        cx.update(|cx| Workspace::dispatch(worktree_run(&fixture, Some("late"), None), cx));
    cx.run_until_parked();
    let error = op(
        Op::Project(ProjectOp::Remove {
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
    release_run.try_send(()).unwrap();
    running.await.unwrap();
    assert!(
        op(
            Op::Project(ProjectOp::Get {
                id: fixture.project.clone()
            }),
            cx
        )
        .await
        .is_ok()
    );
}

#[cfg(unix)]
#[kg_test]
async fn a_run_reserves_its_project_before_the_run_starts(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let running =
        cx.update(|cx| Workspace::dispatch(worktree_run(&fixture, Some("reserved"), None), cx));
    let reserved = cx.update(|cx| {
        fixture.workspace.read_with(cx, |workspace, _| {
            workspace.preparing_projects.contains_key(&fixture.project)
        })
    });
    assert!(reserved);
    running.await.unwrap();
}

#[cfg(unix)]
#[kg_test]
async fn back_to_back_remove_project_and_start_again_refuses_start_again(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let (first, folder) = stopped_worktree(&fixture, "first", cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    stop_and_wait(&id, cx).await;
    let release = hold_removal(&fixture, cx);
    let removing = fixture
        .workspace
        .handle()
        .submit_remove_project(fixture.project.clone(), vec![first, id.clone()]);
    let starting = cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::StartAgain { id }), cx));
    let error = starting.await.unwrap_err();
    assert!(error.to_string().contains("being removed"), "{error}");
    release.try_send(()).unwrap();
    removing.await.unwrap();
    wait_until_gone(&folder, cx);
}

#[cfg(unix)]
async fn due_worktree(
    fixture: &Fixture,
    title: &str,
    cx: &mut TestAppContext,
) -> (ThreadId, EnvironmentId) {
    let repo = repo_dir(fixture);
    empty_repo(&repo);
    let (first, _folder) = stopped_worktree(fixture, title, cx).await;
    let environment_id = thread(&first, cx).await.environment_id.unwrap();
    archive(&first, cx).await;
    fixture
        .workspace
        .update(cx, |workspace, _| {
            workspace.submit(crate::workspace::Request::Sweep)
        })
        .await
        .unwrap();
    (first, environment_id)
}

#[cfg(unix)]
async fn sweep_when_due(
    fixture: &Fixture,
    environment_id: &EnvironmentId,
    cx: &mut TestAppContext,
) -> Environment {
    cx.background_executor
        .advance_clock(std::time::Duration::from_secs(30));
    fixture
        .workspace
        .update(cx, |workspace, _| {
            workspace.submit(crate::workspace::Request::Sweep)
        })
        .await
        .unwrap();
    environment_of(environment_id, cx).await
}

#[cfg(unix)]
#[kg_test]
async fn sweep_skips_an_environment_already_being_removed(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (_first, environment_id) = due_worktree(&fixture, "first", cx).await;
    fixture.workspace.update(cx, |workspace, _| {
        workspace.removing.insert(environment_id.clone());
    });
    let env_now = sweep_when_due(&fixture, &environment_id, cx).await;
    assert_eq!(env_now.status, EnvironmentStatus::Ready, "{env_now:?}");
    fixture.workspace.update(cx, |workspace, _| {
        workspace.removing.remove(&environment_id);
    });
}

#[cfg(unix)]
#[kg_test]
async fn sweep_skips_environments_of_a_project_being_removed(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (_first, environment_id) = due_worktree(&fixture, "first", cx).await;
    fixture.workspace.update(cx, |workspace, _| {
        workspace.removing_projects.insert(fixture.project.clone());
    });
    let env_now = sweep_when_due(&fixture, &environment_id, cx).await;
    assert_eq!(env_now.status, EnvironmentStatus::Ready, "{env_now:?}");
    fixture.workspace.update(cx, |workspace, _| {
        workspace.removing_projects.remove(&fixture.project);
    });
}

#[cfg(unix)]
#[kg_test]
async fn a_failed_sweep_releases_earlier_worktree_claims(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (first, first_env) = due_worktree(&fixture, "first", cx).await;
    let (_second, second_env) = due_worktree(&fixture, "second", cx).await;
    let first_env_id = first_env.clone();
    let second_env_id = second_env.clone();
    let fixture = fixture
        .restart(cx, move |store| {
            for id in [first_env_id, second_env_id] {
                let mut environment = store.environment(&id).unwrap().unwrap();
                environment.status = EnvironmentStatus::Ready;
                environment.retire_at = Some(Timestamp(0));
                store.put_environment(&environment).unwrap();
            }
        })
        .await;
    let db = fixture.dir.path().join("kagan.sqlite3");
    kg_store::Store::open(&db)
        .unwrap()
        .test_execute_batch(&format!(
            "CREATE TRIGGER fail_second_environment BEFORE UPDATE ON environments
             WHEN NEW.id = '{}' BEGIN SELECT RAISE(ABORT, 'injected sweep save failure'); END;",
            second_env.0
        ))
        .unwrap();
    let failed = fixture
        .workspace
        .update(cx, |workspace, _| {
            workspace.submit(crate::workspace::Request::Sweep)
        })
        .await;
    assert!(failed.is_err(), "{failed:?}");
    kg_store::Store::open(&db)
        .unwrap()
        .test_execute_batch("DROP TRIGGER fail_second_environment")
        .unwrap();
    assert_eq!(
        environment_of(&first_env, cx).await.status,
        EnvironmentStatus::Destroyed
    );
    unarchive(&first, cx).await;
}

#[cfg(unix)]
#[kg_test]
async fn project_scoped_ops_are_refused_while_its_project_is_being_removed(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let other_dir = tempfile::tempdir().unwrap();
    let OpResult::Project(other_project) = op(
        Op::Project(ProjectOp::Add {
            path: other_dir.path().to_path_buf(),
        }),
        cx,
    )
    .await
    .unwrap() else {
        panic!("project")
    };
    let (first, folder) = stopped_worktree(&fixture, "first", cx).await;
    let environment_id = thread(&first, cx).await.environment_id.unwrap();
    let (archived_id, _reap) = started(&fixture, program(), cx).await;
    stop_and_wait(&archived_id, cx).await;
    op(
        Op::Thread(ThreadOp::Archive {
            id: archived_id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    let mut other_run = fixture.run(program());
    if let Op::Thread(ThreadOp::Run(run)) = &mut other_run {
        run.project_id = other_project.id.clone();
    }
    let other_thread = expect_thread(other_run, cx).await;
    stop_and_wait(&other_thread.id, cx).await;
    let release = hold_removal(&fixture, cx);
    let removing = remove_project(&fixture, cx);
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    cx.run_until_parked();
    for (label, call) in [
        (
            "terminal new",
            Op::Thread(ThreadOp::Terminal(TerminalOp::New { id: first.clone() })),
        ),
        (
            "move out",
            Op::Thread(ThreadOp::Move {
                id: first.clone(),
                project_id: other_project.id.clone(),
            }),
        ),
        (
            "move in",
            Op::Thread(ThreadOp::Move {
                id: other_thread.id.clone(),
                project_id: fixture.project.clone(),
            }),
        ),
        (
            "unarchive",
            Op::Thread(ThreadOp::Unarchive {
                id: archived_id.clone(),
            }),
        ),
        (
            "set base",
            Op::Environment(EnvironmentOp::SetBase {
                id: environment_id.clone(),
                base: "main".into(),
            }),
        ),
        (
            "edit sent",
            Op::Thread(ThreadOp::EditSent {
                id: first.clone(),
                seq: 1,
                text: "edited".into(),
            }),
        ),
        (
            "continue",
            Op::Thread(ThreadOp::Continue {
                id: first.clone(),
                after: None,
                title: None,
            }),
        ),
    ] {
        let error = op(call, cx).await.unwrap_err();
        assert!(
            error.to_string().contains("being removed"),
            "{label}: {error}"
        );
    }
    release.try_send(()).unwrap();
    removing.await.unwrap();
    wait_until_gone(&folder, cx);
}

#[cfg(unix)]
#[kg_test]
async fn start_again_is_refused_while_its_project_is_being_removed(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let (_, folder) = stopped_worktree(&fixture, "first", cx).await;
    let (id, _reap) = started(&fixture, program(), cx).await;
    stop_and_wait(&id, cx).await;
    let release = hold_removal(&fixture, cx);
    let removing = remove_project(&fixture, cx);
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    cx.run_until_parked();
    let error = op(Op::Thread(ThreadOp::StartAgain { id: id.clone() }), cx)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("being removed"), "{error}");
    release.try_send(()).unwrap();
    removing.await.unwrap();
    wait_until_gone(&folder, cx);
}

#[cfg(unix)]
#[kg_test]
async fn two_concurrent_project_removals_keep_the_first_claim(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let (_, folder) = stopped_worktree(&fixture, "first", cx).await;
    let release = hold_removal(&fixture, cx);
    let first = remove_project(&fixture, cx);
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    cx.run_until_parked();
    let second = remove_project(&fixture, cx);
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    let error = second.await.unwrap_err();
    assert!(
        error.to_string().contains("this project is being removed"),
        "{error}"
    );
    assert!(
        fixture.workspace.read_with(cx, |workspace, _| {
            workspace.removing_projects.contains(&fixture.project)
        }),
        "the second request cleared the first removal's claim"
    );
    release.try_send(()).unwrap();
    first.await.unwrap();
    wait_until_gone(&folder, cx);
}

#[cfg(unix)]
#[kg_test]
async fn a_run_after_the_removal_began_is_refused(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let (_, folder) = stopped_worktree(&fixture, "first", cx).await;
    let release = hold_removal(&fixture, cx);
    let removing = remove_project(&fixture, cx);
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    answer_approve(approval, cx).await;
    cx.run_until_parked();
    let error = op(worktree_run(&fixture, Some("late"), None), cx)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("being removed"), "{error}");
    release.try_send(()).unwrap();
    removing.await.unwrap();
    wait_until_gone(&folder, cx);
}

#[kg_test]
async fn a_refresh_keeps_the_project_and_environment_entities(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (thread_id, _reap) = started(&fixture, program(), cx).await;
    let environment_id = thread(&thread_id, cx)
        .await
        .environment_id
        .expect("thread environment");
    fixture.workspace.update(cx, |workspace, _| {
        let now = workspace.runtime.now();
        let thread = workspace.threads.get_mut(&thread_id).expect("thread");
        thread.busy = true;
        thread
            .turn
            .apply(crate::thread::turn_state::Signal::Prompt, now);
    });
    let before = fixture.workspace.read_with(cx, |workspace, _| {
        let thread = workspace.thread(&thread_id).expect("thread");
        (
            workspace.project(&fixture.project).is_some(),
            workspace.environment(&environment_id).is_some(),
            workspace.thread(&thread_id).is_some(),
            thread.busy,
            thread.turn,
        )
    });
    assert!(before.0 && before.1 && before.2 && before.3);

    op(
        Op::Project(ProjectOp::Reorder {
            id: fixture.project.clone(),
            before: None,
        }),
        cx,
    )
    .await
    .unwrap();

    let after = fixture.workspace.read_with(cx, |workspace, _| {
        (
            workspace.project(&fixture.project).is_some(),
            workspace.environment(&environment_id).is_some(),
            workspace.thread(&thread_id).is_some(),
            workspace.thread(&thread_id).expect("thread").busy,
            workspace.thread(&thread_id).expect("thread").turn,
        )
    });
    assert_eq!(before, after);
}
