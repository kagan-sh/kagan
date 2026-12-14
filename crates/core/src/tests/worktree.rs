use gpui_kit::TestAppContext;
use kg_domain::*;
#[cfg(unix)]
use serde_json::json;

use crate::Workspace;

#[cfg(unix)]
use super::git_in;
use super::{
    Fixture, commit_file, empty_repo, environment_of, op, pending_delete, personal_run, pid_of,
    program, repo_dir, started_personal,
};
#[cfg(unix)]
use super::{
    GitTrack, approve_setup, consent, events, refused_worktree, tracks_upstream, wait_for_status,
    worktree_count, worktree_run,
};
#[cfg(unix)]
use super::{error_rows, stop_archive_and_settle};

#[cfg(unix)]
#[gpui_kit::test]
async fn an_unapproved_setup_does_not_run(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "touch setup-ran\n");
    let error = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("has not been approved in kagan"),
        "{error}"
    );
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    let kept = store
        .environments(&fixture.project)
        .unwrap()
        .into_iter()
        .find(|environment| environment.status == EnvironmentStatus::Error)
        .expect("the kept worktree");
    assert!(
        !kept.path.join("setup-ran").exists(),
        "the script did not run"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_skipped_setup_starts_without_running_it(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "touch setup-ran\n");
    consent(&fixture, false, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let folder = environment_of(&started.environment_id.clone().unwrap(), cx).await;
    assert_eq!(folder.status, EnvironmentStatus::Ready);
    assert!(!folder.path.join("setup-ran").exists());
    let notices = events(&started.id, cx).await;
    assert!(
        notices.iter().any(|event| matches!(
            &event.kind,
            EventKind::Notice { text, .. } if text.contains("was skipped")
        )),
        "the thread says setup was skipped: {notices:?}"
    );
}

#[gpui_kit::test]
fn a_missing_shell_names_the_setup_script(_cx: &mut TestAppContext) {
    let error = crate::environment::shell_from(
        Some(std::ffi::OsStr::new("/kg-no-such-path")),
        ".kagan/setup",
    )
    .unwrap_err();
    let message = error.to_string();
    assert!(message.contains("sh is not on PATH"), "{message}");
    assert!(message.contains(".kagan/setup"), "{message}");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_setup_script_that_runs_too_long_fails(_cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("slow.sh");
    std::fs::write(&script, "sleep 30\n").unwrap();
    let started = std::time::Instant::now();
    let error = crate::environment::run_script(
        dir.path(),
        &script,
        ".kagan/setup",
        std::time::Duration::from_millis(200),
        &[],
    )
    .unwrap_err();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "the script was not stopped"
    );
    assert!(error.to_string().contains("timed out"), "{error}");
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_worktree_from_origin_main_does_not_track(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    let origin = tempfile::tempdir().unwrap();
    git_in(origin.path(), &["init", "--bare"]);
    empty_repo(&repo);
    git_in(&repo, &["branch", "-M", "main"]);
    git_in(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            &origin.path().display().to_string(),
        ],
    );
    git_in(&repo, &["push", "origin", "HEAD:refs/heads/main"]);
    git_in(&repo, &["fetch", "origin"]);
    let (log, _track) = GitTrack::install(&repo);
    let OpResult::Thread(started) = op(
        worktree_run(&fixture, Some("notes"), Some("origin/main")),
        cx,
    )
    .await
    .unwrap() else {
        panic!("thread")
    };
    let folder = environment_of(&started.environment_id.clone().unwrap(), cx).await;
    assert_eq!(folder.status, EnvironmentStatus::Ready);
    assert!(
        !tracks_upstream(&folder.path),
        "the new branch tracks upstream"
    );
    let argv = std::fs::read_to_string(&log).unwrap();
    let add = argv
        .lines()
        .find(|line| line.contains("worktree add"))
        .expect("worktree add");
    let track = add.find("--no-track").expect(add);
    let dash = add.find(" -- ").expect(add);
    assert!(track < dash, "{add}");
    assert!(pid_of(&started.id, cx).is_some());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_worktree_branch_avoids_a_name_a_pseudo_ref_holds(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    git_in(&repo, &["branch", "-M", "main"]);
    std::fs::write(repo.join(".git/opencode"), "0".repeat(40)).unwrap();
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("opencode"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let folder = environment_of(&started.environment_id.clone().unwrap(), cx).await;
    assert_eq!(folder.status, EnvironmentStatus::Ready);
    assert_eq!(folder.branch.as_deref(), Some("opencode-2"));
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_local_base_worktree_does_not_track_and_needs_no_setup(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    git_in(&repo, &["branch", "-M", "main"]);
    let (log, _track) = GitTrack::install(&repo);
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), Some("main")), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let folder = environment_of(&started.environment_id.clone().unwrap(), cx).await;
    assert_eq!(folder.provider, EnvironmentProvider::Worktree);
    assert_eq!(folder.status, EnvironmentStatus::Ready);
    assert!(!tracks_upstream(&folder.path));
    let argv = std::fs::read_to_string(&log).unwrap();
    assert!(
        argv.lines()
            .any(|line| line.contains("worktree add") && line.contains("--no-track")),
        "{argv}"
    );
    assert!(pid_of(&started.id, cx).is_some());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn the_start_screen_reads_the_setup_script_at_a_revision(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "touch setup-ran\n");
    let read = EnvironmentOp::Setup {
        project_id: fixture.project.clone(),
        rev: "HEAD".into(),
    };
    let OpResult::Setup(Some(setup)) = op(Op::Environment(read), cx).await.unwrap() else {
        panic!("setup")
    };
    assert_eq!(setup.mode, Some(SetupFile::Script));
    assert_eq!(setup.text, "touch setup-ran");
    assert!(!setup.truncated);
    assert_eq!(setup.commit.len(), 40);
}

#[cfg(unix)]
#[gpui_kit::test]
async fn the_start_screen_reads_a_setup_link_as_a_link(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    std::fs::create_dir_all(repo.join(".kagan")).unwrap();
    std::os::unix::fs::symlink("touch-nothing", repo.join(".kagan/setup")).unwrap();
    git_in(&repo, &["add", "--", ".kagan/setup"]);
    git_in(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.test",
            "commit",
            "-qm",
            "link",
        ],
    );
    let read = EnvironmentOp::Setup {
        project_id: fixture.project.clone(),
        rev: "HEAD".into(),
    };
    let OpResult::Setup(Some(setup)) = op(Op::Environment(read), cx).await.unwrap() else {
        panic!("setup")
    };
    assert_eq!(setup.mode, Some(SetupFile::Link));
    assert_eq!(setup.text, "");
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_setup_script_that_exits_zero_starts_the_program(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "touch setup-ran\n");
    approve_setup(&fixture, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let folder = environment_of(&started.environment_id.clone().unwrap(), cx).await;
    assert_eq!(folder.status, EnvironmentStatus::Ready);
    assert!(folder.path.join("setup-ran").is_file());
    assert!(!repo.join("setup-ran").exists());
    assert!(pid_of(&started.id, cx).is_some());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_failed_setup_keeps_the_worktree_and_retry_starts_it(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(
        &repo,
        ".kagan/setup",
        "if [ -f .kagan/once ]; then exit 0; fi\ntouch .kagan/once\nexit 1\n",
    );
    approve_setup(&fixture, cx).await;
    let error = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap_err();
    assert!(error.to_string().contains(".kagan/setup"), "{error}");
    assert_eq!(worktree_count(fixture.dir.path()), 1);
    let store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    let failed = store
        .environments(&fixture.project)
        .unwrap()
        .into_iter()
        .find(|environment| environment.status == EnvironmentStatus::Error)
        .expect("the failed setup");
    assert!(failed.path.exists());
    drop(store);
    let OpResult::Threads(threads) = op(
        Op::Thread(ThreadOp::List {
            project_id: Some(fixture.project.clone()),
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
    assert!(threads.is_empty());
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    assert_eq!(started.environment_id.as_ref(), Some(&failed.id));
    let folder = environment_of(&failed.id, cx).await;
    assert_eq!(folder.status, EnvironmentStatus::Ready);
    assert_eq!(worktree_count(fixture.dir.path()), 1);
    assert!(pid_of(&started.id, cx).is_some());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_failing_teardown_is_followed_by_worktree_remove_without_force(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", ":\n");
    commit_file(&repo, ".kagan/teardown", "touch teardown-ran\nexit 1\n");
    approve_setup(&fixture, cx).await;
    let (log, _track) = GitTrack::install(&repo);
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let environment_id = started.environment_id.clone().unwrap();
    op(
        Op::Thread(ThreadOp::Stop {
            id: started.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    wait_for_status(&started.id, ThreadStatus::Idle, cx).await;
    op(
        Op::Thread(ThreadOp::Archive {
            id: started.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    let mut folder = environment_of(&environment_id, cx).await;
    for _ in 0..40 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        folder = environment_of(&environment_id, cx).await;
        if folder.status == EnvironmentStatus::Error {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(folder.status, EnvironmentStatus::Error, "{folder:?}");
    let reason = folder.error.as_deref().unwrap_or("");
    assert!(reason.contains("teardown-ran"), "{reason}");
    assert!(reason.contains("git-ignore"), "{reason}");
    assert!(reason.contains("remove the worktree again"), "{reason}");
    assert!(folder.path.join("teardown-ran").is_file());
    assert!(folder.path.exists());
    let argv = std::fs::read_to_string(&log).unwrap();
    let removals: Vec<_> = argv
        .lines()
        .filter(|line| line.contains("worktree remove"))
        .collect();
    assert!(!removals.is_empty(), "{argv}");
    assert!(
        removals.iter().all(|line| !line.contains("--force")),
        "{removals:?}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
async fn an_ignored_setup_file_is_removed_with_the_worktree(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".gitignore", "marker\n");
    commit_file(&repo, ".kagan/setup", "touch marker\n");
    approve_setup(&fixture, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let environment_id = started.environment_id.clone().unwrap();
    let folder = stop_archive_and_settle(&started.id, &environment_id, cx).await;
    assert!(!folder.path.exists(), "{folder:?}");
    assert_eq!(folder.status, EnvironmentStatus::Destroyed, "{folder:?}");
    assert!(folder.error.is_none(), "{folder:?}");
}

#[cfg(unix)]
#[gpui_kit::test]
async fn an_untracked_file_names_a_capped_list_and_remove_again_clears_it(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(
        &repo,
        ".kagan/setup",
        "touch block-1 block-2 block-3 block-4 block-5 block-6 block-7\n",
    );
    approve_setup(&fixture, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let environment_id = started.environment_id.clone().unwrap();
    let folder = stop_archive_and_settle(&started.id, &environment_id, cx).await;
    assert!(folder.path.exists(), "{folder:?}");
    let refused = op(
        Op::Environment(EnvironmentOp::Remove {
            id: environment_id.clone(),
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(refused.to_string().contains("block-1"), "{refused}");
    assert!(refused.to_string().contains("and 2 more"), "{refused}");
    assert!(folder.path.exists(), "{folder:?}");
    let still = environment_of(&environment_id, cx).await;
    assert_eq!(still.status, EnvironmentStatus::Error, "{still:?}");
    assert!(
        still.error.as_deref().unwrap_or("").contains("block-1"),
        "{still:?}"
    );
    let reason = still.error.as_deref().unwrap_or("");
    assert!(reason.contains("block-1"), "{reason}");
    assert!(reason.contains("block-5"), "{reason}");
    assert!(reason.contains("and 2 more"), "{reason}");
    assert!(!reason.contains("block-6"), "{reason}");
    assert!(!reason.contains("block-7"), "{reason}");
    assert!(
        reason.contains("Commit, delete, or git-ignore them"),
        "{reason}"
    );
    for name in 1..=7 {
        let _ = std::fs::remove_file(folder.path.join(format!("block-{name}")));
    }
    op(
        Op::Environment(EnvironmentOp::Remove {
            id: environment_id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    let cleared = environment_of(&environment_id, cx).await;
    assert!(!cleared.path.exists(), "{cleared:?}");
    assert_eq!(cleared.status, EnvironmentStatus::Destroyed, "{cleared:?}");
    assert!(cleared.error.is_none(), "{cleared:?}");
}

#[cfg(unix)]
#[gpui_kit::test]
async fn restoring_a_blocked_worktree_clears_the_reason_and_remove_is_refused(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "touch kept-marker\n");
    approve_setup(&fixture, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let environment_id = started.environment_id.clone().unwrap();
    let folder = stop_archive_and_settle(&started.id, &environment_id, cx).await;
    assert_eq!(folder.status, EnvironmentStatus::Error, "{folder:?}");
    op(
        Op::Thread(ThreadOp::Unarchive {
            id: started.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    let restored = environment_of(&environment_id, cx).await;
    assert_eq!(restored.status, EnvironmentStatus::Ready, "{restored:?}");
    assert!(restored.error.is_none(), "{restored:?}");
    assert!(restored.path.exists(), "{restored:?}");
    let error = op(
        Op::Environment(EnvironmentOp::Remove { id: environment_id }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        error.to_string().contains("not waiting to be removed"),
        "{error}"
    );
    assert!(restored.path.exists());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn deleting_the_thread_is_refused_until_the_worktree_is_removed(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "touch kept-marker\n");
    approve_setup(&fixture, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let environment_id = started.environment_id.clone().unwrap();
    let folder = stop_archive_and_settle(&started.id, &environment_id, cx).await;
    assert!(folder.error.is_some(), "{folder:?}");
    let error = op(
        Op::Thread(ThreadOp::Delete {
            id: started.id.clone(),
            approval_thread_id: None,
        }),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        error.to_string().contains("remove the worktree again"),
        "{error}"
    );
    op(
        Op::Thread(ThreadOp::Get {
            id: started.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    let kept = environment_of(&environment_id, cx).await;
    assert_eq!(kept.status, EnvironmentStatus::Error, "{kept:?}");
    assert!(kept.path.exists(), "{kept:?}");
    assert!(kept.error.is_some(), "{kept:?}");
}

// Git drops its record of the worktree and the folder stays: what a removal git refused leaves.
#[cfg(unix)]
fn forget_worktree(fixture: &Fixture) {
    let registrations = repo_dir(fixture).join(".git/worktrees");
    for entry in std::fs::read_dir(&registrations).expect("a registered worktree") {
        std::fs::remove_dir_all(entry.expect("a directory entry").path())
            .expect("the registration goes");
    }
}

// A worktree git lists but cannot remove heals instead of sticking in error: pruning drops the
// stale record, and a folder that still holds work is kept with a notice naming it.
#[cfg(unix)]
#[gpui_kit::test]
async fn a_stale_worktree_record_heals_instead_of_sticking_in_error(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (thread, environment_id) = refused_worktree(&fixture, cx).await;
    let repo = repo_dir(&fixture);
    let folder = environment_of(&environment_id, cx).await.path;
    let program = repo.join("git-stale.sh");
    std::fs::write(
        &program,
        "#!/bin/sh\ncase \" $* \" in *\" worktree remove \"*) echo \"fatal: 'x' is not a working tree\" >&2; exit 128;; esac\nexec git \"$@\"\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mut permissions = std::fs::metadata(&program).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&program, permissions).unwrap();
    }
    crate::host::git::set_program(&repo, "git", Some(program));
    op(
        Op::Environment(EnvironmentOp::Remove {
            id: environment_id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    crate::host::git::set_program(&repo, "git", None);
    let healed = environment_of(&environment_id, cx).await;
    assert!(folder.exists(), "{}", folder.display());
    assert_eq!(healed.status, EnvironmentStatus::Destroyed, "{healed:?}");
    assert!(healed.error.is_none(), "{healed:?}");
    let named = folder.display().to_string();
    assert!(
        events(&thread, cx).await.iter().any(|event| matches!(
            &event.kind,
            EventKind::Notice { text, .. } if text.contains(&named)
        )),
        "no notice names the kept folder {named}"
    );
    drop(fixture);
}

// A dirty worktree that cannot be removed tells the thread which files git would keep.
#[cfg(unix)]
#[gpui_kit::test]
async fn a_dirty_removal_names_its_files_on_the_thread(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (thread, _environment) = refused_worktree(&fixture, cx).await;
    assert!(
        events(&thread, cx).await.iter().any(|event| matches!(
            &event.kind,
            EventKind::Notice { text, .. } if text.contains("kept-marker")
        )),
        "no notice names the dirty file"
    );
    drop(fixture);
}

// A folder git no longer lists, holding only a tool's dot-directory, is removed, and the removal
// finishes instead of failing on every retry.
#[cfg(unix)]
#[gpui_kit::test]
async fn a_forgotten_folder_with_only_tool_leftovers_is_removed(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (_thread, environment_id) = refused_worktree(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
    forget_worktree(&fixture);
    std::fs::remove_file(folder.join("kept-marker")).unwrap();
    std::fs::create_dir(folder.join(".claude")).unwrap();
    std::fs::write(folder.join(".claude/session.json"), "{}").unwrap();

    op(
        Op::Environment(EnvironmentOp::Remove {
            id: environment_id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    assert!(!folder.exists(), "{}", folder.display());
    let gone = environment_of(&environment_id, cx).await;
    assert_eq!(gone.status, EnvironmentStatus::Destroyed, "{gone:?}");
    assert!(gone.error.is_none(), "{gone:?}");
}

// A forgotten folder that holds a real file is kept with its file, the removal finishes, and the
// thread says which folder it kept.
#[cfg(unix)]
#[gpui_kit::test]
async fn a_forgotten_folder_with_a_file_is_kept_and_named(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (thread, environment_id) = refused_worktree(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
    forget_worktree(&fixture);
    std::fs::write(folder.join("notes.txt"), "keep me").unwrap();

    op(
        Op::Environment(EnvironmentOp::Remove {
            id: environment_id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.join("notes.txt")).unwrap(),
        "keep me"
    );
    let named = folder.display().to_string();
    assert!(
        events(&thread, cx).await.iter().any(|event| matches!(
            &event.kind,
            EventKind::Notice { text, .. } if text.contains(&named)
        )),
        "no notice names the kept folder {named}"
    );
}

// A `.git` directory is a repository of its own, not git's pointer file, so a forgotten folder
// that holds one is kept with it.
#[cfg(unix)]
#[gpui_kit::test]
async fn a_forgotten_folder_with_a_git_directory_is_kept(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (_thread, environment_id) = refused_worktree(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
    forget_worktree(&fixture);
    std::fs::remove_file(folder.join("kept-marker")).unwrap();
    std::fs::remove_file(folder.join(".git")).unwrap();
    std::fs::create_dir(folder.join(".git")).unwrap();
    std::fs::write(folder.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();

    op(
        Op::Environment(EnvironmentOp::Remove {
            id: environment_id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    assert!(folder.join(".git/HEAD").exists(), "{}", folder.display());
}

#[cfg(unix)]
fn delete_archived() -> Op {
    serde_json::from_value(serde_json::json!({"thread": "delete-archived"})).expect("the op")
}

#[cfg(unix)]
#[gpui_kit::test]
async fn the_archived_delete_is_refused_until_the_refused_worktree_is_removed(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let (id, environment_id) = refused_worktree(&fixture, cx).await;

    let deleting = cx.update(|cx| Workspace::dispatch(delete_archived(), cx));
    let error = deleting.await.unwrap_err();

    assert!(
        error.to_string().contains("remove the worktree again"),
        "{error}"
    );
    assert_eq!(
        cx.read(|cx| Workspace::global(cx).read(cx).approvals().count()),
        0,
        "it refuses before asking"
    );
    op(Op::Thread(ThreadOp::Get { id: id.clone() }), cx)
        .await
        .expect("the thread stays");
    let kept = environment_of(&environment_id, cx).await;
    assert_eq!(kept.status, EnvironmentStatus::Error, "{kept:?}");
    assert!(kept.path.exists(), "{kept:?}");
}

#[cfg(unix)]
#[gpui_kit::test]
async fn the_age_limit_keeps_a_thread_whose_worktree_removal_was_refused(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let (id, environment_id) = refused_worktree(&fixture, cx).await;
    let aged = id.clone();
    let fixture = fixture
        .restart(cx, move |store| {
            let mut record = store.thread(&aged).unwrap().expect("an archived thread");
            let at = record.archived_at.map_or(0, |at| at.0);
            record.archived_at = Some(Timestamp(at - 2 * 86_400_000));
            store.put_thread(&record).unwrap();
        })
        .await;
    for (key, value) in [
        ("delete-archived", serde_json::json!(true)),
        ("delete-archived-days", serde_json::json!(1)),
    ] {
        op(
            Op::Preference(PreferenceOp::Set {
                key: key.into(),
                value,
            }),
            cx,
        )
        .await
        .unwrap();
    }

    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();

    op(Op::Thread(ThreadOp::Get { id: id.clone() }), cx)
        .await
        .expect("the thread stays archived");
    let kept = environment_of(&environment_id, cx).await;
    assert_eq!(kept.status, EnvironmentStatus::Error, "{kept:?}");
    assert!(kept.path.exists(), "{kept:?}");
    drop(fixture);
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_removal_refusal_is_not_reused_for_the_next_worktree(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "touch kept-marker\n");
    approve_setup(&fixture, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let environment_id = started.environment_id.clone().unwrap();
    let folder = stop_archive_and_settle(&started.id, &environment_id, cx).await;
    assert!(folder.path.exists(), "{folder:?}");
    let mut store = kg_store::Store::open(fixture.dir.path().join("kagan.sqlite3")).unwrap();
    store
        .delete_threads(std::slice::from_ref(&started.id), Timestamp(1), &[])
        .unwrap();
    drop(store);
    let OpResult::Thread(fresh) = op(worktree_run(&fixture, Some("again"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    assert_ne!(fresh.environment_id.as_ref(), Some(&environment_id));
    let kept = environment_of(&environment_id, cx).await;
    assert!(kept.path.exists(), "{kept:?}");
    assert_eq!(kept.status, EnvironmentStatus::Error, "{kept:?}");
    assert!(
        kept.error.as_deref().unwrap_or("").contains("kept-marker"),
        "{kept:?}"
    );
    let created = environment_of(fresh.environment_id.as_ref().unwrap(), cx).await;
    assert_eq!(created.status, EnvironmentStatus::Ready, "{created:?}");
    assert!(created.error.is_none(), "{created:?}");
}

#[test]
fn become_ready_clears_a_removal_reason() {
    let dir = tempfile::tempdir().unwrap();
    empty_repo(dir.path());
    let environment = Environment {
        id: EnvironmentId("env".into()),
        project_id: ProjectId("project".into()),
        path: dir.path().to_path_buf(),
        status: EnvironmentStatus::Error,
        provider: EnvironmentProvider::Worktree,
        branch: Some("kg".into()),
        base_branch: None,
        retire_at: None,
        error: Some("The worktree still has files git would keep.".into()),
    };
    let crate::environment::SetupEnd::Ready(done) =
        crate::environment::become_ready(environment, &[], None)
    else {
        panic!("ready");
    };
    assert_eq!(done.environment.status, EnvironmentStatus::Ready);
    assert!(done.environment.error.is_none());
}

#[gpui_kit::test]
async fn a_project_folder_does_not_run_setup(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "touch setup-ran\nexit 1\n");
    let OpResult::Thread(started) = op(fixture.run(program()), cx).await.unwrap() else {
        panic!("thread")
    };
    assert!(pid_of(&started.id, cx).is_some());
    assert!(!repo.join("setup-ran").exists());
    let folder = environment_of(&started.environment_id.clone().unwrap(), cx).await;
    assert_eq!(folder.provider, EnvironmentProvider::Project);
}

#[gpui_kit::test]
async fn a_personal_folder_does_not_run_teardown(cx: &mut TestAppContext) {
    let fixture = Fixture::personal(cx).await;
    let (thread, environment_id) = started_personal(&fixture, cx).await;
    let folder = environment_of(&environment_id, cx).await.path;
    let marker = fixture.dir.path().join("teardown-marker");
    let script = folder.join(".kagan/teardown");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, format!("touch '{}'\nexit 1\n", marker.display())).unwrap();
    let deleting = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Delete {
                id: thread.clone(),
                approval_thread_id: None,
            }),
            cx,
        )
    });
    cx.run_until_parked();
    let (approval, _) = pending_delete(cx);
    cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx))
        .await
        .unwrap();
    deleting.await.unwrap();
    assert!(!marker.exists());
    assert!(!folder.exists());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_setup_symlink_is_not_run_and_is_a_notice(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let marker = std::env::temp_dir().join(format!("kg-setup-link-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let target = std::env::temp_dir().join(format!("kg-setup-target-{}", std::process::id()));
    std::fs::write(&target, format!("touch '{}'\n", marker.display())).unwrap();
    std::fs::create_dir_all(repo.join(".kagan")).unwrap();
    std::os::unix::fs::symlink(&target, repo.join(".kagan/setup")).unwrap();
    git_in(&repo, &["add", "--", ".kagan/setup"]);
    git_in(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.test",
            "commit",
            "-qm",
            "link",
        ],
    );
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    assert!(!marker.exists());
    assert!(pid_of(&started.id, cx).is_some());
    let notice = events(&started.id, cx).await.into_iter().any(|event| {
        matches!(
            event.kind,
            EventKind::Notice { ref text, .. } if text.contains(".kagan/setup") && text.contains("link")
        )
    });
    assert!(notice);
    let _ = std::fs::remove_file(&marker);
    let _ = std::fs::remove_file(&target);
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_deleted_setup_in_the_working_tree_still_runs(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "touch setup-ran\n");
    std::fs::remove_file(repo.join(".kagan/setup")).unwrap();
    approve_setup(&fixture, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let folder = environment_of(&started.environment_id.clone().unwrap(), cx).await;
    assert!(folder.path.join("setup-ran").is_file());
    assert!(pid_of(&started.id, cx).is_some());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn an_uncommitted_setup_symlink_does_not_replace_the_committed_script(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "touch committed-ran\n");
    std::fs::remove_file(repo.join(".kagan/setup")).unwrap();
    let target = fixture.dir.path().join("other-setup.sh");
    std::fs::write(&target, "touch linked-ran\n").unwrap();
    std::os::unix::fs::symlink(&target, repo.join(".kagan/setup")).unwrap();
    approve_setup(&fixture, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let folder = environment_of(&started.environment_id.clone().unwrap(), cx).await;
    assert!(folder.path.join("committed-ran").is_file());
    assert!(!folder.path.join("linked-ran").exists());
    assert!(pid_of(&started.id, cx).is_some());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn an_uncommitted_setup_is_not_run(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let path = repo.join(".kagan/setup");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "touch setup-ran\nexit 1\n").unwrap();
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    assert!(!repo.join("setup-ran").exists());
    let folder = environment_of(&started.environment_id.clone().unwrap(), cx).await;
    assert!(!folder.path.join("setup-ran").exists());
    assert_eq!(folder.status, EnvironmentStatus::Ready);
    assert!(pid_of(&started.id, cx).is_some());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_setup_blob_that_does_not_match_is_not_run(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "touch setup-ran\n");
    git_in(
        &repo,
        &["config", "filter.kgmismatch.smudge", "sed 's/^/X/'"],
    );
    std::fs::write(
        repo.join(".gitattributes"),
        ".kagan/setup filter=kgmismatch\n",
    )
    .unwrap();
    git_in(&repo, &["add", "--", ".gitattributes"]);
    git_in(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.test",
            "commit",
            "-qm",
            "attributes",
        ],
    );
    let error = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap_err();
    let message = error.to_string();
    assert!(message.contains(".kagan/setup"), "{message}");
    assert!(message.contains(".kagan/setup changed"), "{message}");
    assert!(
        message.contains("Start will use the version shown on screen now"),
        "{message}"
    );
    assert!(matches!(error, OpError::SetupChanged(_)), "{error}");
    assert_eq!(
        serde_json::to_value(&error).unwrap()["error"]["kind"],
        "setup-changed"
    );
    assert_eq!(worktree_count(fixture.dir.path()), 0);
    assert!(error_rows(&fixture).is_empty());
    let OpResult::Threads(threads) = op(
        Op::Thread(ThreadOp::List {
            project_id: Some(fixture.project.clone()),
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
    assert!(threads.is_empty());
    let again = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap_err();
    assert!(
        again
            .to_string()
            .contains("Start will use the version shown on screen now"),
        "{again}"
    );
    assert_eq!(worktree_count(fixture.dir.path()), 0);
    assert!(
        error_rows(&fixture).is_empty(),
        "a mismatch stayed reusable"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_failing_setup_that_mentions_removal_keeps_its_worktree(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(
        &repo,
        ".kagan/setup",
        "echo 'The worktree was removed.' >&2\nexit 1\n",
    );
    approve_setup(&fixture, cx).await;
    let error = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap_err();
    let message = error.to_string();
    assert!(message.contains("failed (exit 1)"), "{message}");
    assert!(message.contains("The worktree was removed"), "{message}");
    assert_eq!(worktree_count(fixture.dir.path()), 1);
    let kept = error_rows(&fixture);
    assert_eq!(kept.len(), 1);
    assert!(kept[0].path.exists());
    let again = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap_err();
    assert!(again.to_string().contains("failed (exit 1)"), "{again}");
    let still = error_rows(&fixture);
    assert_eq!(still.len(), 1);
    assert_eq!(still[0].id, kept[0].id);
    assert!(still[0].path.exists());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn checking_out_a_branch_moves_the_project_folder(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = clean_repo(&fixture);
    git_in(&repo, &["checkout", "-q", "-b", "topic"]);
    git_in(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.test",
            "commit",
            "--allow-empty",
            "-qm",
            "topic",
        ],
    );
    let topic = rev(&repo);
    git_in(&repo, &["checkout", "-q", "main"]);
    op(
        project_on(
            &fixture,
            Some("Notes"),
            ProjectBranch::Checkout {
                name: "topic".into(),
            },
        ),
        cx,
    )
    .await
    .unwrap();
    assert_eq!(branch_name(&repo), "topic");
    assert_eq!(rev(&repo), topic);
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_dirty_checkout_refuses_a_new_branch_and_stays_for_the_current_one(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let repo = clean_repo(&fixture);
    let stay = rev(&repo);
    std::fs::write(repo.join("dirty.txt"), "changed\n").unwrap();
    let error = op(
        project_on(
            &fixture,
            Some("Notes"),
            ProjectBranch::New {
                base: "main".into(),
            },
        ),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("uncommitted changes in this checkout"),
        "{error}"
    );
    assert_eq!(rev(&repo), stay);
    op(
        project_on(
            &fixture,
            None,
            ProjectBranch::Checkout {
                name: "main".into(),
            },
        ),
        cx,
    )
    .await
    .unwrap();
    op(fixture.run(super::program()), cx).await.unwrap();
    assert_eq!(branch_name(&repo), "main");
    assert_eq!(rev(&repo), stay);
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_new_project_branch_takes_the_title_and_a_live_thread_blocks_the_next(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let repo = clean_repo(&fixture);
    git_in(&repo, &["checkout", "-q", "-b", "topic"]);
    git_in(&repo, &["checkout", "-q", "main"]);
    op(
        project_on(
            &fixture,
            Some("Ship the notes"),
            ProjectBranch::New {
                base: "main".into(),
            },
        ),
        cx,
    )
    .await
    .unwrap();
    assert_eq!(branch_name(&repo), "ship-the-notes");
    let error = op(
        project_on(
            &fixture,
            Some("Elsewhere"),
            ProjectBranch::Checkout {
                name: "topic".into(),
            },
        ),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Another thread is using this folder"),
        "{error}"
    );
    assert_eq!(branch_name(&repo), "ship-the-notes");
    std::fs::write(repo.join("dirty.txt"), "changed\n").unwrap();
    let error = op(
        project_on(
            &fixture,
            Some("Elsewhere"),
            ProjectBranch::Checkout {
                name: "topic".into(),
            },
        ),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("uncommitted changes in this checkout"),
        "{error}"
    );
    assert_eq!(branch_name(&repo), "ship-the-notes");
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_new_project_branch_refuses_a_base_that_is_not_local(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = clean_repo(&fixture);
    git_in(&repo, &["tag", "shipped"]);
    let stay = rev(&repo);
    for base in ["shipped", stay.as_str()] {
        let error = op(
            project_on(
                &fixture,
                Some("Notes"),
                ProjectBranch::New {
                    base: base.to_owned(),
                },
            ),
            cx,
        )
        .await
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("branch {base} is not in this repository")),
            "{error}"
        );
        assert_eq!(branch_name(&repo), "main");
        assert_eq!(rev(&repo), stay);
    }
}

#[cfg(unix)]
#[gpui_kit::test]
async fn checking_out_the_unborn_branch_does_not_move_head(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    git_in(&repo, &["init", "-b", "main"]);
    op(
        project_on(
            &fixture,
            None,
            ProjectBranch::Checkout {
                name: "main".into(),
            },
        ),
        cx,
    )
    .await
    .unwrap();
    assert_eq!(show_current(&repo), "main");
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_branch_named_head_is_refused(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = clean_repo(&fixture);
    let stay = rev(&repo);
    let error = op(
        project_on(
            &fixture,
            Some("HEAD"),
            ProjectBranch::New {
                base: "main".into(),
            },
        ),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("branch name head is not allowed"),
        "{error}"
    );
    assert_eq!(branch_name(&repo), "main");
    assert_eq!(rev(&repo), stay);
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_new_project_branch_refuses_a_name_that_exists(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = clean_repo(&fixture);
    git_in(&repo, &["checkout", "-q", "-b", "ship-the-notes"]);
    git_in(&repo, &["checkout", "-q", "main"]);
    let error = op(
        project_on(
            &fixture,
            Some("Ship the notes"),
            ProjectBranch::New {
                base: "main".into(),
            },
        ),
        cx,
    )
    .await
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("branch ship-the-notes already exists"),
        "{error}"
    );
    assert_eq!(branch_name(&repo), "main");
}

/// The fixture folder holds the database, so a git repo there ignores everything but the files a
/// test means to commit. `dirty.txt` stays visible to `git status`.
#[cfg(unix)]
fn clean_repo(fixture: &Fixture) -> std::path::PathBuf {
    let repo = repo_dir(fixture);
    empty_repo(&repo);
    git_in(&repo, &["branch", "-M", "main"]);
    std::fs::write(repo.join(".gitignore"), "*\n!.gitignore\n!dirty.txt\n").unwrap();
    git_in(&repo, &["add", "--", ".gitignore"]);
    git_in(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.test",
            "commit",
            "-qm",
            "ignore",
        ],
    );
    repo
}

#[cfg(unix)]
fn project_on(fixture: &Fixture, title: Option<&str>, branch: ProjectBranch) -> Op {
    Op::Thread(ThreadOp::Run(Box::new(Run {
        link: kg_domain::Link::Terminal,
        project_id: fixture.project.clone(),
        program: super::program().into(),
        title: title.map(str::to_owned),
        environment: EnvironmentSpec::ProjectOn { branch },
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    })))
}

#[cfg(unix)]
fn rev(repo: &std::path::Path) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[cfg(unix)]
fn show_current(repo: &std::path::Path) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["branch", "--show-current"])
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[cfg(unix)]
fn branch_name(repo: &std::path::Path) -> String {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_retry_after_the_setup_file_changes_drops_the_worktree(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", "exit 1\n");
    op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap_err();
    let kept = error_rows(&fixture);
    assert_eq!(kept.len(), 1);
    let old_id = kept[0].id.clone();
    let old_path = kept[0].path.clone();
    std::fs::write(old_path.join(".kagan/setup"), "echo changed\n").unwrap();
    let error = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Start will use the version shown on screen now"),
        "{error}"
    );
    assert!(!old_path.exists());
    assert!(error_rows(&fixture).is_empty());
    op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap_err();
    let fresh = error_rows(&fixture);
    assert_eq!(fresh.len(), 1);
    assert_ne!(fresh[0].id, old_id);
    assert_eq!(fresh[0].path, old_path);
    assert!(fresh[0].path.exists());
}

#[cfg(unix)]
#[gpui_kit::test]
async fn set_base_stores_a_branch_of_the_repository_and_refuses_another(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    git_in(&repo, &["branch", "-M", "main"]);
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let id = started.environment_id.clone().unwrap();
    let set_base = |id: EnvironmentId, base: &str| {
        Op::Environment(EnvironmentOp::SetBase {
            id,
            base: base.to_owned(),
        })
    };
    let OpResult::Environment(saved) = op(set_base(id.clone(), "main"), cx).await.unwrap() else {
        panic!("environment")
    };
    assert_eq!(saved.base_branch.as_deref(), Some("main"));
    assert_eq!(
        environment_of(&id, cx).await.base_branch.as_deref(),
        Some("main")
    );
    assert_eq!(
        op(set_base(id.clone(), "nope"), cx).await,
        Err(OpError::Invalid(
            "base branch nope is not in this repository".into()
        ))
    );
    assert!(matches!(
        op(set_base(EnvironmentId("env_missing".into()), "main"), cx).await,
        Err(OpError::NotFound(_))
    ));
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_teardown_symlink_is_not_run_and_is_a_notice_on_the_thread(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let marker = std::env::temp_dir().join(format!("kg-teardown-link-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let target = std::env::temp_dir().join(format!("kg-teardown-target-{}", std::process::id()));
    std::fs::write(&target, format!("touch '{}'\n", marker.display())).unwrap();
    std::fs::create_dir_all(repo.join(".kagan")).unwrap();
    std::os::unix::fs::symlink(&target, repo.join(".kagan/teardown")).unwrap();
    git_in(&repo, &["add", "--", ".kagan/teardown"]);
    git_in(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.test",
            "commit",
            "-qm",
            "teardown link",
        ],
    );
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let environment_id = started.environment_id.clone().unwrap();
    let folder = stop_archive_and_settle(&started.id, &environment_id, cx).await;
    assert!(!folder.path.exists(), "{folder:?}");
    assert!(!marker.exists());
    let notice = events(&started.id, cx).await.into_iter().any(|event| {
        matches!(
            event.kind,
            EventKind::Notice { ref text, .. } if text.contains(".kagan/teardown") && text.contains("link")
        )
    });
    assert!(notice, "no teardown link notice on the thread");
    let _ = std::fs::remove_file(&target);
}

#[cfg(unix)]
#[gpui_kit::test]
async fn an_unapproved_teardown_does_not_run_and_is_a_notice(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let marker = fixture.dir.path().join("teardown-marker");
    commit_file(
        &repo,
        ".kagan/teardown",
        &format!("touch '{}'\n", marker.display()),
    );
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let environment_id = started.environment_id.clone().unwrap();
    stop_archive_and_settle(&started.id, &environment_id, cx).await;
    assert!(!marker.exists(), "an unapproved teardown ran");
    let notice = events(&started.id, cx).await.into_iter().any(|event| {
        matches!(
            event.kind,
            EventKind::Notice { ref text, .. } if text.contains(".kagan/teardown") && text.contains("skipped")
        )
    });
    assert!(notice, "no teardown skip notice on the thread");
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_teardown_changed_after_checkout_does_not_run(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", ":\n");
    commit_file(&repo, ".kagan/teardown", ":\n");
    approve_setup(&fixture, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let environment_id = started.environment_id.clone().unwrap();
    let folder = environment_of(&environment_id, cx).await;
    let marker = fixture.dir.path().join("teardown-changed");
    std::fs::write(
        folder.path.join(".kagan/teardown"),
        format!("touch '{}'\n", marker.display()),
    )
    .unwrap();
    stop_archive_and_settle(&started.id, &environment_id, cx).await;
    assert!(!marker.exists(), "a changed teardown ran");
    let notice = events(&started.id, cx).await.into_iter().any(|event| {
        matches!(
            event.kind,
            EventKind::Notice { ref text, .. } if text.contains(".kagan/teardown") && text.contains("skipped")
        )
    });
    assert!(notice, "no teardown skip notice on the thread");
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_teardown_committed_in_the_worktree_does_not_run(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", ":\n");
    commit_file(&repo, ".kagan/teardown", ":\n");
    approve_setup(&fixture, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let environment_id = started.environment_id.clone().unwrap();
    let folder = environment_of(&environment_id, cx).await;
    let marker = fixture.dir.path().join("teardown-committed");
    std::fs::write(
        folder.path.join(".kagan/teardown"),
        format!("touch '{}'\n", marker.display()),
    )
    .unwrap();
    git_in(&folder.path, &["add", "--", ".kagan/teardown"]);
    git_in(
        &folder.path,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.test",
            "commit",
            "-qm",
            "teardown attack",
        ],
    );
    stop_archive_and_settle(&started.id, &environment_id, cx).await;
    assert!(!marker.exists(), "a committed teardown ran");
    let notice = events(&started.id, cx).await.into_iter().any(|event| {
        matches!(
            event.kind,
            EventKind::Notice { ref text, .. } if text.contains(".kagan/teardown") && text.contains("skipped")
        )
    });
    assert!(notice, "no teardown skip notice on the thread");
}

#[cfg(unix)]
async fn set_variable(
    fixture: &Fixture,
    name: &str,
    project: bool,
    value: &str,
    cx: &mut TestAppContext,
) {
    let project_id = project.then(|| fixture.project.clone());
    op(
        Op::Env(kg_domain::EnvOp::Set {
            name: name.into(),
            project_id,
            value: Some(value.into()),
            thread_id: None,
        }),
        cx,
    )
    .await
    .unwrap();
}

// The global value comes first, then the project's, which wins over it.
#[cfg(unix)]
const SHOWN: &str = "printf '%s|%s|%s' \"$TEST_GLOBAL\" \"$TEST_SAME\" \"$TEST_PROJECT\"";

#[cfg(unix)]
#[gpui_kit::test]
async fn a_setup_script_gets_the_global_then_the_project_variables(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    commit_file(&repo, ".kagan/setup", &format!("{SHOWN} > setup-env\n"));
    set_variable(&fixture, "TEST_GLOBAL", false, "global-value", cx).await;
    set_variable(&fixture, "TEST_SAME", false, "global-same", cx).await;
    set_variable(&fixture, "TEST_SAME", true, "project-same", cx).await;
    set_variable(&fixture, "TEST_PROJECT", true, "project-value", cx).await;
    approve_setup(&fixture, cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    let folder = environment_of(&started.environment_id.clone().unwrap(), cx).await;
    assert_eq!(
        std::fs::read_to_string(folder.path.join("setup-env")).unwrap(),
        "global-value|project-same|project-value"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_teardown_script_gets_the_global_then_the_project_variables(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let out = fixture.dir.path().join("teardown-env");
    commit_file(&repo, ".kagan/setup", ":\n");
    commit_file(
        &repo,
        ".kagan/teardown",
        &format!("{SHOWN} > '{}'\n", out.display()),
    );
    approve_setup(&fixture, cx).await;
    set_variable(&fixture, "TEST_GLOBAL", false, "global-value", cx).await;
    set_variable(&fixture, "TEST_SAME", false, "global-same", cx).await;
    set_variable(&fixture, "TEST_SAME", true, "project-same", cx).await;
    set_variable(&fixture, "TEST_PROJECT", true, "project-value", cx).await;
    let OpResult::Thread(started) = op(worktree_run(&fixture, Some("notes"), None), cx)
        .await
        .unwrap()
    else {
        panic!("thread")
    };
    op(
        Op::Thread(ThreadOp::Stop {
            id: started.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    wait_for_status(&started.id, ThreadStatus::Idle, cx).await;
    op(
        Op::Thread(ThreadOp::Archive {
            id: started.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    for _ in 0..40 {
        if out.exists() {
            break;
        }
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        std::fs::read_to_string(&out).unwrap(),
        "global-value|project-same|project-value"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
async fn a_kagan_named_branch_takes_the_saved_prefix(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    git_in(&repo, &["branch", "-M", "main"]);
    op(
        Op::Preference(PreferenceOp::Set {
            key: "branch-prefix".into(),
            value: json!("feat/"),
        }),
        cx,
    )
    .await
    .unwrap();
    let OpResult::Thread(started) = op(worktree_run(&fixture, None, None), cx).await.unwrap()
    else {
        panic!("thread")
    };
    let folder = environment_of(&started.environment_id.clone().unwrap(), cx).await;
    let branch = folder.branch.unwrap_or_default();
    assert!(branch.starts_with("feat/"), "{branch}");
}

#[gpui_kit::test]
async fn a_worktree_in_a_personal_project_points_to_the_personal_environment(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::personal(cx).await;
    let spec = EnvironmentSpec::Worktree {
        base_branch: None,
        branch: None,
    };
    let error = op(personal_run(&fixture, "notes", spec), cx)
        .await
        .unwrap_err();
    assert!(
        matches!(&error, OpError::Invalid(text) if text == "git worktrees need a standard project; a personal project uses a personal environment."),
        "{error:?}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
async fn hidden_caller_owned_stopped_clean_thread_deletes_without_approval(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let OpResult::Thread(caller) = op(fixture.run(program()), cx).await.unwrap() else {
        panic!("caller")
    };
    let Op::Thread(ThreadOp::Run(mut run)) = worktree_run(&fixture, Some("ephemeral"), None) else {
        panic!("run")
    };
    run.visibility = Some(kg_domain::Visibility::Hidden);
    run.parent_thread_id = Some(caller.id.clone());
    run.lifecycle_owner_thread_id = Some(caller.id.clone());
    let OpResult::Thread(child) = op(Op::Thread(ThreadOp::Run(run)), cx).await.unwrap() else {
        panic!("child")
    };
    op(
        Op::Thread(ThreadOp::Stop {
            id: child.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    wait_for_status(&child.id, ThreadStatus::Idle, cx).await;
    let (_present, gone) = async_channel::bounded::<()>(1);
    let deleted = cx.update(|cx| {
        Workspace::dispatch_for(
            Op::Thread(ThreadOp::Delete {
                id: child.id.clone(),
                approval_thread_id: Some(caller.id.clone()),
            }),
            Some(crate::Requester::new(gone)),
            cx,
        )
    });
    deleted.await.unwrap();
    assert!(
        op(Op::Thread(ThreadOp::Get { id: child.id }), cx)
            .await
            .is_err()
    );
}

#[cfg(unix)]
#[gpui_kit::test]
async fn hidden_caller_owned_thread_with_dependent_requires_approval(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx).await;
    let repo = repo_dir(&fixture);
    empty_repo(&repo);
    let OpResult::Thread(caller) = op(fixture.run(program()), cx).await.unwrap() else {
        panic!("caller")
    };
    let Op::Thread(ThreadOp::Run(mut run)) = worktree_run(&fixture, Some("ephemeral"), None) else {
        panic!("run")
    };
    run.visibility = Some(kg_domain::Visibility::Hidden);
    run.parent_thread_id = Some(caller.id.clone());
    run.lifecycle_owner_thread_id = Some(caller.id.clone());
    let OpResult::Thread(child) = op(Op::Thread(ThreadOp::Run(run)), cx).await.unwrap() else {
        panic!("child")
    };
    let Op::Thread(ThreadOp::Run(mut dependent_run)) =
        worktree_run(&fixture, Some("dependent"), None)
    else {
        panic!("dependent_run")
    };
    dependent_run.lifecycle_owner_thread_id = Some(child.id.clone());
    let OpResult::Thread(dependent) = op(Op::Thread(ThreadOp::Run(dependent_run)), cx)
        .await
        .unwrap()
    else {
        panic!("dependent")
    };
    op(
        Op::Thread(ThreadOp::Stop {
            id: child.id.clone(),
        }),
        cx,
    )
    .await
    .unwrap();
    wait_for_status(&child.id, ThreadStatus::Idle, cx).await;
    let (gone_sender, gone) = async_channel::bounded::<()>(1);
    let (questions, asked) = async_channel::unbounded();
    let requester = crate::Requester::new(gone).waiting_on(questions);
    let deleting = cx.update(|cx| {
        Workspace::dispatch_for(
            Op::Thread(ThreadOp::Delete {
                id: child.id.clone(),
                approval_thread_id: Some(caller.id.clone()),
            }),
            Some(requester),
            cx,
        )
    });
    cx.run_until_parked();
    assert!(asked.try_recv().is_ok());
    drop(gone_sender);
    assert!(deleting.await.is_err());
    assert!(
        op(Op::Thread(ThreadOp::Get { id: child.id }), cx)
            .await
            .is_ok()
    );
    assert!(
        op(Op::Thread(ThreadOp::Get { id: dependent.id }), cx,)
            .await
            .is_ok()
    );
}
