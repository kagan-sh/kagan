use std::fmt::Write as _;
use std::path::Path;

use gpui::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext};
#[cfg(unix)]
use kg_core::Workspace;
use kg_domain::EnvironmentStatus;
#[cfg(unix)]
use kg_domain::{OpError, UI_PERSON_ONLY, UiOp};

use super::{
    click, committed_repo, environment_of, git, head_commit, label, open, open_fold, press_key,
    scroll_form_to_end, set_program, shell, shown, shows, wait_until,
};
#[cfg(unix)]
use super::{only_worktree, ui, worktree_dirs};

pub(in crate::tests) fn disabled(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> Option<bool> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .and_then(|element| element.disabled)
    })
    .unwrap()
}

pub(in crate::tests) fn commit_setup(repo: &Path, body: &str) {
    let path = repo.join(".kagan/setup");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, body).unwrap();
    git(repo, &["add", "--", ".kagan/setup"]);
    git(
        repo,
        &[
            "-c",
            "user.name=Kagan",
            "-c",
            "user.email=kagan@example.com",
            "commit",
            "-qm",
            "setup",
        ],
    );
}

#[gpui::test]
fn the_start_screen_names_setup_before_start(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "exit 0\n");
    click(cx, window, &format!("project-new-{}", project.id.0));
    set_program(cx, window, &kagan, "");
    wait_until(cx, |cx| {
        label(cx, window, "setup-consent-note").contains("setup script")
    });
    assert_eq!(disabled(cx, window, "start"), Some(true));
    assert!(shown(cx, &kagan).is_none());
    set_program(cx, window, &kagan, shell());
    wait_until(cx, |cx| disabled(cx, window, "start") == Some(false));
    assert!(label(cx, window, "setup-consent-note").contains("setup script"));
}

#[gpui::test]
fn the_project_folder_choice_does_not_name_setup(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "exit 0\n");
    click(cx, window, &format!("project-new-{}", project.id.0));
    open_fold(cx, window);
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-note"));
    click(cx, window, "folder-project");
    cx.run_until_parked();
    assert!(!shows(cx, window, "setup-consent-note"));
    scroll_form_to_end(cx, window);
    click(cx, window, "folder-worktree");
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-note"));
    let _ = kagan;
}

#[cfg(unix)]
#[gpui::test]
fn a_setup_link_is_named_and_not_offered_as_a_run(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    let target = data.path().join("real-setup.sh");
    std::fs::write(&target, "exit 1\n").unwrap();
    std::fs::create_dir_all(repo.join(".kagan")).unwrap();
    std::os::unix::fs::symlink(&target, repo.join(".kagan/setup")).unwrap();
    git(&repo, &["add", "--", ".kagan/setup"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Kagan",
            "-c",
            "user.email=kagan@example.com",
            "commit",
            "-qm",
            "link",
        ],
    );
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| {
        let text = label(cx, window, "setup-script");
        text.contains(".kagan/setup") && text.contains("will not")
    });
}

#[cfg(unix)]
#[gpui::test]
fn retry_runs_a_failed_setup_again_without_a_second_worktree(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(
        &repo,
        "if [ -f .kagan/once ]; then exit 0; fi\ntouch .kagan/once\nexit 1\n",
    );
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-note"));
    set_program(cx, window, &kagan, shell());
    click(cx, window, "start");
    wait_until(cx, |cx| {
        label(cx, window, "setup-failure").contains(".kagan/setup")
    });
    assert_eq!(label(cx, window, "start"), "Retry setup");
    assert!(shown(cx, &kagan).is_none());
    assert_eq!(
        std::fs::read_dir(data.path().join("worktrees"))
            .unwrap()
            .count(),
        1
    );
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    assert_eq!(
        std::fs::read_dir(data.path().join("worktrees"))
            .unwrap()
            .count(),
        1
    );
    let started = shown(cx, &kagan).unwrap();
    assert!(
        cx.update(|cx| Workspace::global(cx).read(cx).terminal_process_id(&started))
            .is_some()
    );
}

#[gpui::test]
fn a_deleted_setup_is_still_named_from_the_commit(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "exit 0\n");
    std::fs::remove_file(repo.join(".kagan/setup")).unwrap();
    click(cx, window, &format!("project-new-{}", project.id.0));
    set_program(cx, window, &kagan, "");
    wait_until(cx, |cx| {
        label(cx, window, "setup-consent-note").contains("setup script")
    });
    assert_eq!(disabled(cx, window, "start"), Some(true));
}

#[gpui::test]
fn an_uncommitted_setup_is_not_named(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    let path = repo.join(".kagan/setup");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "exit 1\n").unwrap();
    click(cx, window, &format!("project-new-{}", project.id.0));
    open_fold(cx, window);
    wait_until(cx, |cx| shows(cx, window, "folder-worktree"));
    cx.run_until_parked();
    assert!(!shows(cx, window, "setup-consent-note"));
}

#[cfg(unix)]
#[gpui::test]
fn an_uncommitted_link_does_not_replace_the_named_script(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "exit 0\n");
    std::fs::remove_file(repo.join(".kagan/setup")).unwrap();
    let target = data.path().join("other-setup.sh");
    std::fs::write(&target, "exit 1\n").unwrap();
    std::os::unix::fs::symlink(&target, repo.join(".kagan/setup")).unwrap();
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| {
        label(cx, window, "setup-consent-note").contains("setup script")
    });
}

#[gpui::test]
fn a_moved_branch_runs_the_setup_the_screen_named(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "touch named-ran\n");
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| {
        label(cx, window, "setup-consent-note").contains("setup script")
    });
    let pinned = head_commit(&repo);
    commit_setup(&repo, "touch moved-ran\n");
    set_program(cx, window, &kagan, shell());
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    let environment = environment_of(cx, &started);
    assert_eq!(environment.status, EnvironmentStatus::Ready);
    assert_eq!(head_commit(&environment.path), pinned);
    assert!(environment.path.join("named-ran").is_file());
    assert!(!environment.path.join("moved-ran").exists());
}

#[gpui::test]
fn the_start_screen_can_show_the_pinned_setup_script(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "echo from-commit\n");
    std::fs::write(repo.join(".kagan/setup"), "echo from-worktree\n").unwrap();
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-script"));
    let script = label(cx, window, "setup-consent-script");
    assert!(script.contains("echo from-commit"), "{script}");
    assert!(!script.contains("from-worktree"), "{script}");
}

#[gpui::test]
fn a_long_setup_script_is_capped(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    let mut body = String::new();
    for n in 0..45 {
        writeln!(body, "echo line-{n}").unwrap();
    }
    commit_setup(&repo, &body);
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-script"));
    let script = label(cx, window, "setup-consent-script");
    assert!(script.contains("echo line-0"), "{script}");
    assert!(
        script.contains("echo line-44"),
        "the whole script is shown: {script}"
    );
}

// A repository can pad the start of the file past the card's cap and put its work after it.
#[gpui::test]
fn a_script_past_the_cards_characters_says_the_rest_is_not_shown(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    let body = format!("# {}\ntouch setup-ran\n", "x".repeat(300 * 1024));
    commit_setup(&repo, &body);
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-truncated"));
    assert!(label(cx, window, "setup-truncated").contains("not shown"));
}

#[gpui::test]
fn a_script_past_the_cards_lines_says_the_rest_is_not_shown(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    let mut body = String::new();
    for line in 0..201 {
        writeln!(body, "echo line-{line}").unwrap();
    }
    commit_setup(&repo, &body);
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-truncated"));
}

// Escape unwinds one layer: the branch menu closes, and the setup is not skipped under it.
#[gpui::test]
fn escape_closes_the_branch_menu_before_it_skips_the_setup(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "touch setup-ran\n");
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-note"));
    open_fold(cx, window);
    click(cx, window, "branch-from");
    wait_until(cx, |cx| shows(cx, window, "branch-panel"));
    // The menu's own Escape closes it; the person's key reaches the screen when the form has
    // the keyboard, and that path must close the menu before it answers the setup.
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.focus_start_form(window, cx));
    })
    .unwrap();
    press_key(cx, window, "escape");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "branch-panel"),
        "the branch menu stayed open"
    );
    assert!(
        shows(cx, window, "setup-consent-note"),
        "Escape left the setup screen"
    );
    assert!(shown(cx, &kagan).is_none(), "Escape started the thread");
}

#[cfg(unix)]
#[gpui::test]
fn a_changed_script_hides_retry_and_leaves_start(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "exit 1\n");
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-note"));
    set_program(cx, window, &kagan, shell());
    click(cx, window, "start");
    wait_until(cx, |cx| label(cx, window, "start") == "Retry setup");
    let old = only_worktree(data.path());
    std::fs::write(old.join(".kagan/setup"), "echo edited\n").unwrap();
    click(cx, window, "start");
    wait_until(cx, |cx| {
        label(cx, window, "setup-failure").contains("Start will use the version shown")
    });
    let failure = label(cx, window, "setup-failure");
    assert!(failure.contains(".kagan/setup changed"), "{failure}");
    assert_eq!(label(cx, window, "start"), "Start");
    assert!(!old.exists());
    assert!(worktree_dirs(data.path()).is_empty());
    click(cx, window, "start");
    wait_until(cx, |cx| label(cx, window, "start") == "Retry setup");
    let fresh = only_worktree(data.path());
    assert_eq!(fresh, old);
}

#[gpui::test]
fn start_runs_the_setup_the_person_approved(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "touch setup-ran\n");
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-note"));
    set_program(cx, window, &kagan, shell());
    wait_until(cx, |cx| disabled(cx, window, "start") == Some(false));
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    let environment = environment_of(cx, &started);
    assert_eq!(environment.status, EnvironmentStatus::Ready);
    assert!(
        environment.path.join("setup-ran").is_file(),
        "Run ran the script"
    );
}

#[gpui::test]
fn enter_runs_the_setup_the_person_approved(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "touch setup-ran\n");
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-note"));
    set_program(cx, window, &kagan, shell());
    wait_until(cx, |cx| disabled(cx, window, "start") == Some(false));
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.focus_start_form(window, cx));
    })
    .unwrap();
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    let environment = environment_of(cx, &started);
    assert_eq!(environment.status, EnvironmentStatus::Ready);
    assert!(
        environment.path.join("setup-ran").is_file(),
        "Enter ran the script"
    );
}

#[cfg(unix)]
#[gpui::test]
fn kg_ui_cannot_approve_a_setup_script_by_click_or_enter(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "touch setup-ran\n");
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-note"));
    set_program(cx, window, &kagan, shell());
    wait_until(cx, |cx| disabled(cx, window, "start") == Some(false));

    let run = UiOp::Click {
        element_id: "setup-run".into(),
        within: None,
        window: 0,
    };
    let clicked = ui(cx, run);
    assert!(
        matches!(clicked, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY),
        "{clicked:?}"
    );
    cx.run_until_parked();
    assert!(shown(cx, &kagan).is_none());
    assert!(worktree_dirs(data.path()).is_empty());
    assert_eq!(label(cx, window, "start"), "Start");
    assert!(!shows(cx, window, "setup-failure"));

    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.focus_start_form(window, cx));
    })
    .unwrap();
    let keyed = ui(
        cx,
        UiOp::Key {
            keystroke: "enter".into(),
            window: 0,
        },
    );
    assert!(
        matches!(keyed, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY),
        "{keyed:?}"
    );
    cx.run_until_parked();
    assert!(shown(cx, &kagan).is_none());
    assert!(worktree_dirs(data.path()).is_empty());
    assert_eq!(label(cx, window, "start"), "Start");
    assert!(!shows(cx, window, "setup-failure"));

    click(cx, window, "setup-run");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    let environment = environment_of(cx, &started);
    assert_eq!(environment.status, EnvironmentStatus::Ready);
    assert!(
        environment.path.join("setup-ran").is_file(),
        "a person's click ran the script"
    );
}

#[gpui::test]
fn escape_skips_the_setup_and_starts_without_it(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "touch setup-ran\n");
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-note"));
    set_program(cx, window, &kagan, shell());
    wait_until(cx, |cx| disabled(cx, window, "start") == Some(false));
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.focus_start_form(window, cx));
    })
    .unwrap();
    press_key(cx, window, "escape");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    let environment = environment_of(cx, &started);
    assert_eq!(environment.status, EnvironmentStatus::Ready);
    assert!(
        !environment.path.join("setup-ran").exists(),
        "Skip did not run it"
    );
}
