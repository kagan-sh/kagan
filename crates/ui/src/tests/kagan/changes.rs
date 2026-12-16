use std::path::{Path, PathBuf};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyWindowHandle, TestAppContext};
use kg_core::Workspace;
use kg_domain::{EnvironmentSpec, Link, Op, OpResult, Project, RepoNote, Run, ThreadId, ThreadOp};

use super::{
    add_project, click, focused_of, git, label, open, present, press_key, repo_thread, shell,
    show_panels, shows, value_of, wait_until,
};

fn init_repo(path: &Path, files: &[(&str, &str)]) {
    init_repo_on(path, "main", files);
}

fn init_repo_on(path: &Path, branch: &str, files: &[(&str, &str)]) {
    std::fs::create_dir_all(path).unwrap();
    git(path, &["init", "-q", "-b", branch]);
    for (name, body) in files {
        std::fs::write(path.join(name), body).unwrap();
    }
    git(path, &["add", "."]);
    git(path, &["commit", "-qm", "start"]);
}

fn start_thread(cx: &mut TestAppContext, project: &Project) -> ThreadId {
    let run = Run {
        link: Link::Terminal,
        project_id: project.id.clone(),
        program: shell().into(),
        title: None,
        environment: EnvironmentSpec::ProjectDefault,
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    };
    let task = cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Run(Box::new(run))), cx));
    let OpResult::Thread(thread) = cx.foreground_executor().block_test(task).unwrap() else {
        panic!("thread");
    };
    cx.run_until_parked();
    thread.id
}

fn thread_in(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    folder: &Path,
) -> (Project, ThreadId) {
    let project = add_project(cx, folder);
    let id = start_thread(cx, &project);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    click(cx, window, "changes-header");
    (project, id)
}

fn worktree(path: &Path, dest: &Path, branch: &str) {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["worktree", "add", "-q", "-b", branch])
        .arg(dest)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn folder(cx: &mut TestAppContext) -> (AnyWindowHandle, tempfile::TempDir, PathBuf) {
    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("project");
    std::fs::create_dir_all(&folder).unwrap();
    (window, data, folder)
}

#[gpui_kit::test]
fn sections_render_with_counts_fold_and_pick_a_worktree(cx: &mut TestAppContext) {
    let (window, data, root) = folder(cx);
    init_repo(&root.join("api"), &[("api.txt", "one\n")]);
    init_repo(&root.join("web"), &[("web.txt", "one\n")]);
    init_repo(&root.join("docs"), &[("docs.txt", "one\n")]);
    let wt = data.path().join("api-wt");
    worktree(&root.join("api"), &wt, "fix-i18n");
    let (_project, _id) = thread_in(cx, window, &root);
    std::fs::write(root.join("api").join("api.txt"), "one\ntwo\n").unwrap();
    std::fs::write(root.join("web").join("web.txt"), "two\n").unwrap();
    std::fs::write(wt.join("wt.txt"), "worktree\n").unwrap();
    cx.executor().advance_clock(crate::kagan::changes::POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, "change-api/api.txt") && shows(cx, window, "change-web/web.txt")
    });
    assert_eq!(
        value_of(cx, window, "changes-repo-stats-api").as_deref(),
        Some("+1 · 1")
    );
    assert_eq!(
        value_of(cx, window, "changes-repo-stats-web").as_deref(),
        Some("+1 −1 · 1")
    );
    assert_eq!(
        value_of(cx, window, "changes-repos-clean").as_deref(),
        Some("1 repo has no changes: docs")
    );
    assert!(!shows(cx, window, "change-api/wt.txt"));

    click(cx, window, "changes-repo-toggle-web");
    assert!(!shows(cx, window, "change-web/web.txt"));
    assert!(shows(cx, window, "change-api/api.txt"));
    click(cx, window, "changes-repo-toggle-web");
    assert!(shows(cx, window, "change-web/web.txt"));

    click(cx, window, "changes-worktree-api");
    wait_until(cx, |cx| shows(cx, window, "changes-worktree-api-1"));
    assert!(shows(cx, window, "changes-worktree-api-0"));
    click(cx, window, "changes-worktree-api-1");
    wait_until(cx, |cx| shows(cx, window, "change-api/wt.txt"));
    assert!(!shows(cx, window, "change-api/api.txt"));
    assert!(shows(cx, window, "change-web/web.txt"));
    assert_eq!(
        value_of(cx, window, "changes-repo-stats-api").as_deref(),
        Some("+1 · 1")
    );
}

#[gpui_kit::test]
fn the_fold_chevron_is_a_tab_stop_and_enter_and_space_fold_a_section(cx: &mut TestAppContext) {
    let (window, _data, root) = folder(cx);
    init_repo(&root.join("api"), &[("api.txt", "one\n")]);
    init_repo(&root.join("web"), &[("web.txt", "one\n")]);
    let (_project, _id) = thread_in(cx, window, &root);
    std::fs::write(root.join("api").join("api.txt"), "one\ntwo\n").unwrap();
    std::fs::write(root.join("web").join("web.txt"), "two\n").unwrap();
    cx.executor().advance_clock(crate::kagan::changes::POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, "change-api/api.txt") && shows(cx, window, "change-web/web.txt")
    });

    for _ in 0..5 {
        if focused_of(cx, window, "changes-header") == Some(true) {
            break;
        }
        press_key(cx, window, "f6");
    }
    assert_eq!(focused_of(cx, window, "changes-header"), Some(true));
    let mut reached = false;
    for _ in 0..80 {
        press_key(cx, window, "tab");
        if focused_of(cx, window, "changes-repo-toggle-web") == Some(true) {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab never reached the web section's fold chevron");
    press_key(cx, window, "enter");
    assert!(!shows(cx, window, "change-web/web.txt"));
    assert!(shows(cx, window, "change-api/api.txt"));
    assert_eq!(
        focused_of(cx, window, "changes-repo-toggle-web"),
        Some(true)
    );
    press_key(cx, window, "space");
    assert!(shows(cx, window, "change-web/web.txt"));
    assert_eq!(
        focused_of(cx, window, "changes-repo-toggle-web"),
        Some(true)
    );
}

#[gpui_kit::test]
fn a_no_base_note_is_muted_and_a_read_failure_is_danger(cx: &mut TestAppContext) {
    let _opened = open(cx);
    cx.update(|cx| {
        assert_eq!(
            crate::kagan::changes::note_color(&RepoNote::NoBase, cx),
            cx.theme().muted_foreground
        );
        assert_eq!(
            crate::kagan::changes::note_color(&RepoNote::Failed("broken".into()), cx),
            cx.theme().danger
        );
    });
}

#[gpui_kit::test]
fn one_bad_repository_shows_its_error_and_the_others_render(cx: &mut TestAppContext) {
    let (window, _data, root) = folder(cx);
    init_repo(&root.join("api"), &[("api.txt", "one\n")]);
    git(&root.join("api"), &["checkout", "-qb", "topic"]);
    std::fs::write(root.join("api").join("api.txt"), "one\ntwo\n").unwrap();
    git(&root.join("api"), &["commit", "-qam", "topic"]);
    init_repo_on(&root.join("legacy"), "trunk", &[("legacy.txt", "one\n")]);
    let (_project, _id) = thread_in(cx, window, &root);
    std::fs::write(root.join("api").join("api.txt"), "one\ntwo\nthree\n").unwrap();
    click(cx, window, "changes-scope-branch");
    wait_until(cx, |cx| {
        (shows(cx, window, "change-api/api.txt") && shows(cx, window, "changes-repo-error-legacy"))
            || shows(cx, window, "changes-error")
    });
    assert!(!shows(cx, window, "changes-error"));
    let error = label(cx, window, "changes-repo-error-legacy");
    assert!(error.contains("no base branch"), "{error}");
    assert!(error.contains("Uncommitted"), "{error}");
    assert!(!present(cx, window, "changes-repo-error-api"));
    assert!(!present(cx, window, "changes-repos-clean"));
}

#[gpui_kit::test]
fn clean_repositories_fold_into_one_line(cx: &mut TestAppContext) {
    let (window, _data, root) = folder(cx);
    init_repo(&root.join("api"), &[("api.txt", "one\n")]);
    init_repo(&root.join("infra"), &[("infra.txt", "one\n")]);
    init_repo(&root.join("docs"), &[("docs.txt", "one\n")]);
    let (_project, _id) = thread_in(cx, window, &root);
    std::fs::write(root.join("api").join("api.txt"), "one\ntwo\n").unwrap();
    cx.executor().advance_clock(crate::kagan::changes::POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "change-api/api.txt"));
    assert_eq!(
        value_of(cx, window, "changes-repos-clean").as_deref(),
        Some("2 repos have no changes: docs, infra")
    );
    assert!(!shows(cx, window, "change-infra/infra.txt"));
    assert!(!shows(cx, window, "change-docs/docs.txt"));
}

#[gpui_kit::test]
fn a_chosen_worktree_belongs_to_its_thread(cx: &mut TestAppContext) {
    let (window, data, root) = folder(cx);
    init_repo(&root.join("api"), &[("api.txt", "one\n")]);
    init_repo(&root.join("web"), &[("web.txt", "one\n")]);
    let wt = data.path().join("api-wt");
    worktree(&root.join("api"), &wt, "fix-i18n");
    let (project, first) = thread_in(cx, window, &root);
    std::fs::write(root.join("api").join("api.txt"), "one\ntwo\n").unwrap();
    std::fs::write(root.join("web").join("web.txt"), "two\n").unwrap();
    std::fs::write(wt.join("wt.txt"), "worktree\n").unwrap();
    cx.executor().advance_clock(crate::kagan::changes::POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "change-api/api.txt"));
    click(cx, window, "changes-worktree-api");
    wait_until(cx, |cx| shows(cx, window, "changes-worktree-api-1"));
    click(cx, window, "changes-worktree-api-1");
    wait_until(cx, |cx| shows(cx, window, "change-api/wt.txt"));

    let second = start_thread(cx, &project);
    click(cx, window, &format!("thread-{}", second.0));
    show_panels(cx, window);
    click(cx, window, "changes-header");
    wait_until(cx, |cx| shows(cx, window, "change-api/api.txt"));
    assert!(!shows(cx, window, "change-api/wt.txt"));

    click(cx, window, &format!("thread-{}", first.0));
    wait_until(cx, |cx| shows(cx, window, "change-api/wt.txt"));
    assert!(!shows(cx, window, "change-api/api.txt"));
    assert!(shows(cx, window, "change-web/web.txt"));
}

#[gpui_kit::test]
fn one_repo_folder_has_no_section_header(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    assert!(!shows(cx, window, "changes-repo-repo"));
    assert!(!shows(cx, window, "changes-repo-stats-repo"));
    assert!(!shows(cx, window, "changes-repo-"));
    assert!(!shows(cx, window, "changes-repo-stats-"));
    assert!(shows(cx, window, "changes-open-review"));
}

#[gpui_kit::test]
fn no_repository_shows_the_empty_state_and_its_hint(cx: &mut TestAppContext) {
    let (window, _data, root) = folder(cx);
    std::fs::create_dir(root.join("plain")).unwrap();
    let (_project, _id) = thread_in(cx, window, &root);
    wait_until(cx, |cx| shows(cx, window, "changes-not-git"));
    assert_eq!(label(cx, window, "changes-not-git"), "Not a git folder.");
    assert!(
        label(cx, window, "changes-not-git-line").contains("one folder down"),
        "{}",
        label(cx, window, "changes-not-git-line")
    );
}

#[gpui_kit::test]
fn details_lists_the_repositories_found_in_the_folder(cx: &mut TestAppContext) {
    let (window, _data, root) = folder(cx);
    init_repo(&root.join("api"), &[("api.txt", "one\n")]);
    init_repo(&root.join("web"), &[("web.txt", "one\n")]);
    git(&root.join("web"), &["checkout", "-qb", "topic"]);
    let (_project, _id) = thread_in(cx, window, &root);
    click(cx, window, "details-header");
    wait_until(cx, |cx| present(cx, window, "details-repos"));
    assert_eq!(
        value_of(cx, window, "details-repo-api").as_deref(),
        Some("api · main")
    );
    assert_eq!(
        value_of(cx, window, "details-repo-web").as_deref(),
        Some("web · topic")
    );
    assert!(!present(cx, window, "details-not-git"));
}
