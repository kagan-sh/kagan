use super::chord;
use crate::kagan::screen_read;
use crate::tests::kagan::open_settings;

use crate::design::Kbd;
use gpui::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, point, px, size};
use kg_core::Workspace;
use kg_domain::{
    EnvironmentSpec, Event, EventKind, Op, OpResult, ProjectId, Role, Run, Thread, ThreadId,
    ThreadOp, Timestamp, Visibility,
};
use kg_kit::component::{ActiveTheme as _, WindowExt as _};
use std::time::Duration;

use crate::kagan::actions::{ArchiveThread, FocusLatestToast, FocusSidebar, TogglePinned};
use crate::tests::settings::page::saved;
use crate::tests::sidebar::layout::{hover_row, named_thread};

use super::{
    add_project, bounds_of, chosen_card_row_stands_out, click, committed_repo, contrast,
    filled_with, focused_name, focused_of, frames_requested_by_a_draw, highlighted_at, hover_to,
    label, open, open_with_plugins, point_at, press_key, quad_at_row, repo_thread, ringed_inside,
    role_of, row_top, run_child, run_hidden_child, run_program, run_shell, selected_of,
    set_preference, shell, show_panels, shows, thread_record, value_of, wait_until,
};
use crate::kagan::parent::eligible_parents;

fn confirm_archive(cx: &mut TestAppContext, window: AnyWindowHandle, children: &str) {
    wait_until(cx, |cx| dialog_open(cx, window));
    assert_eq!(label(cx, window, "archive-children"), children);
    press_key(cx, window, "enter");
}

// Archive lives only in a row's `…` menu, so a test that archives from a row opens it first.
fn archive_from_row(cx: &mut TestAppContext, window: AnyWindowHandle, id: &ThreadId) {
    crate::tests::sidebar::layout::hover_row(cx, window, &format!("thread-{}", id.0));
    click(cx, window, &format!("thread-actions-{}", id.0));
    click(cx, window, "thread-archive");
}

#[gpui::test]
fn the_title_bar_names_the_thread_and_the_terminal_starts_below_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "terminal-grid"));
    let title = thread_record(cx, &id).title;
    let native = gpui::VisualTestContext::from_window(window, cx).window_title();
    assert_eq!(native, Some(format!("{title} — Kagan project")));
    let (heading_x, heading_w) =
        crate::tests::sidebar::layout::span(cx, window, "thread-heading").expect("heading");
    let (right_x, _) = crate::tests::sidebar::layout::span(cx, window, "right-sidebar-toggle")
        .expect("right toggle");
    assert!(
        heading_x + heading_w <= right_x + 0.5,
        "heading {heading_x}+{heading_w} ends before the right controls at {right_x}"
    );
    cx.update_window(window, |_, window, _| {
        let grid = crate::ui_registry::find(window, &ElementId::Name("terminal-grid".into()))
            .expect("grid");
        let header = crate::ui_registry::find(window, &ElementId::Name("page-header".into()))
            .expect("header");
        assert!(
            grid.bounds.origin.y >= header.bounds.bottom() - gpui::px(0.5),
            "the grid starts below the page header"
        );
        let title = crate::ui_registry::find(window, &ElementId::Name("thread-title".into()))
            .expect("title");
        assert!(title.bounds.bottom() <= header.bounds.bottom() + gpui::px(0.5));
    })
    .unwrap();
}

#[gpui::test]
fn archive_selects_another_thread_and_undo_brings_it_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let older = run_shell(cx);
    let newer = run_shell(cx);
    click(cx, window, &format!("thread-{}", newer.0));
    let title = thread_record(cx, &newer).title;
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &newer).archived_at.is_some());
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), Some(older));
    let message = value_of(cx, window, "toast-message").unwrap_or_default();
    assert!(message.contains(&title), "{message}");
    assert!(message.starts_with("Archived “"), "{message}");
    assert_eq!(
        role_of(cx, window, "toast-message"),
        Some(gpui::Role::Status)
    );
    assert_eq!(label(cx, window, "toast-message"), message);
    click(cx, window, "toast-undo");
    wait_until(cx, |cx| thread_record(cx, &newer).archived_at.is_none());
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), Some(newer));
}

#[gpui::test]
fn archive_skips_an_owned_thread_and_undo_restores_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let survivor = run_shell(cx);
    let owner = run_shell(cx);
    click(cx, window, &format!("thread-{}", owner.0));
    cx.dispatch_action(window, TogglePinned);
    wait_until(cx, |cx| thread_record(cx, &owner).pinned);
    let dependent = run_owned(cx, &owner);
    click(cx, window, &format!("thread-{}", owner.0));
    assert!(
        row_top(cx, window, &format!("thread-{}", owner.0))
            < row_top(cx, window, &format!("thread-{}", dependent.0)),
        "the owned thread is the next row"
    );
    assert!(
        row_top(cx, window, &format!("thread-{}", dependent.0))
            < row_top(cx, window, &format!("thread-{}", survivor.0))
    );
    cx.dispatch_action(window, ArchiveThread);
    confirm_archive(cx, window, "Also archives 1 child thread.");
    wait_until(cx, |cx| {
        thread_record(cx, &owner).archived_at.is_some()
            && thread_record(cx, &dependent).archived_at.is_some()
    });
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(survivor)
    );
    // The dialog's exit overlay covers the toast for its quarter-second exit.
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    click(cx, window, "toast-undo");
    wait_until(cx, |cx| {
        thread_record(cx, &owner).archived_at.is_none()
            && thread_record(cx, &dependent).archived_at.is_none()
    });
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), Some(owner));
}

pub(in crate::tests) fn run_owned(cx: &mut TestAppContext, owner: &ThreadId) -> ThreadId {
    let run = Run {
        link: kg_domain::Link::Terminal,
        project_id: ProjectId("prj_kagan".into()),
        program: shell().into(),
        title: None,
        environment: EnvironmentSpec::Personal,
        visibility: Some(Visibility::Visible),
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: Some(owner.clone()),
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

#[gpui::test]
fn a_narrow_delete_focuses_cancel(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let deleting = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Delete {
                id: id.clone(),
                approval_thread_id: Some(id.clone()),
            }),
            cx,
        )
    });
    wait_until(cx, |cx| {
        cx.update(|cx| {
            kagan
                .read(cx)
                .question_titles(cx)
                .iter()
                .any(|title| title.starts_with("Delete “"))
        })
    });
    let listed = cx.update(|cx| {
        Workspace::dispatch(Op::Thread(ThreadOp::Interactions { id: id.clone() }), cx)
    });
    let OpResult::Interactions(pending) = cx.foreground_executor().block_test(listed).unwrap()
    else {
        panic!("interactions");
    };
    let asked = pending.into_iter().next().expect("question");
    assert_eq!(asked.options[0].label, "Cancel");
    assert_eq!(asked.options[1].label, "Delete");
    let cancel = format!("answer-{}-decline", asked.id.0);
    let delete = format!("answer-{}-approve", asked.id.0);
    // The question drew the panels over the center; the toggle turns that into the column.
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-sidebar"));
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    click(cx, window, "right-sidebar-toggle");
    assert_eq!(focused_of(cx, window, &cancel), Some(true));
    assert_ne!(focused_of(cx, window, &delete), Some(true));
    let answered = cx.update(|cx| Workspace::answer(&id, asked.id, "decline".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    let error = cx.foreground_executor().block_test(deleting).unwrap_err();
    assert!(error.to_string().contains("declined"), "{error}");
}

#[gpui::test]
fn archive_takes_the_thread_off_without_asking_by_default(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    assert!(
        !cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
            .unwrap()
    );
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), None);
}

#[gpui::test]
fn restore_brings_an_archived_thread_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());

    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    click(cx, window, &format!("thread-{}", id.0));
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(id.clone())
    );
    assert!(shows(cx, window, "restore"));
    assert!(!shows(cx, window, "archive"));
    click(cx, window, "restore");
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_none());
}

#[gpui::test]
fn archived_closes_from_search_and_close_control(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-search"));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "archived-search"));
    wait_until(cx, |cx| focused_of(cx, window, "archived") == Some(true));
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-close"));
    click(cx, window, "archived-close");
    wait_until(cx, |cx| !shows(cx, window, "archived-search"));
    wait_until(cx, |cx| focused_of(cx, window, "archived") == Some(true));
}

#[gpui::test]
fn a_default_thread_title_is_the_program_name_not_its_arguments(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let program = format!("{} {}", shell(), "x".repeat(100));
    let id = run_program(cx, &program);
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    let name = std::path::Path::new(shell())
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    cx.update_window(window, |_, window, _| {
        let row = crate::ui_registry::find(window, &ElementId::Name(format!("thread-{id}").into()))
            .expect("thread row");
        assert!(row.label.is_some_and(|label| label == name));
    })
    .unwrap();
}

#[gpui::test]
fn a_question_on_the_open_thread_appears_in_the_window(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    let option = crate::tests::kagan::yes_option();
    let _asked = cx.update(|cx| Workspace::ask(&id, "Ship the change?".into(), vec![option], cx));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).question_titles(cx)) == ["Ship the change?"]
    });
}

#[gpui::test]
fn the_open_thread_is_the_highlighted_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    click(cx, window, &format!("thread-{}", first.0));
    point_at(cx, window, "terminal");
    assert!(highlighted_at(cx, window, &format!("thread-{}", first.0)));
    assert!(!highlighted_at(cx, window, &format!("thread-{}", second.0)));
}

#[gpui::test]
fn a_selected_row_keeps_its_highlight_under_the_pointer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    click(cx, window, &format!("thread-{}", first.0));
    point_at(cx, window, &format!("thread-{}", first.0));
    let hover = cx.update(|cx| cx.theme().list_hover);
    assert!(!quad_at_row(
        cx,
        window,
        &format!("thread-{}", first.0),
        hover
    ));
    point_at(cx, window, &format!("thread-{}", second.0));
    assert!(quad_at_row(
        cx,
        window,
        &format!("thread-{}", second.0),
        hover
    ));
}

#[test]
fn the_archive_line_counts_the_child_threads() {
    assert_eq!(
        crate::kagan::archive_line(1),
        "Also archives 1 child thread."
    );
    assert_eq!(
        crate::kagan::archive_line(3),
        "Also archives 3 child threads."
    );
}

#[gpui::test]
fn a_thread_is_listed_under_its_own_project(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    cx.run_until_parked();
    let thread = row_top(cx, window, &format!("thread-{}", id.0));
    assert!(row_top(cx, window, "project-prj_kagan") < thread);
    assert!(thread < row_top(cx, window, "project-personal"));
}

#[gpui::test]
fn a_pinned_thread_sorts_above_the_others(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let older = run_shell(cx);
    let newer = run_shell(cx);
    cx.run_until_parked();
    click(cx, window, &format!("thread-{}", older.0));
    cx.dispatch_action(window, TogglePinned);
    wait_until(cx, |cx| thread_record(cx, &older).pinned);
    cx.run_until_parked();
    assert!(
        row_top(cx, window, &format!("thread-{}", older.0))
            < row_top(cx, window, &format!("thread-{}", newer.0))
    );
}

#[gpui::test]
fn the_thread_actions_button_opens_its_menu_on_click(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    click(cx, window, "thread-actions-trigger");
    cx.run_until_parked();
    assert!(shows(cx, window, "popup-menu"), "the menu did not open");
    click(cx, window, "thread-pin");
    wait_until(cx, |cx| thread_record(cx, &id).pinned);
}

#[gpui::test]
fn the_thread_actions_items_are_named_and_activate_through_kg_ui(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    click(cx, window, "thread-actions-trigger");
    cx.run_until_parked();
    assert_eq!(label(cx, window, "thread-pin"), "Pin");
    assert_eq!(
        role_of(cx, window, "thread-pin"),
        Some(gpui::Role::MenuItem)
    );
    assert_eq!(label(cx, window, "thread-archive"), "Archive");
    assert_eq!(label(cx, window, "thread-copy-id"), "Copy thread ID");

    click(cx, window, "thread-pin");
    wait_until(cx, |cx| thread_record(cx, &id).pinned);

    // The menu says what the next press does: the same item now unpins.
    click(cx, window, "thread-actions-trigger");
    cx.run_until_parked();
    assert_eq!(label(cx, window, "thread-pin"), "Unpin");
}

#[gpui::test]
fn the_move_action_files_the_thread_under_the_picked_project(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    assert!(shows(cx, window, "thread-move-personal"));
    assert!(shows(cx, window, "thread-move-prj_kagan"));
    click(cx, window, "thread-move-personal");
    wait_until(cx, |cx| {
        thread_record(cx, &id).project_id == ProjectId::personal()
    });
    // C88: the move re-files the thread only, so the toast says where its folder and branch stay.
    wait_until(cx, |cx| value_of(cx, window, "toast-message").is_some());
    assert_eq!(
        value_of(cx, window, "toast-message").as_deref(),
        Some("Folder and branch stay in Kagan project.")
    );
}

// A Personal thread moved to a git project takes that project's folder: Changes leaves the
// not-a-git empty state for the repo's own changes, and the toast names the new project.
#[gpui::test]
fn moving_a_personal_thread_to_a_git_project_moves_its_changes(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let (repo, project) = committed_repo(cx, data.path());
    std::fs::write(repo.join("notes.txt"), "one\ntwo\n").unwrap();
    show_panels(cx, window);
    click(cx, window, "changes-header");
    wait_until(cx, |cx| shows(cx, window, "changes-not-git"));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    assert!(shows(cx, window, &format!("thread-move-{}", project.id.0)));
    cx.simulate_input(window, "repo");
    wait_until(cx, |cx| {
        shows(cx, window, &format!("thread-move-{}", project.id.0))
    });
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| thread_record(cx, &id).project_id == project.id);
    wait_until(cx, |cx| {
        value_of(cx, window, "toast-message")
            .is_some_and(|message| message.starts_with("Moved to "))
    });
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    assert!(!shows(cx, window, "changes-not-git"));
}

// The card opens with its heading and the project the thread is in now, so a move shows what changes.
#[gpui::test]
fn the_move_card_opens_with_its_heading_and_current_project(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    let title = thread_record(cx, &id).title;
    assert_eq!(
        label(cx, window, "thread-move-heading"),
        format!("Move “{title}” to…")
    );
    assert!(shows(cx, window, "thread-move-current"));
}

// Sixteen projects do not fit the card, so a person types a name and the one match is picked.
#[gpui::test]
fn the_move_card_finds_one_project_among_sixteen(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = run_shell(cx);
    let mut ids = Vec::new();
    for index in 0..16 {
        let folder = data.path().join(format!("review-{index:02}"));
        std::fs::create_dir_all(&folder).unwrap();
        ids.push(add_project(cx, &folder).id);
    }
    let (first, target) = (ids[0].clone(), ids[7].clone());
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    cx.simulate_input(window, "review-07");
    wait_until(cx, |cx| {
        shows(cx, window, &format!("thread-move-{}", target.0))
    });
    assert!(!shows(cx, window, &format!("thread-move-{}", first.0)));
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| thread_record(cx, &id).project_id == target);
}

// Eight rows show at once, so the cursor's row scrolls into view as it moves and Enter takes that row.
#[gpui::test]
fn the_move_card_keeps_the_cursor_row_in_view(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = run_shell(cx);
    let mut candidates = vec![ProjectId::personal()];
    for index in 0..12 {
        let folder = data.path().join(format!("review-{index:02}"));
        std::fs::create_dir_all(&folder).unwrap();
        candidates.push(add_project(cx, &folder).id);
    }
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "up up up up up up up up up");
    cx.run_until_parked();
    let cursor = candidates
        .iter()
        .find(|project| {
            selected_of(cx, window, &format!("thread-move-{}", project.0)) == Some(true)
        })
        .cloned()
        .expect("no row reports the cursor");
    assert!(
        shows(cx, window, &format!("thread-move-{}", cursor.0)),
        "the cursor's row is scrolled out of the card"
    );
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| thread_record(cx, &id).project_id == cursor);
}

// A search that finds nothing says why and how to see the projects again.
#[gpui::test]
fn the_move_card_says_how_to_clear_a_search_with_no_match(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    cx.simulate_input(window, "zzz");
    wait_until(cx, |cx| value_of(cx, window, "thread-move-empty").is_some());
    assert_eq!(
        value_of(cx, window, "thread-move-empty").as_deref(),
        Some("No project matches “zzz”. Clear the search to see them all.")
    );
}

// Escape closes the card and gives the keyboard back to the control that opened it.
#[gpui::test]
fn escape_closes_the_move_card_and_returns_the_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let opener = focused_name(cx, window);
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    assert!(shows(cx, window, "thread-move-search"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "thread-move-search"));
    assert_eq!(focused_name(cx, window), opener);
}

fn open_move_card_from_row(
    cx: &mut TestAppContext,
) -> (AnyWindowHandle, tempfile::TempDir, ThreadId) {
    let (_kagan, window, data) = open(cx);
    let shown_thread = named_thread(cx, "Shown thread");
    let row = named_thread(cx, "Focused row");
    click(cx, window, &format!("thread-{}", shown_thread.0));
    hover_row(cx, window, &format!("thread-{row}"));
    click(cx, window, &format!("thread-actions-{row}"));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "down down down down down enter");
    (window, data, row)
}

// The card opened from a row's menu takes the keyboard back to that row when Escape closes it.
#[gpui::test]
fn escape_from_a_row_menus_move_card_returns_focus_to_the_row(cx: &mut TestAppContext) {
    let (window, _data, row) = open_move_card_from_row(cx);
    wait_until(cx, |cx| shows(cx, window, "thread-move-search"));
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "thread-move-search"));
    assert_eq!(focused_of(cx, window, &format!("thread-{row}")), Some(true));
}

// The title bar's menu opens the card too; Escape gives the keyboard back to the terminal.
#[gpui::test]
fn escape_from_the_title_menus_move_card_returns_focus_to_the_terminal(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    click(cx, window, "thread-actions-trigger");
    cx.run_until_parked();
    click(cx, window, "thread-menu-move");
    wait_until(cx, |cx| shows(cx, window, "thread-move-search"));
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "thread-move-search"));
    let focused = cx
        .update_window(window, |_, window, cx| {
            screen_read::terminal_focused(kagan.read(cx), window, cx)
        })
        .unwrap();
    assert!(focused, "focus did not return to the terminal");
}

// A row's card names the row's thread, even while another thread's header is the one it draws over.
#[gpui::test]
fn the_move_card_from_a_row_names_the_row_thread(cx: &mut TestAppContext) {
    let (window, _data, _row) = open_move_card_from_row(cx);
    wait_until(cx, |cx| shows(cx, window, "thread-move-heading"));
    assert_eq!(
        label(cx, window, "thread-move-heading"),
        "Move “Focused row” to…"
    );
}

// The move card always offers `+ Add project`, and a click takes it.
#[gpui::test]
fn the_move_card_footer_adds_a_project(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "thread-move-add"),
        "the footer lists with the rows"
    );
    click(cx, window, "thread-move-add");
    wait_until(cx, |cx| !shows(cx, window, "thread-move-search"));
}

// The move card's footer stands out like a chosen project row when the cursor lands on it.
#[gpui::test]
fn the_move_card_footer_stands_out_on_the_card(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "thread-move-add"));
    for _ in 0..8 {
        if selected_of(cx, window, "thread-move-add") == Some(true) {
            break;
        }
        press_key(cx, window, "down");
    }
    assert_eq!(
        selected_of(cx, window, "thread-move-add"),
        Some(true),
        "the cursor never reached the footer"
    );
    chosen_card_row_stands_out(cx, window, "thread-move-add");
}

// The move card's footer takes the keyboard: Down past the last row lands on it.
#[gpui::test]
fn the_move_card_footer_takes_the_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "down");
    cx.run_until_parked();
    assert_eq!(
        selected_of(cx, window, "thread-move-add"),
        Some(true),
        "Down past the last row lands on the footer"
    );
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| !shows(cx, window, "thread-move-search"));
}

#[gpui::test]
fn the_move_card_steps_with_tab_and_shift_tab(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    let start = cx.update(|cx| screen_read::move_card_selected(kagan.read(cx)));
    assert!(start.is_some(), "the move card opens on a row");
    press_key(cx, window, "tab");
    let stepped = cx.update(|cx| screen_read::move_card_selected(kagan.read(cx)));
    assert_ne!(stepped, start, "Tab did not step the move card");
    press_key(cx, window, "shift-tab");
    assert_eq!(
        cx.update(|cx| screen_read::move_card_selected(kagan.read(cx))),
        start,
        "Shift+Tab did not step the move card back"
    );
}

#[gpui::test]
fn an_open_move_card_does_not_take_tab_from_a_command_list(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    assert!(shows(cx, window, "thread-move-search"));
    let before = cx.update(|cx| screen_read::move_card_selected(kagan.read(cx)));
    assert!(before.is_some(), "the move card opens on a row");

    cx.simulate_keystrokes(window, &chord("OpenCommandList"));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "command-list"));
    assert_eq!(focused_name(cx, window).as_deref(), Some("command-search"));
    press_key(cx, window, "shift-tab");
    assert_eq!(
        cx.update(|cx| screen_read::move_card_selected(kagan.read(cx))),
        before,
        "Shift+Tab on the command list moved the hidden move card"
    );
    press_key(cx, window, "tab");
    assert_eq!(focused_name(cx, window).as_deref(), Some("command-search"));
    assert_eq!(
        cx.update(|cx| screen_read::move_card_selected(kagan.read(cx))),
        before,
        "Tab on the command list moved the hidden move card"
    );

    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "command-list"));
    cx.simulate_keystrokes(window, &chord("OpenSavedPrompts"));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "command-list"));
    assert_eq!(focused_name(cx, window).as_deref(), Some("command-search"));
    press_key(cx, window, "tab");
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("saved-prompt-new"),
        "Tab did not move inside the saved prompts"
    );
    assert_eq!(
        cx.update(|cx| screen_read::move_card_selected(kagan.read(cx))),
        before,
        "Tab on the saved prompts moved the hidden move card"
    );
    press_key(cx, window, "shift-tab");
    assert_eq!(focused_name(cx, window).as_deref(), Some("command-search"));
    assert_eq!(
        cx.update(|cx| screen_read::move_card_selected(kagan.read(cx))),
        before,
        "Shift+Tab on the saved prompts moved the hidden move card"
    );
}

// An empty move-card search still offers `+ Add project`, and Enter takes it.
#[gpui::test]
fn the_move_card_footer_survives_an_empty_search(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    cx.simulate_input(window, "zzz");
    wait_until(cx, |cx| value_of(cx, window, "thread-move-empty").is_some());
    assert!(
        shows(cx, window, "thread-move-add"),
        "an empty search still offers a way out"
    );
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| !shows(cx, window, "thread-move-search"));
}

// Move and Notifications are rows of the one menu, so a reader hears every entry.
#[gpui::test]
fn the_thread_menu_reports_its_move_and_notification_rows(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    click(cx, window, "thread-actions-trigger");
    for row in [
        "thread-menu-move",
        "thread-menu-notify",
        "thread-notify-default",
        "thread-notify-all",
        "thread-notify-asks",
        "thread-notify-muted",
        "thread-menu-parent",
    ] {
        assert!(shows(cx, window, row), "{row} is missing from the menu");
    }
    assert_eq!(label(cx, window, "thread-menu-move"), "Move to project…");
    assert_eq!(selected_of(cx, window, "thread-notify-default"), Some(true));
    for row in [
        "thread-notify-all",
        "thread-notify-asks",
        "thread-notify-muted",
    ] {
        assert_eq!(
            selected_of(cx, window, row),
            Some(false),
            "{row} is checked"
        );
    }
}

// The archive question states the thread's title, and a terminal thread's screen goes with it.
#[gpui::test]
fn the_archive_question_says_a_terminal_threads_screen_goes(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let owner = parent_with_child(cx, window);
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| dialog_open(cx, window));
    assert_eq!(
        label(cx, window, "archive-prompt"),
        format!("Archive “{}”?", thread_record(cx, &owner).title)
    );
    assert!(shows(cx, window, "archive-screen"));
    assert_eq!(
        label(cx, window, "archive-screen"),
        crate::kagan::SCREEN_LOST
    );
    press_key(cx, window, "escape");
}

#[gpui::test]
fn a_chats_archive_question_keeps_its_screen(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let chat = seeded_chat(cx, data.path(), "thr_archive_chat", "Archive the chat");
    click(cx, window, &format!("thread-{}", chat.0));
    let _child = run_child(cx, &chat);
    click(cx, window, &format!("thread-{}", chat.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| dialog_open(cx, window));
    assert!(shows(cx, window, "archive-children"));
    assert!(!shows(cx, window, "archive-screen"));
    press_key(cx, window, "escape");
}

#[gpui::test]
fn the_plugin_folder_field_reports_its_text_and_focus(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins(cx, false);
    open_settings(cx, window);
    click(cx, window, "settings-section-installed");
    click(cx, window, "plugin-install-open");
    click(cx, window, "plugin-source");
    assert_eq!(focused_of(cx, window, "plugin-source"), Some(true));

    cx.simulate_input(window, "/tmp/some-plugin");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "plugin-source"),
        Some("/tmp/some-plugin".into())
    );
}

#[gpui::test]
fn archive_from_the_thread_actions_menu_archives_the_thread(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    click(cx, window, "thread-actions-trigger");
    cx.simulate_keystrokes(window, "down down down enter");
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
}

#[gpui::test]
fn the_thread_actions_shortcut_opens_the_menu_with_focus_in_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    cx.simulate_keystrokes(window, &chord("ThreadActions"));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "popup-menu"),
        "the shortcut did not open the menu"
    );
    // Only the menu answers these keys, so Pin being chosen shows focus was inside it.
    cx.simulate_keystrokes(window, "down down enter");
    wait_until(cx, |cx| thread_record(cx, &id).pinned);
}

#[gpui::test]
fn escape_from_the_thread_actions_menu_returns_focus_to_the_terminal(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    cx.simulate_keystrokes(window, &chord("ThreadActions"));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "popup-menu"),
        "the shortcut did not open the menu"
    );
    let inside = cx
        .update_window(window, |_, window, cx| {
            screen_read::terminal_focused(kagan.read(cx), window, cx)
        })
        .unwrap();
    assert!(!inside, "the terminal kept focus while the menu was open");
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "popup-menu"),
        "escape kept the menu open"
    );
    let focused = cx
        .update_window(window, |_, window, cx| {
            screen_read::terminal_focused(kagan.read(cx), window, cx)
        })
        .unwrap();
    assert!(focused, "focus did not return to the terminal");
    assert!(!thread_record(cx, &id).pinned);
}

#[gpui::test]
fn the_thread_actions_shortcut_does_nothing_under_settings(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("OpenSettings"));
    cx.run_until_parked();
    assert!(shows(cx, window, "settings-page"), "settings did not open");

    cx.simulate_keystrokes(window, &chord("ThreadActions"));
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "popup-menu"),
        "a menu was made under settings"
    );
    assert!(shows(cx, window, "settings-page"), "settings closed");
    let inside = cx
        .update_window(window, |_, window, cx| {
            screen_read::terminal_focused(kagan.read(cx), window, cx)
        })
        .unwrap();
    assert!(!inside, "focus moved to the covered terminal");
}

#[gpui::test]
fn opening_settings_closes_an_open_thread_actions_menu(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("ThreadActions"));
    cx.run_until_parked();
    assert!(
        shows(cx, window, "popup-menu"),
        "the shortcut did not open the menu"
    );

    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.open_settings(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "popup-menu"),
        "the menu stayed open under settings"
    );
    assert!(shows(cx, window, "settings-page"));
}

#[gpui::test]
fn escape_closes_the_thread_actions_menu_without_pinning(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    click(cx, window, "thread-actions-trigger");
    cx.run_until_parked();
    assert!(shows(cx, window, "popup-menu"), "the menu did not open");
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "popup-menu"),
        "escape kept the menu open"
    );
    assert!(!thread_record(cx, &id).pinned);
    click(cx, window, "thread-actions-trigger");
    cx.run_until_parked();
    assert!(
        shows(cx, window, "popup-menu"),
        "the button did not open again"
    );
}

#[gpui::test]
fn archive_from_a_row_menu_archives_that_row(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let row = run_shell(cx);
    let other = run_shell(cx);
    click(cx, window, &format!("thread-{}", other.0));
    crate::tests::sidebar::layout::hover_row(cx, window, &format!("thread-{}", row.0));
    click(cx, window, &format!("thread-actions-{}", row.0));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(other.clone())
    );
    click(cx, window, "thread-archive");
    wait_until(cx, |cx| thread_record(cx, &row).archived_at.is_some());
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(other.clone())
    );
    assert!(thread_record(cx, &other).archived_at.is_none());
}

#[gpui::test]
fn copy_thread_id_from_a_row_menu_writes_that_rows_id(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let row = run_shell(cx);
    let other = run_shell(cx);
    click(cx, window, &format!("thread-{}", other.0));
    crate::tests::sidebar::layout::hover_row(cx, window, &format!("thread-{}", row.0));
    click(cx, window, &format!("thread-actions-{}", row.0));
    cx.run_until_parked();

    // Down reaches the item below Pin, Archive and Rename…, as Tab and arrows reach every other.
    cx.simulate_keystrokes(window, "down down down down enter");
    cx.run_until_parked();

    assert_eq!(
        cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text()),
        Some(row.to_string()),
        "the menu copied another thread's id"
    );
    assert_eq!(label(cx, window, "toast-message"), "Copied");
}

#[gpui::test]
fn rename_from_a_row_menu_renames_that_row(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let row = run_shell(cx);
    let other = run_shell(cx);
    click(cx, window, &format!("thread-{}", other.0));
    crate::tests::sidebar::layout::hover_row(cx, window, &format!("thread-{}", row.0));
    click(cx, window, &format!("thread-actions-{}", row.0));
    click(cx, window, "thread-rename");
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(row.clone())
    );
    cx.simulate_input(window, "Notes");
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| thread_record(cx, &row).title == "Notes");
    assert_ne!(thread_record(cx, &other).title, "Notes");
}

#[gpui::test]
fn save_diagnostics_from_a_row_menu_writes_the_report(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let row = run_shell(cx);
    let other = run_shell(cx);
    click(cx, window, &format!("thread-{}", other.0));
    crate::tests::sidebar::layout::hover_row(cx, window, &format!("thread-{}", row.0));
    click(cx, window, &format!("thread-actions-{}", row.0));
    click(cx, window, "save-diagnostics");
    let dir = data.path().join("diagnostics");
    wait_until(cx, |_cx| {
        std::fs::read_dir(&dir).is_ok_and(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|entry| entry.path().extension().is_some_and(|ext| ext == "txt"))
        })
    });
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), Some(other));
}

#[gpui::test]
fn archive_asks_about_the_child_threads_and_their_count(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let owner = run_shell(cx);
    click(cx, window, &format!("thread-{}", owner.0));
    let _first = run_owned(cx, &owner);
    let _second = run_owned(cx, &owner);
    click(cx, window, &format!("thread-{}", owner.0));

    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| dialog_open(cx, window));
    assert!(shows(cx, window, "archive-dont-ask"));
    assert_eq!(
        label(cx, window, "archive-children"),
        "Also archives 2 child threads."
    );
    assert!(thread_record(cx, &owner).archived_at.is_none());
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(owner.clone()),
        "a question leaves the thread shown"
    );

    press_key(cx, window, "enter");
    wait_until(cx, |cx| thread_record(cx, &owner).archived_at.is_some());
}

// An agent makes a child with `kg thread run --parent-thread-id`: the sidebar nests it under
// its parent, and it has no lifecycle owner.
#[gpui::test]
fn archive_asks_about_the_threads_nested_under_it_and_undo_restores_them(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "confirm-archive", serde_json::json!(true));
    let parent = run_shell(cx);
    click(cx, window, &format!("thread-{}", parent.0));
    let first = run_child(cx, &parent);
    let second = run_child(cx, &parent);
    click(cx, window, &format!("thread-{}", parent.0));

    cx.dispatch_action(window, ArchiveThread);
    confirm_archive(cx, window, "Also archives 2 child threads.");
    wait_until(cx, |cx| {
        thread_record(cx, &parent).archived_at.is_some()
            && thread_record(cx, &first).archived_at.is_some()
            && thread_record(cx, &second).archived_at.is_some()
    });
    // The dialog's exit overlay covers the toast for its quarter-second exit.
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    click(cx, window, "toast-undo");
    wait_until(cx, |cx| {
        thread_record(cx, &parent).archived_at.is_none()
            && thread_record(cx, &first).archived_at.is_none()
            && thread_record(cx, &second).archived_at.is_none()
    });
}

#[gpui::test]
fn the_row_menu_asks_about_the_threads_nested_under_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "confirm-archive", serde_json::json!(true));
    let parent = run_shell(cx);
    click(cx, window, &format!("thread-{}", parent.0));
    let child = run_child(cx, &parent);
    crate::tests::sidebar::layout::hover_row(cx, window, &format!("thread-{}", parent.0));
    click(cx, window, &format!("thread-actions-{}", parent.0));
    click(cx, window, "thread-archive");

    confirm_archive(cx, window, "Also archives 1 child thread.");
    wait_until(cx, |cx| {
        thread_record(cx, &parent).archived_at.is_some()
            && thread_record(cx, &child).archived_at.is_some()
    });
}

// The sidebar drops a hidden thread, so its visible child draws at the top level; archiving the
// top parent still takes that child and must say so.
#[gpui::test]
fn the_question_counts_a_visible_thread_under_a_hidden_one(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "confirm-archive", serde_json::json!(true));
    let parent = run_shell(cx);
    click(cx, window, &format!("thread-{}", parent.0));
    let hidden = run_hidden_child(cx, &parent);
    let visible = run_child(cx, &hidden);
    assert!(!shows(cx, window, &format!("thread-{}", hidden.0)));
    assert!(shows(cx, window, &format!("thread-{}", visible.0)));

    archive_from_row(cx, window, &parent);
    confirm_archive(cx, window, "Also archives 1 child thread.");
    wait_until(cx, |cx| {
        thread_record(cx, &parent).archived_at.is_some()
            && thread_record(cx, &hidden).archived_at.is_some()
            && thread_record(cx, &visible).archived_at.is_some()
    });
}

// Restoring a child of an archived thread leaves it under that archived thread, out of the
// sidebar's listing; the parent's question still counts it and the archive still takes it.
#[gpui::test]
fn the_question_counts_a_visible_thread_under_an_archived_one(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "confirm-archive", serde_json::json!(true));
    let parent = run_shell(cx);
    click(cx, window, &format!("thread-{}", parent.0));
    let child = run_child(cx, &parent);
    let grandchild = run_child(cx, &child);
    archive_from_row(cx, window, &child);
    wait_until(cx, |cx| dialog_open(cx, window));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        thread_record(cx, &child).archived_at.is_some()
            && thread_record(cx, &grandchild).archived_at.is_some()
    });
    // The dialog's exit overlay covers the next frame for its quarter second.
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
    let restore = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Unarchive {
                id: grandchild.clone(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(restore).unwrap();
    cx.run_until_parked();
    assert!(thread_record(cx, &grandchild).archived_at.is_none());
    assert!(thread_record(cx, &child).archived_at.is_some());

    archive_from_row(cx, window, &parent);
    confirm_archive(cx, window, "Also archives 1 child thread.");
    wait_until(cx, |cx| {
        thread_record(cx, &parent).archived_at.is_some()
            && thread_record(cx, &grandchild).archived_at.is_some()
    });
}

#[gpui::test]
fn archive_cancel_keeps_the_parent_and_its_children(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let owner = run_shell(cx);
    click(cx, window, &format!("thread-{}", owner.0));
    let child = run_owned(cx, &owner);
    click(cx, window, &format!("thread-{}", owner.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| dialog_open(cx, window));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !dialog_open(cx, window));
    assert!(thread_record(cx, &owner).archived_at.is_none());
    assert!(thread_record(cx, &child).archived_at.is_none());
}

// Selecting a thread marks it read, and that reload reads every thread's ending: a row's menu
// archives its own thread without showing it first.
#[gpui::test]
fn the_row_menu_leaves_the_shown_thread_alone(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let keeper = run_shell(cx);
    click(cx, window, &format!("thread-{}", keeper.0));
    let owner = parent_with_child(cx, window);
    click(cx, window, &format!("thread-{}", keeper.0));

    crate::tests::sidebar::layout::hover_row(cx, window, &format!("thread-{}", owner.0));
    click(cx, window, &format!("thread-actions-{}", owner.0));
    cx.run_until_parked();
    click(cx, window, "thread-archive");
    wait_until(cx, |cx| dialog_open(cx, window));
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(keeper),
        "the question is about another row and leaves the shown thread alone"
    );
    press_key(cx, window, "escape");
}

#[gpui::test]
fn an_archived_child_does_not_ask(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let owner = run_shell(cx);
    click(cx, window, &format!("thread-{}", owner.0));
    let child = run_owned(cx, &owner);
    click(cx, window, &format!("thread-{}", child.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &child).archived_at.is_some());

    click(cx, window, &format!("thread-{}", owner.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &owner).archived_at.is_some());
    assert!(!dialog_open(cx, window));
}

#[gpui::test]
fn dont_ask_again_saves_false_and_the_next_parent_archives_at_once(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = parent_with_child(cx, window);
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| dialog_open(cx, window));
    click(cx, window, "archive-dont-ask");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| thread_record(cx, &first).archived_at.is_some());
    assert_eq!(saved(cx, "confirm-archive"), serde_json::json!(false));

    let second = parent_with_child(cx, window);
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &second).archived_at.is_some());
    assert!(
        !dialog_open(cx, window),
        "the saved choice is not asked again"
    );
}

#[gpui::test]
fn the_confirm_archive_preference_turns_the_parent_warning_back_on(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "confirm-archive", serde_json::json!(false));
    let first = parent_with_child(cx, window);
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &first).archived_at.is_some());
    assert!(!dialog_open(cx, window));

    set_preference(cx, "confirm-archive", serde_json::json!(true));
    let _second = parent_with_child(cx, window);
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| dialog_open(cx, window));
    press_key(cx, window, "escape");
}

// The row leaves before the archive op's tail (cleanup) runs, so a slow teardown never holds
// the sidebar.
#[gpui::test]
fn archive_removes_the_row_before_the_op_finishes(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let agent = data.path().join("agent").join("threads").join(&id.0);
    std::fs::create_dir_all(&agent).unwrap();
    let (release, held) = async_channel::bounded(1);
    let workspace = cx.update(|cx| Workspace::global(cx));
    cx.update(|cx| {
        workspace.update(cx, |workspace, _| workspace.hold_archive(held));
    });

    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| !shows(cx, window, &format!("thread-{}", id.0)));
    assert!(agent.exists(), "the op still waits at its tail");
    let archived = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .thread_records(cx)
            .iter()
            .any(|thread| thread.id == id && thread.archived_at.is_some())
    });
    assert!(archived);

    release.try_send(()).unwrap();
    wait_until(cx, |_| !agent.exists());
}

// Selecting the next thread after an archive marks it read, and that reload reads every
// thread's ending. The archive is dispatched first, so the archived row leaves before it.
#[gpui::test]
fn archiving_the_shown_thread_leaves_before_the_next_thread_is_marked_read(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, _data) = open(cx);
    let keeper = run_shell(cx);
    let owner = parent_with_child(cx, window);
    let (release, held) = async_channel::bounded(1);
    let workspace = cx.update(|cx| Workspace::global(cx));
    cx.update(|cx| workspace.update(cx, |workspace, _| workspace.hold_read(held)));

    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| dialog_open(cx, window));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| !shows(cx, window, &format!("thread-{}", owner.0)));
    assert!(
        shows(cx, window, &format!("thread-{}", keeper.0)),
        "the next thread stays in the list"
    );

    release.try_send(()).unwrap();
}

#[gpui::test]
fn the_archive_prompt_takes_the_keyboard_and_gives_it_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let owner = parent_with_child(cx, window);
    cx.dispatch_action(window, FocusSidebar);
    wait_until(cx, |cx| focused_name(cx, window).is_some());
    let before = focused_name(cx, window);

    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| dialog_open(cx, window));
    wait_until(cx, |cx| {
        focused_of(cx, window, "archive-confirm") == Some(true)
    });
    press_key(cx, window, "tab");
    wait_until(cx, |cx| {
        focused_of(cx, window, "archive-dont-ask") == Some(true)
    });
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !dialog_open(cx, window));
    // The dialog's exit overlay covers the window for its quarter-second exit; the keyboard comes
    // back after it, and that return is the event this test is about.
    wait_until(cx, |cx| focused_name(cx, window) == before);
    assert!(thread_record(cx, &owner).archived_at.is_none());
}

#[gpui::test]
fn the_archive_prompt_fits_a_narrow_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let _owner = parent_with_child(cx, window);
    cx.simulate_window_resize(window, size(px(560.), px(720.)));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| dialog_open(cx, window));
    for name in ["archive-confirm", "archive-dont-ask"] {
        let bounds = bounds_of(cx, window, name);
        assert!(
            bounds.origin.x >= px(0.) && bounds.origin.x + bounds.size.width <= px(560.),
            "{name} stays inside the window: {bounds:?}"
        );
    }
}

// The dialog opens on Archive, so its ring must be drawn inside the fill, where the label colour
// reads against it. On the element's own edge the ring lands on the dialog's surface, which is
// that same label colour, and the focused button then looks exactly like an unfocused one.
#[gpui::test]
fn the_archive_button_rings_its_fill_in_the_label_colour(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let _owner = parent_with_child(cx, window);
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| dialog_open(cx, window));
    wait_until(cx, |cx| {
        focused_of(cx, window, "archive-confirm") == Some(true)
    });
    let (fill, ring) = cx.update(|cx| (cx.theme().primary, cx.theme().primary_foreground));
    assert!(
        contrast(ring, fill) >= 3.,
        "the label colour reads against the fill it rings: {:.1}:1",
        contrast(ring, fill)
    );
    // The dialog fades and slides in, and a draw alone reuses the retained view, so drive a
    // refreshed frame each tick until the entrance has painted the button at full opacity.
    wait_until(cx, |cx| {
        frames_requested_by_a_draw(cx, window);
        filled_with(cx, window, "archive-confirm", fill)
    });
    assert!(
        filled_with(cx, window, "archive-confirm", fill),
        "the button keeps its fill while it holds the keyboard"
    );
    assert!(
        ringed_inside(cx, window, "archive-confirm", ring),
        "the ring is drawn inside the fill, where the label colour reads, not on the dialog surface at the edge"
    );

    press_key(cx, window, "tab");
    wait_until(cx, |cx| {
        focused_of(cx, window, "archive-dont-ask") == Some(true)
    });
    frames_requested_by_a_draw(cx, window);
    assert!(
        !ringed_inside(cx, window, "archive-confirm", ring),
        "the ring marks the keyboard focus only"
    );
}

#[gpui::test]
fn space_ticks_the_archive_checkbox_and_enter_offers_the_archive(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let owner = parent_with_child(cx, window);
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| dialog_open(cx, window));
    wait_until(cx, |cx| {
        focused_of(cx, window, "archive-confirm") == Some(true)
    });
    press_key(cx, window, "tab");
    wait_until(cx, |cx| {
        focused_of(cx, window, "archive-dont-ask") == Some(true)
    });
    assert_eq!(selected_of(cx, window, "archive-dont-ask"), Some(false));

    cx.simulate_keystrokes(window, "space");
    wait_until(cx, |cx| {
        selected_of(cx, window, "archive-dont-ask") == Some(true)
    });
    press_key(cx, window, "shift-tab");
    wait_until(cx, |cx| {
        focused_of(cx, window, "archive-confirm") == Some(true)
    });
    press_key(cx, window, "enter");
    wait_until(cx, |cx| thread_record(cx, &owner).archived_at.is_some());
    assert_eq!(saved(cx, "confirm-archive"), serde_json::json!(false));
}

// A parent thread and one thread nested under it, with the parent shown.
fn parent_with_child(cx: &mut TestAppContext, window: AnyWindowHandle) -> ThreadId {
    let owner = run_shell(cx);
    click(cx, window, &format!("thread-{}", owner.0));
    let _child = run_child(cx, &owner);
    click(cx, window, &format!("thread-{}", owner.0));
    owner
}

fn dialog_open(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    cx.update_window(window, |_, window, cx| window.has_active_dialog(cx))
        .unwrap_or(false)
}

// The person's menu is taller than a short window, so it scrolls rather than reaching off the edge;
// the top of it, the thread's own actions, still opens in view.
#[gpui::test]
fn the_thread_menu_keeps_its_actions_in_view_in_a_short_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    cx.simulate_window_resize(window, size(px(1400.), px(360.)));
    cx.run_until_parked();
    click(cx, window, &format!("thread-{}", id.0));
    click(cx, window, "thread-actions-trigger");
    for row in ["thread-pin", "thread-archive", "thread-rename"] {
        assert!(shows(cx, window, row), "{row} opened out of view");
    }
    let menu = bounds_of(cx, window, "popup-menu");
    assert!(
        menu.origin.y.as_f32() >= 0. && menu.origin.y.as_f32() + menu.size.height.as_f32() <= 360.,
        "the menu reaches past the window: {menu:?}"
    );
}

#[gpui::test]
fn a_muted_thread_shows_its_mark_beside_the_title(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    assert!(!shows(cx, window, "title-muted"));
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Notify {
                id: id.clone(),
                level: kg_domain::ThreadNotify::Muted,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(task).unwrap();
    wait_until(cx, |cx| shows(cx, window, "title-muted"));
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Notify {
                id: id.clone(),
                level: kg_domain::ThreadNotify::Default,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(task).unwrap();
    wait_until(cx, |cx| !shows(cx, window, "title-muted"));
}

// A running terminal program stops from the thread menu's first row, and the row is absent once
// it has stopped.
#[gpui::test]
fn a_running_terminal_stops_from_the_thread_menu(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "thread-actions-trigger"));
    assert!(
        !shows(cx, window, "stop"),
        "the title bar has a Stop button"
    );
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| shows(cx, window, "thread-stop"));
    assert_eq!(label(cx, window, "thread-stop"), "Stop");
    assert_eq!(
        role_of(cx, window, "thread-stop"),
        Some(gpui::Role::MenuItem)
    );
    let stop_key = Kbd::format(
        &crate::keys::parse_chord(&chord("StopThread"), kg_domain::KeyPlatform::host()).unwrap(),
    );
    assert!(shows(cx, window, "thread-stop-key"));
    assert_eq!(
        value_of(cx, window, "thread-stop-key"),
        Some(stop_key),
        "Stop shows the key it answers to"
    );
    let stop_top = bounds_of(cx, window, "thread-stop").origin.y;
    let pin_top = bounds_of(cx, window, "thread-pin").origin.y;
    assert!(
        stop_top < pin_top,
        "Stop is the first row: {stop_top} against pin {pin_top}"
    );
    click(cx, window, "thread-stop");
    wait_until(cx, |cx| {
        thread_record(cx, &id).status == kg_domain::ThreadStatus::Idle
    });
    wait_until(cx, |cx| shows(cx, window, "ended"));
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
    assert!(
        !shows(cx, window, "thread-stop"),
        "a stopped program still offers Stop"
    );
}

// A running chat's prompt row cancels its reply and keeps the agent; its thread menu starts
// with Stop agent, which ends the thread and the agent.
#[gpui::test]
fn a_chat_has_no_stop_in_its_title_bar(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = idle_chat(cx, data.path());
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "thread-actions-trigger"));
    assert!(!shows(cx, window, "stop"));
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| shows(cx, window, "thread-stop"));
    assert_eq!(label(cx, window, "thread-stop"), "Stop agent");
    assert_eq!(
        role_of(cx, window, "thread-stop"),
        Some(gpui::Role::MenuItem)
    );
    let stop_top = bounds_of(cx, window, "thread-stop").origin.y;
    let pin_top = bounds_of(cx, window, "thread-pin").origin.y;
    assert!(
        stop_top < pin_top,
        "Stop agent is the first row: {stop_top} against pin {pin_top}"
    );
}

// A chat thread as a seeded store record, so a test picks whether a turn is open.
fn seeded_chat(cx: &mut TestAppContext, data: &std::path::Path, id: &str, title: &str) -> ThreadId {
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    let id = ThreadId(id.into());
    let mut thread =
        crate::tests::kagan::acp_thread(id.clone(), title, kg_domain::ThreadStatus::Active);
    thread.last_read_at = Some(kg_domain::Timestamp(0));
    store.put_thread(&thread).unwrap();
    drop(store);
    // The row was written straight to the store, so read the workspace again.
    crate::tests::kagan::refresh_thread(cx, &id);
    cx.run_until_parked();
    id
}

// A chat thread that is running with no turn open, as a seeded store record.
fn idle_chat(cx: &mut TestAppContext, data: &std::path::Path) -> ThreadId {
    seeded_chat(cx, data, "thr_idle_chat", "Idle chat")
}

// A toast is content-sized up to 380 points, in the center's top-right corner, clear of the
// right panel that owns the window's right edge.
#[gpui::test]
fn a_toast_is_compact_and_sits_in_the_centers_corner(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let id = run_titled(cx, "A short title");
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| shows(cx, window, "toast"));
    let toast = bounds_of(cx, window, "toast");
    assert!(
        toast.size.width.as_f32() <= 320.5,
        "width {}",
        toast.size.width
    );
    assert!(
        toast.size.width.as_f32() <= 320.,
        "a short title makes a short card: {}",
        toast.size.width
    );
    let center = bounds_of(cx, window, "center");
    let toast_right = (toast.origin.x + toast.size.width).as_f32();
    let center_right = (center.origin.x + center.size.width).as_f32();
    assert!(
        toast_right <= center_right + 0.5,
        "toast {toast_right} center {center_right}"
    );
    assert!(
        (toast.origin.y - center.origin.y).as_f32() <= 20.,
        "the top inset: {}",
        (toast.origin.y - center.origin.y).as_f32()
    );
    if shows(cx, window, "right-sidebar") {
        let right = bounds_of(cx, window, "right-sidebar");
        assert!(
            toast_right <= right.origin.x.as_f32() + 0.5,
            "toast {toast_right} right panel {}",
            right.origin.x
        );
    }

    let long =
        "A title that is far too long to fit in one compact toast, and it keeps going".repeat(2);
    let id = run_titled(cx, &long);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| shows(cx, window, "toast"));
    let toast = bounds_of(cx, window, "toast");
    assert!(
        toast.size.width.as_f32() > 320.5,
        "a long title takes the room it needs: {}",
        toast.size.width
    );
    assert!(
        toast.size.width.as_f32() <= 380.5,
        "a long title is capped: {}",
        toast.size.width
    );
    let message = bounds_of(cx, window, "toast-message");
    assert!(
        message.size.height.as_f32() > 20.,
        "a long title wraps onto a second line: {}",
        message.size.height
    );
    assert_eq!(
        label(cx, window, "toast-message"),
        format!("Archived “{long}”"),
        "the whole title is the message's name and tooltip"
    );
}

// A drawer drawn over the page owns the page's right edge: the card keeps the drawer's width and
// its own 8-point gap clear, so Undo and Dismiss stay clickable under it.
#[gpui::test]
fn a_toast_keeps_clear_of_a_drawer_drawn_over_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    let shown = run_titled(cx, "The thread on screen");
    let leaving = run_titled(cx, "The thread that leaves");
    click(cx, window, &format!("thread-{}", shown.0));
    wait_until(cx, |cx| shows(cx, window, "terminal-grid"));
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));

    archive_from_row(cx, window, &leaving);
    wait_until(cx, |cx| shows(cx, window, "toast"));
    let toast = bounds_of(cx, window, "toast");
    let drawer = bounds_of(cx, window, "right-sidebar");
    let (toast_right, drawer_left) = (
        (toast.origin.x + toast.size.width).as_f32(),
        drawer.origin.x.as_f32(),
    );
    assert!(
        toast_right <= drawer_left,
        "toast ends at {toast_right}, the drawer starts at {drawer_left}"
    );
    assert!(shows(cx, window, "toast-undo"), "Undo is drawn");
    assert!(shows(cx, window, "toast-dismiss"), "Dismiss is drawn");
    // The card is a window transient: the drawer's scrim must not take its click. A click outside
    // the panels closes them by design, so the proof is that the card heard the click at all.
    click(cx, window, "toast-dismiss");
    assert!(!shows(cx, window, "toast"), "Dismiss reached the card");
}

#[gpui::test]
fn three_toasts_stack_and_the_fourth_drops_the_oldest(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    for number in 1..=4 {
        let title = format!("Stacked toast {number}");
        let id = run_titled(cx, &title);
        click(cx, window, &format!("thread-{}", id.0));
        cx.dispatch_action(window, ArchiveThread);
        wait_until(cx, |cx| {
            toast_messages(cx, window)
                .iter()
                .any(|message| message.contains(&title))
        });
    }
    let messages = toast_messages(cx, window);
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert!(
        !messages
            .iter()
            .any(|message| message.contains("Stacked toast 1")),
        "the oldest dropped: {messages:?}"
    );
    assert_eq!(
        value_of(cx, window, "toast-message").as_deref(),
        Some("Archived “Stacked toast 4”"),
        "the newest is nearest the corner"
    );
}

#[gpui::test]
fn an_undo_toast_lasts_its_ten_second_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| shows(cx, window, "toast"));
    cx.executor().advance_clock(Duration::from_secs(9));
    cx.run_until_parked();
    assert!(shows(cx, window, "toast"), "the undo window is ten seconds");
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(!shows(cx, window, "toast"));
}

#[gpui::test]
fn a_toast_waits_under_the_pointer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_titled(cx, "Held toast");
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| shows(cx, window, "toast"));
    let center = bounds_of(cx, window, "toast").center();
    hover_to(cx, window, center);
    cx.executor().advance_clock(Duration::from_secs(11));
    cx.run_until_parked();
    assert!(shows(cx, window, "toast"), "the pointer keeps it");
    hover_to(cx, window, point(px(2.), px(2.)));
    cx.executor().advance_clock(Duration::from_secs(11));
    cx.run_until_parked();
    assert!(!shows(cx, window, "toast"));
}

#[gpui::test]
fn the_keyboard_focuses_the_latest_toast_and_escape_gives_it_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| shows(cx, window, "toast"));
    cx.dispatch_action(window, crate::kagan::actions::FocusSidebar);
    wait_until(cx, |cx| focused_name(cx, window).is_some());
    let before = focused_name(cx, window);
    cx.dispatch_action(window, FocusLatestToast);
    wait_until(cx, |cx| focused_of(cx, window, "toast-stack") == Some(true));
    cx.executor().advance_clock(Duration::from_secs(11));
    cx.run_until_parked();
    assert!(shows(cx, window, "toast"), "the keyboard holds it");
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "toast"));
    assert_eq!(
        focused_name(cx, window),
        before,
        "the keyboard returns where it was"
    );
}

// An inactive window withholds the focus-out event, so the stack reads its hold each frame: a
// toast shown after the keyboard leaves still expires.
#[gpui::test]
fn a_toast_expires_after_the_keyboard_leaves_the_stack(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| shows(cx, window, "toast"));
    cx.dispatch_action(window, FocusLatestToast);
    wait_until(cx, |cx| focused_of(cx, window, "toast-stack") == Some(true));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "toast"));
    show_a_plain_toast(cx, window);
    cx.executor().advance_clock(Duration::from_secs(6));
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "toast"),
        "the hold left with the keyboard"
    );
}

// Archived draws Close and its search field in the corner the stack uses, so the stack starts
// under them.
#[gpui::test]
fn a_toast_stays_off_the_archived_pages_close_and_search(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-search"));
    let toast = bounds_of(cx, window, "toast");
    assert!(
        !toast.intersects(&bounds_of(cx, window, "archived-close")),
        "the toast is over Close: {toast:?}"
    );
    assert!(
        !toast.intersects(&bounds_of(cx, window, "archived-search")),
        "the toast is over the search field: {toast:?}"
    );
    assert_below_the_band(cx, window, &toast, &["archived-close", "archived-search"]);
}

// Restoring the last archived thread draws the empty state in the corner the stack uses; the card
// that says what came back must not land on its title or its one sentence.
#[gpui::test]
fn a_restore_toast_keeps_clear_of_the_empty_archived_state(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_titled(cx, "The one archived thread");
    archive_from_row(cx, window, &id);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("restore-{}", id.0)));

    click(cx, window, &format!("restore-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "archived-empty"));
    wait_until(cx, |cx| shows(cx, window, "toast"));
    // The stack measures the empty band a frame after the list loads; the toast waits for it, so
    // the test waits until the toast clears the empty state.
    wait_until(cx, |cx| {
        let toast = bounds_of(cx, window, "toast");
        let empty = bounds_of(cx, window, "archived-empty");
        !toast.intersects(&empty)
    });
    let toast = bounds_of(cx, window, "toast");
    let empty = bounds_of(cx, window, "archived-empty");
    assert!(
        !toast.intersects(&empty),
        "the toast {toast:?} covers the empty state {empty:?}"
    );
    assert_below_the_band(cx, window, &toast, &["archived-empty"]);
}

// A toast that settled before a screen switch is not left at the old screen's top: the frame the
// click draws has no measured band yet, so it draws no card, and the next frame places it.
#[gpui::test]
fn a_settled_toast_follows_the_archived_band(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    // The click's own frame, before the archived list's load repaints: the band is still unmeasured.
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click(window, &ElementId::Name("archived".into()), cx)
            .expect("an archived row");
    })
    .unwrap();
    assert!(shows(cx, window, "archived-search"), "the page opened");
    if let Some(toast) = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::bounds(window, "toast")
        })
        .unwrap()
    {
        let close = bounds_of(cx, window, "archived-close");
        let search = bounds_of(cx, window, "archived-search");
        assert!(
            !toast.intersects(&close) && !toast.intersects(&search),
            "no card waits on the switch frame's controls: {toast:?}"
        );
    }
    cx.run_until_parked();
    let toast = bounds_of(cx, window, "toast");
    assert_below_the_band(cx, window, &toast, &["archived-close", "archived-search"]);
}

// Skills wraps its hint above the toolbar in the corner the stack uses, so the stack starts under
// the toolbar at the narrow center a shown thread leaves.
#[gpui::test]
fn a_toast_stays_off_the_skills_toolbar(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(1120.), px(720.)));
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.show_skills(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    show_a_plain_toast(cx, window);
    let toast = bounds_of(cx, window, "toast");
    for control in [
        "skills-search",
        "skills-filter",
        "skills-sort",
        "skills-new",
    ] {
        assert!(
            !toast.intersects(&bounds_of(cx, window, control)),
            "the toast {toast:?} is over {control} {:?}",
            bounds_of(cx, window, control)
        );
    }
    assert_below_the_band(
        cx,
        window,
        &toast,
        &[
            "skills-search",
            "skills-filter",
            "skills-sort",
            "skills-new",
        ],
    );
}

// A review draws its header, then the file bar and the file list's bar in the same corner.
#[gpui::test]
fn a_toast_stays_off_the_reviews_file_bar(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    cx.simulate_window_resize(window, size(px(1120.), px(720.)));
    repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review"));
    show_a_plain_toast(cx, window);
    let toast = bounds_of(cx, window, "toast");
    for control in [
        "review-close",
        "review-file-bar",
        "review-tree-bar",
        "review-filter",
        "review-more",
        "review-prev-file",
        "review-next-file",
    ] {
        assert!(
            !toast.intersects(&bounds_of(cx, window, control)),
            "the toast {toast:?} is over {control} {:?}",
            bounds_of(cx, window, control)
        );
    }
    assert_below_the_band(
        cx,
        window,
        &toast,
        &["review-close", "review-file-bar", "review-tree-bar"],
    );
}

// A placement that clears each control at zero can still be above the band; the stack starts
// under its lowest control.
fn assert_below_the_band(
    cx: &mut TestAppContext,
    window: gpui::AnyWindowHandle,
    toast: &gpui::Bounds<gpui::Pixels>,
    band: &[&str],
) {
    let lowest = band
        .iter()
        .map(|name| bounds_of(cx, window, name))
        .map(|bounds| (bounds.origin.y + bounds.size.height).as_f32())
        .fold(0., f32::max);
    let gap = cx.update(|cx| crate::theme::space(crate::theme::SpaceStep::Sm, cx));
    assert!(
        toast.origin.y.as_f32() >= lowest + gap,
        "the stack starts {gap} under the band: {toast:?} lowest {lowest}"
    );
}

// A key with nothing to act on says why, and that is a plain toast on any screen.
fn show_a_plain_toast(cx: &mut TestAppContext, window: gpui::AnyWindowHandle) {
    cx.simulate_keystrokes(window, &chord("NextThreadNeedingYou"));
    wait_until(cx, |cx| shows(cx, window, "toast"));
}

// A toast holding one of the archive titles, in the order they stack: newest first.
fn toast_messages(cx: &mut TestAppContext, window: gpui::AnyWindowHandle) -> Vec<String> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::snapshots(window)
            .into_iter()
            .filter(|element| {
                element.path.last().is_some_and(|id| match id {
                    ElementId::Name(name) => name.starts_with("toast-message"),
                    _ => false,
                })
            })
            .filter_map(|element| element.value.as_deref().map(str::to_owned))
            .collect()
    })
    .unwrap()
}

fn run_titled(cx: &mut TestAppContext, title: &str) -> ThreadId {
    let run = Run {
        link: kg_domain::Link::Terminal,
        project_id: ProjectId("prj_kagan".into()),
        program: shell().into(),
        title: Some(title.into()),
        environment: EnvironmentSpec::Personal,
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

// The parent picker lists the threads a thread may attach under: the same project and still
// listed, without the thread itself, its current parent, the threads nested under it, or a move
// past depth four. Threads that already have children come first, keeping their order.
#[gpui::test]
fn eligible_parents_lists_attachable_threads_with_parents_first(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    let seed = run_shell(cx);
    let base = thread_record(cx, &seed);
    let thread = |id: &str| Thread {
        id: ThreadId(id.into()),
        title: id.into(),
        ..base.clone()
    };
    let child_of = |id: &str, parent: &str| Thread {
        parent_thread_id: Some(ThreadId(parent.into())),
        ..thread(id)
    };
    let current = thread("thr_current");
    let solo = thread("thr_solo");
    let kid = child_of("thr_kid", "thr_current");
    let grandkid = child_of("thr_grandkid", "thr_kid");
    let archived = Thread {
        archived_at: Some(Timestamp(1)),
        ..thread("thr_archived")
    };
    let hidden = Thread {
        visibility: Visibility::Hidden,
        ..thread("thr_hidden")
    };
    let away = Thread {
        project_id: ProjectId("prj_other".into()),
        ..thread("thr_away")
    };
    let first = thread("thr_first");
    let second = child_of("thr_second", "thr_first");
    let third = child_of("thr_third", "thr_second");
    let fourth = child_of("thr_fourth", "thr_third");
    let threads = [
        current.clone(),
        solo.clone(),
        kid.clone(),
        grandkid,
        archived,
        hidden,
        away,
        first.clone(),
        second.clone(),
        third,
        fourth,
    ];
    let ids = |threads: Vec<Thread>| {
        threads
            .into_iter()
            .map(|thread| thread.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(eligible_parents(&current, &threads)),
        [first.id.clone(), solo.id.clone()]
    );
    assert_eq!(
        ids(eligible_parents(&kid, &threads)),
        [first.id, second.id, solo.id]
    );
}

// Attaching from the thread menu opens the parent picker, and the picked thread becomes the parent.
#[gpui::test]
fn attaching_from_the_menu_files_the_thread_under_the_picked_parent(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let parent = run_shell(cx);
    let child = run_shell(cx);
    click(cx, window, &format!("thread-{}", child.0));
    click(cx, window, "thread-actions-trigger");
    cx.run_until_parked();
    assert!(shows(cx, window, "thread-parent-attach"));
    click(cx, window, "thread-parent-attach");
    wait_until(cx, |cx| shows(cx, window, "thread-parent-search"));
    click(cx, window, &format!("thread-parent-{}", parent.0));
    wait_until(cx, |cx| {
        thread_record(cx, &child).parent_thread_id == Some(parent.clone())
    });
}

// The attached thread's menu names its parent: opening it shows the parent, and the × detaches.
#[gpui::test]
fn the_attached_menu_opens_its_parent_and_detaches(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let parent = run_shell(cx);
    let child = run_child(cx, &parent);
    click(cx, window, &format!("thread-{}", child.0));
    click(cx, window, "thread-actions-trigger");
    cx.run_until_parked();
    assert!(shows(cx, window, "thread-parent-open"));
    assert_eq!(
        label(cx, window, "thread-parent-open"),
        thread_record(cx, &parent).title
    );
    click(cx, window, "thread-parent-open");
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(parent.clone())
    });
    click(cx, window, &format!("thread-{}", child.0));
    click(cx, window, "thread-actions-trigger");
    cx.run_until_parked();
    click(cx, window, "thread-parent-detach");
    wait_until(cx, |cx| {
        thread_record(cx, &child).parent_thread_id.is_none()
    });
}

// A row's menu attaches the row's thread without showing it.
#[gpui::test]
fn a_row_menu_attaches_the_row_thread_without_showing_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let shown_thread = named_thread(cx, "Shown thread");
    let row = named_thread(cx, "Row thread");
    click(cx, window, &format!("thread-{}", shown_thread.0));
    hover_row(cx, window, &format!("thread-{row}"));
    click(cx, window, &format!("thread-actions-{row}"));
    cx.run_until_parked();
    assert!(shows(cx, window, "thread-parent-attach"));
    click(cx, window, "thread-parent-attach");
    wait_until(cx, |cx| shows(cx, window, "thread-parent-search"));
    click(cx, window, &format!("thread-parent-{}", shown_thread.0));
    wait_until(cx, |cx| {
        thread_record(cx, &row).parent_thread_id == Some(shown_thread.clone())
    });
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(shown_thread)
    );
}

// The parent card's cursor row stands out like a chosen project row.
#[gpui::test]
fn the_parent_card_cursor_row_stands_out_on_the_card(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    let child = run_shell(cx);
    click(cx, window, &format!("thread-{}", child.0));
    click(cx, window, "thread-actions-trigger");
    cx.run_until_parked();
    click(cx, window, "thread-parent-attach");
    wait_until(cx, |cx| shows(cx, window, "thread-parent-search"));
    press_key(cx, window, "down");
    let row = [&first, &second]
        .into_iter()
        .map(|id| format!("thread-parent-{}", id.0))
        .find(|row| selected_of(cx, window, row) == Some(true))
        .expect("the cursor is on a parent row");
    chosen_card_row_stands_out(cx, window, &row);
}

// Escape closes the parent picker and returns the keyboard to the control that opened it.
#[gpui::test]
fn escape_closes_the_parent_card_and_returns_the_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let opener = focused_name(cx, window);
    click(cx, window, "thread-actions-trigger");
    cx.run_until_parked();
    click(cx, window, "thread-parent-attach");
    wait_until(cx, |cx| shows(cx, window, "thread-parent-search"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "thread-parent-search"));
    assert_eq!(focused_name(cx, window), opener);
}

#[gpui::test]
fn chat_cache_is_bounded_by_lru_limit(cx: &mut TestAppContext) {
    let (kagan, window, data) = super::open_empty(cx);
    let project_id = ProjectId("prj_cache".into());
    {
        let store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
        store
            .put_project(&kg_domain::Project {
                id: project_id.clone(),
                kind: kg_domain::ProjectKind::Standard,
                name: "cache-proj".into(),
                path: "/tmp/cache-proj".into(),
                git_remote_url: None,
                sort: 0,
                program: None,
            })
            .unwrap();
        for idx in 0..12 {
            let mut thread = super::acp_thread(
                ThreadId(format!("thr_cache_{idx:02}")),
                &format!("Chat {idx}"),
                kg_domain::ThreadStatus::Idle,
            );
            thread.project_id = project_id.clone();
            store.put_thread(&thread).unwrap();
        }
    }
    super::refresh_thread(cx, &ThreadId("thr_cache_00".into()));
    for idx in 0..12 {
        let id = ThreadId(format!("thr_cache_{idx:02}"));
        cx.update_window(window, |_, window, cx| {
            kagan.update(cx, |kagan, cx| kagan.select(id, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    }
    let cached = kagan.read_with(cx, |kagan, _| kagan.cached_chats_for_test());
    assert!(
        cached <= 8,
        "cached chat views must stay bounded, got {cached}"
    );
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(ThreadId("thr_cache_11".into()))
    );
}

#[gpui::test]
fn a_chat_stays_visible_and_interactive_after_an_overlay_closes(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let id = ThreadId("thr_chat_overlay".into());
    {
        let mut store = kg_store::Store::open(data.path().join("kagan.sqlite3")).unwrap();
        store
            .put_thread(&super::acp_thread(
                id.clone(),
                "Chat overlay",
                kg_domain::ThreadStatus::Active,
            ))
            .unwrap();
        store
            .append_events(
                &id,
                Timestamp(1),
                vec![
                    EventKind::Message {
                        role: Role::User,
                        text: "before the overlay".into(),
                        message_id: None,
                        origin: None,
                        attachments: Vec::new(),
                    },
                    EventKind::Commands {
                        commands: vec![kg_domain::ThreadCommand {
                            name: "compact".into(),
                            description: "Summarise the conversation".into(),
                            hint: None,
                        }],
                    },
                ],
            )
            .unwrap();
    }
    super::refresh_thread(cx, &id);
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-message-1").as_deref() == Some("before the overlay")
    });
    let chat = cx
        .update(|cx| kagan.read(cx).chat_view())
        .expect("chat view");

    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.show_skills(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "skills-search"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    wait_until(cx, |cx| !shows(cx, window, "skills-search"));
    assert!(
        chat.read_with(cx, |chat, _| chat.is_visible()),
        "the revealed chat is visible again"
    );

    cx.update(|cx| {
        Workspace::global(cx).update(cx, |_, cx| {
            cx.emit(kg_core::WorkspaceEvent::Event {
                event: Box::new(Event {
                    thread_id: id.clone(),
                    seq: 3,
                    at: Timestamp(2),
                    kind: EventKind::Message {
                        role: Role::Agent,
                        text: "after the overlay".into(),
                        message_id: None,
                        origin: None,
                        attachments: Vec::new(),
                    },
                }),
                project_id: ProjectId("prj_kagan".into()),
            });
        });
    });
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-message-3").as_deref() == Some("after the overlay")
    });

    click(cx, window, "chat-prompt");
    wait_until(cx, |cx| focused_of(cx, window, "chat-prompt") == Some(true));
    cx.simulate_input(window, "/");
    wait_until(cx, |cx| shows(cx, window, "chat-command-row-compact"));
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "chat-picker-overlay"));
    assert_eq!(value_of(cx, window, "chat-prompt").as_deref(), Some("/"));
    cx.simulate_input(window, "still");
    wait_until(cx, |cx| {
        value_of(cx, window, "chat-prompt").as_deref() == Some("/still")
    });
}
