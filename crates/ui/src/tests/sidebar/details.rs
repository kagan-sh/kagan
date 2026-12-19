use gpui::{AppContext as _, TestAppContext};

use crate::kagan::changes::POLL;
use crate::tests::kagan::{
    bounds_of, click, open, present, repo_thread, run_shell, show_panels, shows, value_of,
    wait_until,
};

fn head(repo: &std::path::Path) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[gpui::test]
fn details_shows_the_folder_program_and_branch_of_the_thread(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_, repo) = repo_thread(cx, window, data.path());
    click(cx, window, "details-header");
    wait_until(cx, |cx| present(cx, window, "details-branch"));
    let branch = head(&repo);
    assert_eq!(value_of(cx, window, "details-branch"), Some(branch.clone()));
    assert_eq!(
        value_of(cx, window, "details-base"),
        Some(format!("{branch} · up to date"))
    );
    let folder = value_of(cx, window, "details-folder").unwrap();
    assert!(folder.ends_with("/repo"), "{folder}");
    assert_eq!(
        value_of(cx, window, "details-environment").as_deref(),
        Some("Project folder")
    );
    assert_eq!(
        value_of(cx, window, "details-program").as_deref(),
        Some("/bin/sh")
    );
    assert!(present(cx, window, "details-commits"));

    click(cx, window, "details-copy-folder");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied, value_of(cx, window, "details-folder"));

    std::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["checkout", "-qb", "topic"])
        .status()
        .unwrap();
    wait_until(cx, |cx| {
        cx.executor().advance_clock(POLL);
        value_of(cx, window, "details-branch").as_deref() == Some("topic")
    });
}

#[gpui::test]
fn details_wraps_a_long_folder_path_instead_of_cutting_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    // The folder's own name is long enough to need a second line whatever a runner's temp folder
    // is called, so the test reads the wrap and not that name's length.
    let deep = data
        .path()
        .join("a-folder-name-that-is-far-too-long-to-fit-one-line-of-the-details-row");
    repo_thread(cx, window, &deep);
    click(cx, window, "details-header");
    wait_until(cx, |cx| present(cx, window, "details-folder"));
    let folder = bounds_of(cx, window, "details-folder");
    let program = bounds_of(cx, window, "details-program");
    assert!(
        folder.size.height > program.size.height,
        "the whole path wraps: folder {folder:?}, program {program:?}"
    );
}

#[gpui::test]
fn details_says_when_the_folder_is_not_git(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    click(cx, window, "details-header");
    wait_until(cx, |cx| present(cx, window, "details-not-git"));
    assert!(shows(cx, window, "details"));
}

#[gpui::test]
fn a_review_page_still_refreshes_the_open_details_tab(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "details-header");
    wait_until(cx, |cx| present(cx, window, "details-branch"));
    let branch = head(&repo);
    assert_eq!(
        cx.update(|cx| kagan.read(cx).details_branch_for_test(cx)),
        Some(branch)
    );
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |this, cx| {
            this.open_review_for_test("notes.txt", window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "review"));
    std::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["checkout", "-qb", "topic"])
        .status()
        .unwrap();
    wait_until(cx, |cx| {
        cx.executor().advance_clock(POLL);
        cx.update(|cx| kagan.read(cx).details_branch_for_test(cx))
            .as_deref()
            == Some("topic")
    });
}
