use std::fmt::Write as _;

use super::chord;
use crate::kagan::review_read;
#[cfg(unix)]
use crate::kagan::screen_read;
#[cfg(unix)]
use std::time::Duration;

use gpui_kit::point;
use gpui_kit::{AppContext as _, ElementId, TestAppContext, px, size};
use kg_core::Workspace;
#[cfg(unix)]
use kg_domain::ThreadStatus;
use kg_domain::{EnvironmentSpec, Op, OpResult, ProjectId, Run, ThreadOp, Visibility};

use crate::kagan::changes::POLL;

#[cfg(unix)]
use super::notice_of;
use gpui_kit::component::ActiveTheme as _;

use super::{
    add_project, approvals_waiting, border_at_row, click, focused_of, git, hover_to, label, open,
    present, quad_at_row, repo_thread, run_shell, selected_of, shell, shows, two_changes, value_of,
    wait_until,
};
#[cfg(unix)]
use super::{committed_repo, show_panels};
#[cfg(unix)]
use super::{grid_text, line, run_program, thread_status};

#[gpui_kit::test]
fn remove_project_focuses_cancel_in_the_narrow_questions_panel(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("project-to-forget");
    std::fs::create_dir(&folder).unwrap();
    let project = add_project(cx, &folder);
    let removing = cx.update(|cx| {
        Workspace::dispatch(
            Op::Project(kg_domain::ProjectOp::Remove { id: project.id }),
            cx,
        )
    });
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    let asked = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .unwrap()
            .clone()
    });
    assert_eq!(asked.options[0].label, "Cancel");
    assert_eq!(asked.options[1].label, "Remove");
    let cancel = format!("answer-{}-decline", asked.id);
    let remove = format!("answer-{}-approve", asked.id);
    // The question drew the panels over the center; the toggle turns that into the column.
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-sidebar"));
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    click(cx, window, "right-sidebar-toggle");
    assert_eq!(focused_of(cx, window, &cancel), Some(true));
    assert_ne!(focused_of(cx, window, &remove), Some(true));
    let answered =
        cx.update(|cx| Workspace::answer_standalone(asked.id.clone(), "decline".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    assert!(cx.foreground_executor().block_test(removing).is_err());
}

#[gpui_kit::test]
fn review_tree_filter_fold_and_viewed(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    two_changes(cx, window, &repo);
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/other.txt"), "other\n").unwrap();
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "change-src/other.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review-file-src/other.txt"));
    assert!(shows(cx, window, "review-folder-src"));
    let fold = (0..40)
        .map(|n| format!("review-fold-{n}"))
        .find(|id| shows(cx, window, id))
        .expect("a folded run");
    click(cx, window, &fold);
    assert!(!shows(cx, window, &fold));
    wait_until(cx, |cx| {
        selected_of(cx, window, "review-viewed") == Some(false)
    });
    click(cx, window, "review-viewed");
    assert_eq!(selected_of(cx, window, "review-viewed"), Some(true));
    std::fs::write(repo.join("notes.txt"), "changed again\n").unwrap();
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        selected_of(cx, window, "review-viewed") == Some(false)
    });
    click(cx, window, "review-filter");
    cx.simulate_input(window, "other");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "review-filter").as_deref(),
        Some("other")
    );
    assert!(shows(cx, window, "review-file-src/other.txt"));
    assert!(!shows(cx, window, "review-file-notes.txt"));
    click(cx, window, "review-path");
    assert!(!shows(cx, window, "review-folder-src"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn review_tree_keyboard_follows_visible_rows(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/other.txt"), "other\n").unwrap();
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "change-src/other.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review-folder-src"));
    cx.simulate_keystrokes(window, "k");
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "review-file-src/other.txt"),
        Some(true)
    );
    cx.simulate_keystrokes(window, "j");
    cx.run_until_parked();
    assert_eq!(selected_of(cx, window, "review-file-notes.txt"), Some(true));
    click(cx, window, "review-file-src/other.txt");
    cx.simulate_keystrokes(window, "j");
    cx.run_until_parked();
    assert_eq!(selected_of(cx, window, "review-file-notes.txt"), Some(true));
    click(cx, window, "review-folder-src");
    cx.simulate_keystrokes(window, "right");
    cx.run_until_parked();
    assert!(shows(cx, window, "review-file-src/other.txt"));
    cx.simulate_keystrokes(window, "down");
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, "review-file-src/other.txt"),
        Some(true)
    );
    cx.simulate_keystrokes(window, "end enter");
    cx.run_until_parked();
    assert_eq!(selected_of(cx, window, "review-file-notes.txt"), Some(true));
}

#[gpui_kit::test]
fn open_review_takes_the_keyboard_so_j_moves_at_once(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    std::fs::write(repo.join("other.txt"), "other\n").unwrap();
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    cx.simulate_window_resize(window, size(px(480.), px(720.)));
    cx.run_until_parked();
    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| shows(cx, window, "change-other.txt"));
    click(cx, window, "changes-open-review");
    cx.run_until_parked();
    let first = label(cx, window, "review");
    cx.simulate_keystrokes(window, "j");
    cx.run_until_parked();
    assert_ne!(label(cx, window, "review"), first);
}

#[cfg(unix)]
#[gpui_kit::test]
fn review_comments_are_pasted_without_submitting(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    click(cx, window, "comment-New-2");
    cx.simulate_input(window, "Please check this");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "review-comment-input").as_deref(),
        Some("Please check this")
    );
    assert_eq!(
        crate::tests::plugin::panels::disabled_of(cx, window, "review-send"),
        Some(true)
    );
    click(cx, window, "review-add-comment");
    assert!(!shows(cx, window, "review-add-comment"));
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(kagan.read(cx))),
        1
    );
    assert_eq!(
        crate::tests::plugin::panels::disabled_of(cx, window, "review-send"),
        Some(false)
    );
    click(cx, window, "comment-New-2");
    cx.simulate_keystrokes(
        window,
        if cfg!(target_os = "macos") {
            "cmd-enter"
        } else {
            "ctrl-enter"
        },
    );
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    assert!(!shows(cx, window, "review"));
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    // The terminal wraps the pasted line at its width.
    let screen = grid_text(cx, &kagan).replace('\n', "");
    assert!(screen.contains("Please check this"), "{screen}");
    assert!(!screen.contains("command not found"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn sending_review_adds_the_focused_draft(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    click(cx, window, "comment-New-2");
    cx.simulate_input(window, "draft sent directly");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("SendReview"));
    wait_until(cx, |cx| !shows(cx, window, "review"));
    wait_until(cx, |cx| grid_text(cx, &kagan).contains("directly"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn review_discard_clears_saved_comments(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    click(cx, window, "comment-New-2");
    cx.simulate_input(window, "A note");
    click(cx, window, "review-add-comment");
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(kagan.read(cx))),
        1
    );
    click(cx, window, "review-discard");
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(kagan.read(cx))),
        0
    );
    assert_eq!(
        crate::tests::plugin::panels::disabled_of(cx, window, "review-send"),
        Some(true)
    );
    click(cx, window, "review-undo-discard");
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(kagan.read(cx))),
        1
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_comment_box_fits_the_minimum_window(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    cx.simulate_window_resize(window, size(px(528.), px(720.)));
    cx.run_until_parked();
    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    click(cx, window, "comment-New-2");
    wait_until(cx, |cx| shows(cx, window, "review-comment-input"));
    let (x, width) =
        crate::tests::sidebar::layout::span(cx, window, "review-comment-input").expect("the box");
    assert!(
        x >= 0. && x + width <= 528.5,
        "box {x}+{width} leaves the window"
    );
}

#[gpui_kit::test]
fn review_comment_keys_add_and_cancel(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    click(cx, window, "comment-New-2");
    cx.simulate_input(window, "first");
    cx.simulate_keystrokes(window, "shift-enter");
    cx.simulate_input(window, "second");
    assert_eq!(
        value_of(cx, window, "review-comment-input").as_deref(),
        Some("first\nsecond")
    );
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(kagan.read(cx))),
        1
    );
    click(cx, window, "comment-New-2");
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "review-comment-input"));
    assert!(shows(cx, window, "review"));
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(kagan.read(cx))),
        1
    );
    click(cx, window, "review-remove-0");
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(kagan.read(cx))),
        0
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn review_draft_keeps_its_file_and_survives_closing(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    std::fs::write(repo.join("other.txt"), "other\n").unwrap();
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, "change-notes.txt") && shows(cx, window, "change-other.txt")
    });
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    click(cx, window, "comment-New-2");
    cx.simulate_input(window, "keep this draft");
    cx.run_until_parked();
    click(cx, window, "review-file-other.txt");
    assert!(!shows(cx, window, "review-add-comment"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review-comment-input"));
    assert_eq!(
        value_of(cx, window, "review-comment-input").as_deref(),
        Some("keep this draft")
    );
    click(cx, window, "review-add-comment");
    click(cx, window, "review-send");
    wait_until(cx, |cx| !shows(cx, window, "review"));
    wait_until(cx, |cx| grid_text(cx, &kagan).contains("keep this draft"));
    let screen = grid_text(cx, &kagan);
    assert!(screen.contains("file: notes.txt"), "{screen}");
    assert!(screen.contains("scope: uncommitted"), "{screen}");
}

// A chat thread has no terminal, so the footer names its chat and sending puts the comments in
// the box, where the person reads and sends them.
#[cfg(unix)]
#[gpui_kit::test]
fn a_chats_review_sends_into_its_box(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    std::fs::write(repo.join("notes.txt"), "one\ntwo\n").unwrap();
    let id = seed_chat_in(data.path(), &project.id, &repo);
    // A running chat's box takes typing, so the test can see where its caret waited.
    let store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
    store
        .set_thread_status(&id, ThreadStatus::Active, kg_domain::Timestamp(1))
        .unwrap();
    drop(store);
    // The chat was written straight to the store, so one op reads the workspace again.
    let read = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::SetPinned {
                id: id.clone(),
                pinned: false,
            }),
            cx,
        )
    });
    let _ = cx.foreground_executor().block_test(read);
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "chat-prompt"));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    assert_eq!(
        label(cx, window, "review-send"),
        "Send review to chat",
        "a chat thread's primary names the chat it sends to"
    );
    click(cx, window, "comment-New-2");
    cx.simulate_input(window, "keep this draft");
    click(cx, window, "review-add-comment");
    click(cx, window, "review-send");
    wait_until(cx, |cx| !shows(cx, window, "review"));
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").is_some_and(|text| text.contains("keep this draft"))
    });
    // The caret waits after the comments, so the next word is typed at the draft's end.
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));
    cx.simulate_input(window, "and this one");
    cx.run_until_parked();
    let text = value_of(cx, window, "chat-prompt").expect("the box");
    assert!(
        text.ends_with("and this one"),
        "the comments came after the caret: {text:?}"
    );
}

// An idle chat thread in `project`, working in `folder`, written straight to the store: a test
// starts no agent.
#[cfg(unix)]
fn seed_chat_in(
    data: &std::path::Path,
    project: &ProjectId,
    folder: &std::path::Path,
) -> kg_domain::ThreadId {
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    let id = kg_domain::ThreadId("thr_review_chat".into());
    let environment = kg_domain::EnvironmentId("env_review_chat".into());
    store
        .put_environment(&kg_domain::Environment {
            id: environment.clone(),
            project_id: project.clone(),
            path: folder.to_path_buf(),
            status: kg_domain::EnvironmentStatus::Ready,
            provider: kg_domain::EnvironmentProvider::Worktree,
            branch: None,
            base_branch: None,
            retire_at: None,
            error: None,
        })
        .unwrap();
    store
        .put_thread(&kg_domain::Thread {
            id: id.clone(),
            project_id: project.clone(),
            environment_id: Some(environment),
            title: "Chat under review".into(),
            title_locked: false,
            provider: "opencode".into(),
            link: kg_domain::Link::Acp,
            status: kg_domain::ThreadStatus::Idle,
            visibility: Visibility::Visible,
            parent_thread_id: None,
            quiet: false,
            notify: kg_domain::ThreadNotify::Default,
            lifecycle_owner_thread_id: None,
            section_id: None,
            pinned: false,
            last_read_at: None,
            latest_attention_at: kg_domain::Timestamp(0),
            mark: kg_domain::ThreadMark::None,
            archived_at: None,
            created_at: kg_domain::Timestamp(0),
            updated_at: kg_domain::Timestamp(0),
        })
        .unwrap();
    id
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_review_the_program_cannot_take_keeps_its_notes(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    click(cx, window, "comment-New-2");
    cx.simulate_input(window, "kept");
    click(cx, window, "review-add-comment");
    let exit = ThreadOp::Input {
        id: thread.clone(),
        text: line("exit"),
        terminal: None,
        attachments: Vec::new(),
    };
    let exited = cx.update(|cx| Workspace::dispatch(Op::Thread(exit), cx));
    cx.foreground_executor().block_test(exited).unwrap();
    wait_until(cx, |cx| thread_status(cx, &thread) == ThreadStatus::Idle);
    click(cx, window, "review-send");
    wait_until(cx, |cx| {
        notice_of(cx, &kagan).is_some_and(|notice| notice.contains("ended"))
    });
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review"));
    assert_eq!(
        cx.update(|cx| review_read::review_note_count(kagan.read(cx))),
        1
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_held_paste_reaches_the_program_after_its_new_size(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_program(
        cx,
        "/bin/sh -c \"stty -icanon -echo min 1; echo ready; dd bs=1 count=1 2>/dev/null >/dev/null; echo size $(stty size) end; exec sleep 60\"",
    );
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| grid_text(cx, &kagan).contains("ready"));
    cx.simulate_keystrokes(window, &chord("OpenSettings"));
    cx.run_until_parked();
    assert!(shows(cx, window, "settings-page"));
    let view = cx
        .update(|cx| screen_read::terminal_view(kagan.read(cx)))
        .unwrap();
    let sent = view.update(cx, |view, cx| view.paste_after_fit("x".into(), cx));
    cx.simulate_window_resize(window, size(px(900.), px(720.)));
    // Long enough for the program to answer a paste that was not held.
    for _ in 0..10 {
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(
        !grid_text(cx, &kagan).contains("size"),
        "pasted before the terminal was drawn"
    );
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| grid_text(cx, &kagan).contains("end"));
    assert!(cx.foreground_executor().block_test(sent));
    let cols = cx
        .update(|cx| screen_read::terminal_grid(kagan.read(cx), cx))
        .unwrap()
        .lines[0]
        .len();
    let screen = grid_text(cx, &kagan);
    assert!(screen.contains(&format!(" {cols} end")), "{cols}: {screen}");
}

#[gpui_kit::test]
fn narrow_review_switches_between_file_and_tree(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    cx.simulate_window_resize(window, size(px(789.), px(720.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "review-toggle-files"));
    assert!(!shows(cx, window, "review-file-notes.txt"));
    for id in [
        "review-toggle-files",
        "review-viewed",
        "review-prev-file",
        "review-next-file",
        "review-previous",
        "review-next",
        "review-send",
        "review-close",
        "review-more",
    ] {
        let (x, width) = crate::tests::sidebar::layout::span(cx, window, id).expect(id);
        assert!(x >= 0. && x + width <= 789.5, "{id}: {x}+{width}");
    }
    let (_, width) =
        crate::tests::sidebar::layout::span(cx, window, "review-title").expect("title");
    assert!(width > 40., "title width {width}");
    cx.simulate_window_resize(window, size(px(560.), px(720.)));
    cx.run_until_parked();
    for id in ["review-close", "review-more", "review-viewed"] {
        let (x, width) = crate::tests::sidebar::layout::span(cx, window, id).expect(id);
        assert!(x >= 0. && x + width <= 560.5, "{id} at 560: {x}+{width}");
    }
    cx.simulate_window_resize(window, size(px(789.), px(720.)));
    cx.run_until_parked();
    click(cx, window, "review-toggle-files");
    assert!(shows(cx, window, "review-file-notes.txt"));
    assert!(!shows(cx, window, "comment-New-2"));
    click(cx, window, "review-file-notes.txt");
    assert!(shows(cx, window, "comment-New-2"));
    assert!(!shows(cx, window, "review-file-notes.txt"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn review_closes_the_overlay_and_restores_navigation(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    std::fs::write(repo.join("other.txt"), "other\n").unwrap();
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    cx.simulate_window_resize(window, size(px(528.), px(720.)));
    cx.run_until_parked();
    click(cx, window, "right-sidebar-toggle");
    wait_until(cx, |cx| shows(cx, window, "change-other.txt"));
    click(cx, window, "changes-open-review");
    wait_until(cx, |cx| shows(cx, window, "review"));
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert_eq!(
        label(cx, window, "review-comment-hint"),
        "Add a comment to send. Hover a line and click +, or press C on the gutter."
    );
    for id in ["review-comment-hint", "review-send", "review-discard"] {
        let (x, width) = crate::tests::sidebar::layout::span(cx, window, id).expect(id);
        assert!(x >= 0. && x + width <= 528.5, "{id}: {x}+{width}");
    }
    assert_eq!(label(cx, window, "review-send"), "Send review to terminal");
    assert_eq!(label(cx, window, "review-discard"), "Discard comments");
    let first = label(cx, window, "review");
    cx.dispatch_action(window, crate::kagan::ToggleRightSidebar);
    cx.run_until_parked();
    assert!(shows(cx, window, "right-overlay-panel"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert!(shows(cx, window, "review"));
    cx.simulate_keystrokes(window, "j");
    cx.run_until_parked();
    let second = label(cx, window, "review");
    assert_ne!(second, first);
    cx.simulate_keystrokes(window, "k");
    cx.run_until_parked();
    assert_eq!(label(cx, window, "review"), first);
    cx.dispatch_action(window, crate::kagan::ToggleRightSidebar);
    cx.run_until_parked();
    assert!(shows(cx, window, "right-overlay-panel"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "right-overlay-panel"));
    cx.simulate_keystrokes(window, "j");
    cx.run_until_parked();
    assert_eq!(label(cx, window, "review"), second);
}

#[gpui_kit::test]
fn sidebar_controls_follow_hover_and_focus(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let thread = run_shell(cx);
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert!(shows(cx, window, "project-new-prj_kagan"));
    cx.simulate_keystrokes(window, "down");
    cx.run_until_parked();
    assert!(shows(cx, window, &format!("thread-actions-{thread}")));
    let row = format!("thread-{thread}");
    let bounds = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name(row.into()))
                .unwrap()
                .bounds
        })
        .unwrap();
    hover_to(
        cx,
        window,
        point(bounds.origin.x + px(5.), bounds.origin.y + px(5.)),
    );
    cx.run_until_parked();
    assert!(shows(cx, window, &format!("thread-actions-{thread}")));
}

#[gpui_kit::test]
fn sidebar_nests_and_collapses_child_threads(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let parent = run_shell(cx);
    let run = Run {
        link: kg_domain::Link::Terminal,
        project_id: ProjectId("prj_kagan".into()),
        program: shell().into(),
        title: None,
        environment: EnvironmentSpec::Personal,
        visibility: Some(Visibility::Visible),
        parent_thread_id: Some(parent.clone()),
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        prompt: None,
        prompt_file: None,
        metadata: None,
    };
    let task = cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Run(Box::new(run))), cx));
    let OpResult::Thread(child) = cx.foreground_executor().block_test(task).unwrap() else {
        panic!("thread");
    };
    cx.run_until_parked();
    let parent_row = format!("thread-{parent}");
    let child_row = format!("thread-{}", child.id);
    let bounds = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name(parent_row.clone().into()))
                .unwrap()
                .bounds
        })
        .unwrap();
    let child_bounds = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name(child_row.clone().into()))
                .unwrap()
                .bounds
        })
        .unwrap();
    assert!(child_bounds.origin.x >= bounds.origin.x + px(24.));
    hover_to(
        cx,
        window,
        point(bounds.origin.x + px(5.), bounds.origin.y + px(5.)),
    );
    cx.run_until_parked();
    click(cx, window, &format!("thread-disclose-{parent}"));
    assert!(!present(cx, window, &child_row));
    click(cx, window, &format!("thread-disclose-{parent}"));
    assert!(shows(cx, window, &child_row));
}

// The gutter is a keyboard place too: the review takes the keys, Up and Down stand on a line,
// Shift makes a range, and C opens the comment there.
#[gpui_kit::test]
fn a_comment_opens_from_the_keyboard_on_one_line_or_a_range(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "comment-New-2"));
    // The cursor starts on the patch's first line, and C opens a comment on it without a pointer.
    cx.simulate_keystrokes(window, "c");
    wait_until(cx, |cx| shows(cx, window, "review-comment-input"));
    let single = value_of(cx, window, "review-draft-line").expect("the draft's line");
    assert!(single.contains("on line "), "{single}");
    assert!(!single.contains('–'), "one line, not a range: {single}");
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "review-comment-input"));

    // Shift with Down takes a range, and C opens a comment over it.
    cx.simulate_keystrokes(window, "shift-down");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "c");
    wait_until(cx, |cx| shows(cx, window, "review-comment-input"));
    let range = value_of(cx, window, "review-draft-line").expect("the draft's range");
    assert!(
        range.contains('–'),
        "the range starts where the cursor stood: {range}"
    );
}

#[gpui_kit::test]
fn the_empty_send_button_says_why_it_is_off(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review-send"));
    assert_eq!(
        crate::tests::plugin::panels::disabled_of(cx, window, "review-send"),
        Some(true)
    );
    assert_eq!(label(cx, window, "review-send"), "Send review to terminal");
    assert!(
        label(cx, window, "review-comment-hint")
            .to_lowercase()
            .contains("add a comment to send"),
        "the footer says why the button is off: {}",
        label(cx, window, "review-comment-hint")
    );
}

// A range that steps onto a removal comments on that removed line, never on a span made by mixing
// the old and new numbers.
#[gpui_kit::test]
fn a_keyboard_range_never_straddles_the_two_numbering_schemes(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    std::fs::write(repo.join("notes.txt"), "one\ntwo\nthree\n").unwrap();
    git(&repo, &["add", "notes.txt"]);
    git(&repo, &["commit", "-qm", "three lines"]);
    std::fs::write(repo.join("notes.txt"), "one\nthree\n").unwrap();
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review"));

    // The cursor stands on the context line above the removal; one Shift+Down steps onto it.
    cx.simulate_keystrokes(window, "shift-down");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "c");
    wait_until(cx, |cx| shows(cx, window, "review-comment-input"));
    let line = value_of(cx, window, "review-draft-line").expect("the draft's line");
    assert!(
        line.contains("old 2"),
        "the removed line on its own side: {line}"
    );
    assert!(
        !line.contains('\u{2013}'),
        "no range across the two schemes: {line}"
    );
}

// The review's keys sit on a real area with a ring, and the cursor's row is scrolled into view.
#[gpui_kit::test]
fn the_reviews_keys_are_a_real_area_and_the_cursor_follows_them(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    let mut tall = String::new();
    for n in 1..=200 {
        let _ = writeln!(tall, "line {n}");
    }
    std::fs::write(repo.join("tall.txt"), tall).unwrap();
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "change-tall.txt"));
    click(cx, window, "change-tall.txt");
    wait_until(cx, |cx| focused_of(cx, window, "review-keys") == Some(true));

    let (_, _, width, height) = bounds(cx, window, "review-keys").expect("the keys area");
    assert!(
        width > 100. && height > 100.,
        "a real area holds the keys: {width}x{height}"
    );
    // C19: the cursor's line is the pane's focus mark, a 2-point bar in its gutter; the patch
    // draws no frame around itself.
    cx.simulate_keystrokes(window, "down down down");
    cx.run_until_parked();
    let ring = cx.update(|cx| cx.theme().ring);
    assert!(
        quad_at_row(cx, window, "comment-New-4", ring),
        "the cursor's line draws the ring in its gutter"
    );
    assert!(
        !border_at_row(cx, window, "review-keys", ring),
        "the patch draws no frame around itself"
    );

    let downs = ["down"; 60].join(" ");
    cx.simulate_keystrokes(window, &downs);
    cx.run_until_parked();
    // Scrolling down moves the content up, so the offset it kept is negative.
    wait_until(cx, |cx| {
        cx.update(|cx| review_read::review_scroll_offset(kagan.read(cx)))
            .is_some_and(|offset| offset < 0.)
    });
}

/// The bounds of an element, as x, y, width and height in points.
fn bounds(
    cx: &mut TestAppContext,
    window: gpui_kit::AnyWindowHandle,
    id: &str,
) -> Option<(f32, f32, f32, f32)> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(id.into())).map(|element| {
            let bounds = element.bounds;
            (
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            )
        })
    })
    .unwrap()
}

// C19: the file is the header's breadcrumb and the counts sit on that same row, not a second one.
#[gpui_kit::test]
fn the_breadcrumb_and_the_counts_share_the_reviews_one_row(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    cx.simulate_window_resize(window, size(px(1400.), px(720.)));
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review"));
    let head = crate::tests::kagan::bounds_of(cx, window, "review-head");
    let counts = crate::tests::kagan::bounds_of(cx, window, "review-viewed-count");
    assert!(
        counts.origin.y >= head.origin.y
            && counts.origin.y + counts.size.height <= head.origin.y + head.size.height,
        "the counts are on the breadcrumb's row: {counts:?} in {head:?}"
    );
    assert_eq!(label(cx, window, "review-viewed-count"), "0 of 1 viewed");
    assert!(
        label(cx, window, "review-title").ends_with("notes.txt"),
        "the breadcrumb names the file"
    );
}

// C19: Find, wrap lines and the file list live in the file bar's one `…`.
#[gpui_kit::test]
fn find_wrap_and_the_file_list_live_in_the_more_menu(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    cx.simulate_window_resize(window, size(px(1400.), px(720.)));
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review"));
    assert!(shows(cx, window, "review-tree-bar"), "the tree shows");
    click(cx, window, "review-more");
    wait_until(cx, |cx| shows(cx, window, "review-find"));
    click(cx, window, "review-find");
    wait_until(cx, |cx| shows(cx, window, "review-search"));
    press_escape(cx, window);
    click(cx, window, "review-more");
    wait_until(cx, |cx| shows(cx, window, "review-files-action"));
    click(cx, window, "review-files-action");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "review-tree-bar"),
        "Files hides the tree"
    );
    click(cx, window, "review-more");
    wait_until(cx, |cx| shows(cx, window, "review-files-action"));
    click(cx, window, "review-files-action");
    cx.run_until_parked();
    assert!(shows(cx, window, "review-tree-bar"), "Files shows it again");
}

fn press_escape(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle) {
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
}
