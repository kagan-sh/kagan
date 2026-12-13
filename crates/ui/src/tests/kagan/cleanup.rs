#[cfg(unix)]
use std::time::Duration;

#[cfg(unix)]
use gpui_kit::Entity;
use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{AutomationOp, EnvironmentSpec, Link, Op, OpResult, ProjectId, ThreadId, ThreadOp};
#[cfg(unix)]
use kg_domain::{EnvironmentStatus, Run, ThreadStatus};

#[cfg(unix)]
use crate::kagan::{ArchiveThread, Kagan, StopThread};

use super::approvals_waiting;
use super::{
    add_project, bounds_of, click, focused_name, focused_of, label, open, present, press_key,
    run_child, run_shell, shows, thread_record, wait_until,
};
#[cfg(unix)]
use super::{
    commit_setup, committed_repo, environment_of, scroll_form_to_end, set_program, shell, shown,
};

fn archive(cx: &mut TestAppContext, id: &ThreadId) {
    let task =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Archive { id: id.clone() }), cx));
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
}

fn gone(cx: &mut TestAppContext, id: &ThreadId) -> bool {
    let task =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Get { id: id.clone() }), cx));
    cx.foreground_executor().block_test(task).is_err()
}

fn question(cx: &mut TestAppContext) -> (kg_domain::PendingInteractionId, String) {
    cx.update(|cx| {
        let approval = Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("a question");
        (approval.id.clone(), approval.title.clone())
    })
}

fn answer(cx: &mut TestAppContext, option: &str) {
    let (id, _) = question(cx);
    let answered = cx.update(|cx| Workspace::answer_standalone(id, option.into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    cx.run_until_parked();
}

// A wheel over an archived row, the way a person scrolls the list.
fn wheel(cx: &mut TestAppContext, window: AnyWindowHandle, row: &str, dy: f32) {
    let rows = gpui_kit::ElementId::Name(row.to_owned().into());
    cx.update_window(window, |_, window, cx| {
        let delta = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(dy)));
        crate::ui_dispatch::scroll_within(window, &rows, None, delta, cx).unwrap();
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_archived_page_deletes_every_archived_thread_in_one_question(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    archive(cx, &first);
    archive(cx, &second);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));

    click(cx, window, "archived-delete");
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    let (_, asked) = question(cx);
    assert!(asked.contains("2 archived threads"), "{asked}");

    answer(cx, "approve");
    wait_until(cx, |cx| shows(cx, window, "archived-empty"));
    assert!(
        !shows(cx, window, "archived-delete"),
        "nothing left to delete"
    );
    assert!(gone(cx, &first) && gone(cx, &second));
}

// A restore made while the delete question waits leaves that thread out: the delete reads the set
// again, so it never removes a thread the person brought back.
#[gpui_kit::test]
fn a_thread_restored_while_the_delete_waits_is_kept(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    archive(cx, &first);
    archive(cx, &second);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));
    click(cx, window, "archived-delete");
    wait_until(cx, |cx| approvals_waiting(cx) == 1);

    let restored = cx.update(|cx| {
        Workspace::dispatch(Op::Thread(ThreadOp::Unarchive { id: first.clone() }), cx)
    });
    cx.foreground_executor().block_test(restored).unwrap();
    cx.run_until_parked();

    answer(cx, "approve");
    wait_until(cx, |cx| {
        cx.update(|cx| Workspace::global(cx).read(cx).approvals().next().is_none())
    });
    assert!(!gone(cx, &first), "the restored thread was deleted");
    assert!(gone(cx, &second), "the archived thread was kept");
}

// A question the person raises with a page's own button opens with the keyboard on its safe
// answer, so Enter answers it, Escape closes it and the page stays.
#[gpui_kit::test]
fn a_question_from_archived_delete_opens_on_cancel(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    archive(cx, &first);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));
    click(cx, window, "archived-delete");
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    let id = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .map(|asked| asked.id.clone())
    });
    let id = id.expect("a waiting approval");
    let cancel = format!("answer-{}-decline", id.0);
    wait_until(cx, |cx| focused_of(cx, window, &cancel) == Some(true));
}

// An op that asks nothing still ends with the page question cleared, so the next question opens
// quietly instead of taking the keyboard. The flag is set the way a page delete sets it, then a
// restore ends with no question asked.
#[gpui_kit::test]
fn an_op_that_asks_nothing_clears_the_page_question(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    archive(cx, &first);
    click(cx, window, "archived");
    let restore = format!("restore-{}", first.0);
    wait_until(cx, |cx| shows(cx, window, &restore));
    kagan.update(cx, |kagan, _| kagan.expect_page_question_for_test());
    click(cx, window, &restore);
    wait_until(cx, |cx| shows(cx, window, "archived-empty"));
    kagan.update(cx, |kagan, _| {
        assert!(
            !kagan.page_question_pending_for_test(),
            "the restore ended with the page question still set"
        );
    });
}

// Escape with the keyboard on the page's Close closes the question drawn for the page, and the
// page stays. The question keeps waiting; a second Escape closes the page.
#[gpui_kit::test]
fn escape_on_the_page_closes_its_question_drawer_and_keeps_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    archive(cx, &first);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));
    click(cx, window, "archived-delete");
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    let (id, _) = question(cx);
    let cancel = format!("answer-{}-decline", id.0);
    wait_until(cx, |cx| shows(cx, window, &cancel));
    for _ in 0..8 {
        if focused_name(cx, window).as_deref() == Some("archived-close") {
            break;
        }
        press_key(cx, window, "shift-tab");
    }
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("archived-close"),
        "the keyboard is on the page's Close"
    );

    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, &cancel));
    assert_eq!(approvals_waiting(cx), 1, "the question still waits");
    assert!(
        shows(cx, window, "archived-close"),
        "the page stays under the closed drawer"
    );

    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "archived-close"));
}

// The page's ring holds Close, the search, Delete all, then each row's stops: the row, Restore,
// then Delete. Tab wraps through Close, so Tab never leaves the page and no step lands on nothing.
#[gpui_kit::test]
fn an_archived_row_tabs_restore_then_delete_and_tab_rings_in_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    archive(cx, &id);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    wait_until(cx, |cx| {
        focused_of(cx, window, "archived-search") == Some(true)
    });

    let steps = [
        (
            "archived-delete".to_owned(),
            "Tab from the search lands on Delete all, the next control drawn",
        ),
        (
            format!("thread-{}", id.0),
            "Tab from Delete all lands on the row",
        ),
        (
            format!("restore-{}", id.0),
            "Tab from the row lands on its Restore",
        ),
        (
            format!("delete-{}", id.0),
            "Tab from Restore lands on the row's Delete",
        ),
        (
            "archived-close".to_owned(),
            "the last row's Delete is the list's last stop, so the next Tab wraps to Close",
        ),
    ];
    for (name, why) in steps {
        press_key(cx, window, "tab");
        assert_eq!(
            focused_name(cx, window).as_deref(),
            Some(name.as_str()),
            "{why}"
        );
    }
    press_key(cx, window, "shift-tab");
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some(format!("delete-{}", id.0).as_str()),
        "Shift+Tab from Close wraps to the row's Delete"
    );
}

// Delete on a row removes that one thread after its own question; the other thread stays.
#[gpui_kit::test]
fn a_row_delete_removes_one_thread_after_its_question(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    archive(cx, &first);
    archive(cx, &second);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("delete-{}", first.0)));
    click(cx, window, &format!("delete-{}", first.0));
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    answer(cx, "approve");
    wait_until(cx, |cx| gone(cx, &first));
    wait_until(cx, |cx| !shows(cx, window, &format!("thread-{}", first.0)));
    assert!(shows(cx, window, &format!("thread-{}", second.0)));
}

// Delete all names the full archived count while its question waits, and keeps that label once the
// person declines. Nothing is deleted yet, so the label does not say Deleting….
#[gpui_kit::test]
fn delete_all_names_the_count_while_its_question_waits(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    archive(cx, &first);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));
    click(cx, window, "archived-delete");
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    assert_eq!(label(cx, window, "archived-delete"), "Delete all 1…");
    answer(cx, "decline");
    wait_until(cx, |cx| approvals_waiting(cx) == 0);
    assert_eq!(label(cx, window, "archived-delete"), "Delete all 1…");
}

// Escape with a row focused closes the page, as Settings and Automations do, and the keyboard goes
// back to the control the page opened from.
#[gpui_kit::test]
fn escape_on_an_archived_row_closes_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    archive(cx, &id);
    click(cx, window, "archived");
    wait_until(cx, |cx| {
        focused_of(cx, window, "archived-search") == Some(true)
    });
    press_key(cx, window, "tab");
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("archived-delete"),
        "Tab did not land on Delete, the next control drawn"
    );
    press_key(cx, window, "tab");
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some(format!("thread-{}", id.0).as_str()),
        "Tab did not land on the row"
    );

    press_key(cx, window, "escape");
    cx.run_until_parked();

    assert!(
        !present(cx, window, "archived-title"),
        "Escape did not close the page"
    );
    assert_eq!(
        focused_of(cx, window, "archived"),
        Some(true),
        "the keyboard did not return to the sidebar's Archived row, the control that opened the page"
    );
}

// A row Tab reaches below the fold is scrolled whole into the list's viewport (decision 445).
#[gpui_kit::test]
fn tab_onto_an_archived_row_below_the_fold_scrolls_it_into_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    for _ in 0..20 {
        let id = run_shell(cx);
        archive(cx, &id);
    }
    click(cx, window, "archived");
    wait_until(cx, |cx| {
        focused_of(cx, window, "archived-search") == Some(true)
    });

    // The ring after the search is Delete all, then each row's stops (the row, Restore, Delete), then Close.
    press_key(cx, window, "tab");
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("archived-delete"),
        "Tab did not land on Delete, the next control drawn"
    );
    let mut rows = 0;
    let mut last = String::new();
    for _ in 0..64 {
        press_key(cx, window, "tab");
        let Some(name) = focused_name(cx, window) else {
            break;
        };
        if name.starts_with("thread-") {
            last = name;
            rows += 1;
        } else if !(name.starts_with("restore-") || name.starts_with("delete-")) {
            break;
        }
    }
    assert_eq!(rows, 20, "Tab walked {rows} of the 20 rows");

    let view = bounds_of(cx, window, "archived-scroll");
    let row = bounds_of(cx, window, &last);
    assert!(
        row.top() >= view.top() - px(0.5) && row.bottom() <= view.bottom() + px(0.5),
        "the focused row {last} is not drawn whole: {row:?} in {view:?}"
    );
}

#[gpui_kit::test]
fn an_empty_archived_page_draws_no_delete_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    archive(cx, &id);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));

    click(cx, window, &format!("restore-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "archived-empty"));

    assert!(!shows(cx, window, "archived-delete"));
}

#[gpui_kit::test]
fn the_archived_page_says_it_is_freeing_space_while_the_file_shrinks(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    archive(cx, &first);
    archive(cx, &second);
    let (released, held) = async_channel::bounded(1);
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| workspace.hold_vacuum(held));
    });
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));
    click(cx, window, "archived-delete");
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    answer(cx, "approve");
    cx.run_until_parked();
    assert!(
        cx.update(|cx| Workspace::global(cx).read(cx).freeing_space()),
        "the delete is still running"
    );

    wait_until(cx, |cx| shows(cx, window, "archived-cleaning"));
    assert_eq!(label(cx, window, "archived-cleaning"), "Freeing space…");
    assert_eq!(
        focused_of(cx, window, "archived-close"),
        Some(true),
        "the keyboard moves to Close while the page is busy"
    );

    released.send_blocking(()).unwrap();
    wait_until(cx, |cx| shows(cx, window, "archived-empty"));
}

// The ring holds every control the page draws: a query that leaves no row still draws the search
// and the note's Delete, so Tab from the search reaches the Delete, not Close.
#[gpui_kit::test]
fn a_search_with_no_match_keeps_the_drawn_controls_in_the_ring(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    archive(cx, &id);
    click(cx, window, "archived");
    wait_until(cx, |cx| {
        focused_of(cx, window, "archived-search") == Some(true)
    });

    cx.simulate_input(window, "zzz");
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "archived-empty"));
    assert_eq!(
        label(cx, window, "archived-empty"),
        "No archived threads match."
    );
    assert!(
        shows(cx, window, "archived-delete"),
        "the note keeps its Delete while the list has threads"
    );

    press_key(cx, window, "tab");
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("archived-delete"),
        "Tab from the search reached Close instead of the Delete the page draws"
    );
    press_key(cx, window, "shift-tab");
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("archived-search"),
        "Shift+Tab did not come back to the search"
    );
}

#[gpui_kit::test]
fn a_narrow_archived_page_keeps_the_note_clear_of_delete(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    for _ in 0..3 {
        let id = run_shell(cx);
        archive(cx, &id);
    }
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));

    cx.simulate_window_resize(window, size(px(680.), px(720.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));

    let delete = bounds_of(cx, window, "archived-delete");
    let note = bounds_of(cx, window, "archived-note");
    assert!(
        f32::from(delete.origin.x) + f32::from(delete.size.width) <= 680.,
        "the button stays inside a 680-point window: {delete:?}"
    );
    assert!(
        !note.intersects(&delete),
        "the note wraps instead of running under the button: {note:?} {delete:?}"
    );
}

#[gpui_kit::test]
fn tab_reaches_the_delete_and_escape_leaves_the_threads_alone(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    archive(cx, &id);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-delete"));

    let mut reached = focused_of(cx, window, "archived-delete") == Some(true);
    for _ in 0..8 {
        if reached {
            break;
        }
        press_key(cx, window, "tab");
        cx.run_until_parked();
        reached = focused_of(cx, window, "archived-delete") == Some(true);
    }
    assert!(reached, "Tab never reached Delete archived…");

    press_key(cx, window, "enter");
    wait_until(cx, |cx| approvals_waiting(cx) == 1);
    press_key(cx, window, "escape");
    cx.run_until_parked();

    assert!(
        thread_record(cx, &id).archived_at.is_some(),
        "Escape deleted nothing"
    );
    assert_eq!(
        approvals_waiting(cx),
        1,
        "a question waits until the person answers it (decision 13)"
    );
    answer(cx, "decline");
    wait_until(cx, |cx| approvals_waiting(cx) == 0);
    assert!(
        thread_record(cx, &id).archived_at.is_some(),
        "Cancel deleted nothing"
    );
}

#[gpui_kit::test]
fn the_archived_rows_end_before_the_scroll_gutter(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    archive(cx, &id);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("restore-{}", id.0)));

    let restore = bounds_of(cx, window, &format!("restore-{}", id.0));
    let column = bounds_of(cx, window, "archived-search");
    let gutter = px(crate::theme::fixed::SCROLL_GUTTER);
    assert!(
        restore.right() <= column.right() - gutter + px(0.5),
        "Restore ends at {} past the gutter's left edge {}",
        restore.right(),
        column.right() - gutter
    );
}

#[gpui_kit::test]
fn a_scrolled_archived_list_fades_the_row_it_cuts(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let mut archived = Vec::new();
    for _ in 0..20 {
        let id = run_shell(cx);
        archive(cx, &id);
        archived.push(id);
    }
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-search"));
    let newest = archived.last().expect("an archived thread");
    assert!(
        !shows(cx, window, "archived-top-fade"),
        "a list at rest cuts nothing, so it draws no fade"
    );

    wheel(cx, window, &format!("thread-{}", newest.0), -300.);
    assert!(
        shows(cx, window, "archived-top-fade"),
        "the row the viewport cuts under the note fades"
    );
    let fade = bounds_of(cx, window, "archived-top-fade");
    let list = bounds_of(cx, window, "archived-search");
    assert!(
        fade.top() > list.bottom(),
        "the fade sits under the note, over the viewport it cuts: {fade:?} under {list:?}"
    );
}

#[gpui_kit::test]
fn an_archived_row_names_its_project_and_indents_a_child(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let parent = run_shell(cx);
    let child = run_child(cx, &parent);
    archive(cx, &child);
    archive(cx, &parent);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", parent.0)));

    let caption = format!("thread-project-{}", parent.0);
    assert_eq!(label(cx, window, &caption), "Kagan project");
    let parent_x = bounds_of(cx, window, &format!("thread-{}", parent.0))
        .origin
        .x;
    let child_x = bounds_of(cx, window, &format!("thread-{}", child.0))
        .origin
        .x;
    assert_eq!(
        child_x - parent_x,
        px(crate::theme::fixed::CHILD_INDENT),
        "a child sits one indent in"
    );
}

#[gpui_kit::test]
fn restore_says_which_thread_came_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let title = thread_record(cx, &id).title;
    archive(cx, &id);
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("restore-{}", id.0)));

    click(cx, window, &format!("restore-{}", id.0));
    assert_eq!(
        label(cx, window, "toast-message"),
        format!("Restored “{title}”")
    );
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_none());
}

// C89: a long project name and a long title share a narrow row without hiding either the title or
// Restore, and the whole project name stays the caption's name.
#[gpui_kit::test]
fn a_narrow_row_keeps_its_title_and_restore_under_a_long_project(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let name = &"atlas-api-with-a-name-that-runs-past-the-row-".repeat(4);
    let folder = data.path().join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    let run = kg_domain::Run {
        link: kg_domain::Link::Terminal,
        project_id: project.id,
        program: super::terminal::shell().into(),
        title: Some("A long title that takes its own share of a narrow row".into()),
        environment: kg_domain::EnvironmentSpec::ProjectDefault,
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
    let kg_domain::OpResult::Thread(thread) = cx.foreground_executor().block_test(task).unwrap()
    else {
        panic!("thread");
    };
    cx.run_until_parked();
    archive(cx, &thread.id);
    click(cx, window, "archived");
    wait_until(cx, |cx| {
        shows(cx, window, &format!("restore-{}", thread.id.0))
    });
    cx.simulate_window_resize(window, size(px(680.), px(720.)));
    cx.run_until_parked();

    let caption = format!("thread-project-{}", thread.id.0);
    assert_eq!(
        label(cx, window, &caption),
        *name,
        "the whole project name is the caption's name"
    );
    let title = bounds_of(cx, window, &format!("thread-{}-title", thread.id.0));
    assert!(
        title.size.width.as_f32() >= crate::theme::fixed::ROW_TITLE_FLOOR - 0.5,
        "the caption took the title down to {} points",
        title.size.width.as_f32()
    );
    let restore = bounds_of(cx, window, &format!("restore-{}", thread.id.0));
    let caption_bounds = bounds_of(cx, window, &caption);
    assert!(
        caption_bounds.right() <= restore.left(),
        "the caption never runs under Restore: {caption_bounds:?} {restore:?}"
    );
    let column = bounds_of(cx, window, "archived-search");
    let gutter = px(crate::theme::fixed::SCROLL_GUTTER);
    assert!(
        restore.right() <= column.right() - gutter + px(0.5),
        "Restore stays whole: {} past the gutter's left edge {}",
        restore.right(),
        column.right() - gutter
    );
}

// An Automations delete confirms in a modal, and Cancel leaves the automation in place.
#[gpui_kit::test]
fn an_automation_delete_modal_cancels_without_removing(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let add = Op::Automation(AutomationOp::Add {
        name: "Nightly".into(),
        body: "ping".into(),
        project_id: ProjectId("prj_kagan".into()),
        program: "sh".into(),
        link: Link::Terminal,
        every: Some(60),
        daily: None,
        weekdays: None,
        cron: None,
        in_minutes: None,
        environment: EnvironmentSpec::ProjectDefault,
        options: Vec::new(),
    });
    let task = cx.update(|cx| Workspace::dispatch(add, cx));
    let OpResult::Automation(automation) = cx.foreground_executor().block_test(task).unwrap()
    else {
        panic!("the add returns the automation");
    };
    let open = Op::Automation(AutomationOp::Open { project_id: None });
    cx.update(|cx| Workspace::dispatch(open, cx)).detach();
    cx.run_until_parked();
    click(cx, window, &format!("automation-menu-{}", automation.id));
    click(cx, window, "automation-delete");
    wait_until(cx, |cx| shows(cx, window, "automation-delete-confirm"));
    assert!(!shows(cx, window, "right-sidebar"));
    click(cx, window, "automation-delete-cancel");
    cx.run_until_parked();
    assert!(shows(cx, window, &format!("automation-{}", automation.id)));
}

// A thread started in a worktree the test then blocks from removal: a file it left untracked keeps
// git from removing it. Stopped and idle, it is ready to archive.
#[cfg(unix)]
fn started_in_a_blocked_worktree(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &Entity<Kagan>,
    data: &tempfile::TempDir,
) -> ThreadId {
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "touch kept-marker\n");
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-note"));
    set_program(cx, window, kagan, shell());
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, kagan).is_some());
    let thread = shown(cx, kagan).unwrap();
    cx.dispatch_action(window, StopThread);
    wait_until(cx, |cx| {
        thread_record(cx, &thread).status == ThreadStatus::Idle
    });
    thread
}

// Waits until the thread's environment records that its removal failed.
#[cfg(unix)]
fn wait_for_removal_error(cx: &mut TestAppContext, thread: &ThreadId) {
    for _ in 0..40 {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        if environment_of(cx, thread).status == EnvironmentStatus::Error {
            return;
        }
    }
    panic!("the removal of {thread:?} never failed");
}

// An archived thread whose folder could not be removed, so its row shows the removal line.
#[cfg(unix)]
fn failed_removal(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &Entity<Kagan>,
    data: &tempfile::TempDir,
) -> ThreadId {
    let thread = started_in_a_blocked_worktree(cx, window, kagan, data);
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &thread).archived_at.is_some());
    wait_for_removal_error(cx, &thread);
    thread
}

// The failed row's Retry is a stop of the page's ring: Tab from the row's Delete reaches it, and
// Shift+Tab from it goes back to that Delete.
#[cfg(unix)]
#[gpui_kit::test]
fn tab_walks_a_failed_rows_delete_then_its_retry(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let thread = failed_removal(cx, window, &kagan, &data);
    let environment = environment_of(cx, &thread).id;
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("delete-{}", thread.0)));
    wait_until(cx, |cx| {
        focused_of(cx, window, "archived-search") == Some(true)
    });
    // Delete all, the row, Restore, then Delete.
    for _ in 0..4 {
        press_key(cx, window, "tab");
    }
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some(format!("delete-{}", thread.0).as_str()),
        "Tab from the search reaches the row's Delete"
    );
    press_key(cx, window, "tab");
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some(format!("retry-removal-{}", environment.0).as_str()),
        "Tab from the row's Delete reaches the failed row's Retry"
    );
    press_key(cx, window, "shift-tab");
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some(format!("delete-{}", thread.0).as_str()),
        "Shift+Tab from Retry goes back to the row's Delete"
    );
}

// Two threads share one failed environment, so the line shows once. When a search hides the row
// that shows it, the other row of that environment shows the line. This already holds: the line
// is worked out from the rows drawn each frame. Restore does not take a row out in this fixture.
#[cfg(unix)]
#[gpui_kit::test]
fn the_other_row_of_a_failed_environment_shows_its_line(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let first = started_in_a_blocked_worktree(cx, window, &kagan, &data);
    let environment = environment_of(cx, &first).id;
    let run = Run {
        link: Link::Terminal,
        project_id: thread_record(cx, &first).project_id,
        program: shell().into(),
        title: Some("Beta".into()),
        environment: EnvironmentSpec::Reuse {
            environment_id: environment,
        },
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
    let OpResult::Thread(second) = cx.foreground_executor().block_test(task).unwrap() else {
        panic!("thread");
    };
    cx.run_until_parked();
    let stop = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Stop {
                id: second.id.clone(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(stop).unwrap();
    wait_until(cx, |cx| {
        thread_record(cx, &second.id).status == ThreadStatus::Idle
    });
    archive(cx, &second.id);
    archive(cx, &first);
    wait_for_removal_error(cx, &first);
    click(cx, window, "archived");
    let line =
        |cx: &mut TestAppContext, id: &ThreadId| shows(cx, window, &format!("removal-{}", id.0));
    wait_until(cx, |cx| line(cx, &first) != line(cx, &second.id));
    let (on, other) = if line(cx, &first) {
        (first.clone(), second.id.clone())
    } else {
        (second.id.clone(), first.clone())
    };
    let title = thread_record(cx, &other).title;
    wait_until(cx, |cx| {
        focused_of(cx, window, "archived-search") == Some(true)
    });
    cx.simulate_input(window, &title.to_lowercase());
    cx.run_until_parked();
    wait_until(cx, |cx| line(cx, &other));
    assert!(
        !line(cx, &on),
        "the hidden row's line moved with the search"
    );
}
