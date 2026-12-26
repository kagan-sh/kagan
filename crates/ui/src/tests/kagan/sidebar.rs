use super::chord;
use crate::kagan::screen_read;

use gpui::{AnyWindowHandle, AppContext as _, TestAppContext};
use kg_core::Workspace;
use kg_domain::{KeymapOp, Op, ProjectId, ThreadOp};

use crate::kagan::actions::{ArchiveThread, FocusSidebar, TogglePinned, ToggleSidebar};

use super::{
    click, focused_of, hint_of, label, open, pending, press_key, run_child, run_shell, selected_of,
    show_panels, shows, thread_record, wait_until,
};

fn focus_by_tab(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> bool {
    for _ in 0..80 {
        if focused_of(cx, window, id) == Some(true) {
            return true;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    false
}

fn two_threads_focused(
    cx: &mut TestAppContext,
) -> (
    gpui::Entity<crate::kagan::Kagan>,
    gpui::AnyWindowHandle,
    tempfile::TempDir,
    kg_domain::ThreadId,
    kg_domain::ThreadId,
) {
    let (kagan, window, data) = open(cx);
    let shown = run_shell(cx);
    let leaving = run_shell(cx);
    click(cx, window, &format!("thread-{}", shown.0));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)).as_ref() == Some(&shown)
    });
    crate::tests::sidebar::layout::focus_row(cx, window, &format!("thread-{}", leaving.0));
    (kagan, window, data, shown, leaving)
}

// K1: a row that leaves with the keyboard hands it to the next row, so the window is never left
// with no owner.
#[gpui::test]
fn archiving_the_focused_row_hands_the_keyboard_to_the_next_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data, shown, leaving) = two_threads_focused(cx);
    assert_eq!(
        focused_of(cx, window, &format!("thread-{}", leaving.0)),
        Some(true)
    );

    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &leaving).archived_at.is_some());
    cx.run_until_parked();
    // The hand-off runs in the archive's completion, so read the keyboard after that.
    assert_eq!(
        focused_of(cx, window, &format!("thread-{}", shown.0)),
        Some(true),
        "the next row did not take the keyboard"
    );
}

// The same hand-off when the row's own menu leaves with the keyboard: the menu goes, and the next
// row takes it rather than leaving the window with no owner.
#[gpui::test]
fn archiving_from_a_focused_rows_menu_hands_the_keyboard_to_the_next_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data, shown, leaving) = two_threads_focused(cx);
    press_key(cx, window, "shift-f10");
    assert!(shows(cx, window, "popup-menu"), "Shift+F10 drew no menu");
    press_key(cx, window, "down");
    press_key(cx, window, "down");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| thread_record(cx, &leaving).archived_at.is_some());
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, &format!("thread-{}", shown.0)),
        Some(true),
        "the next row did not take the keyboard"
    );
}

// K11: the Hide list door joins the walk after List options, and Shift+Tab steps back.
#[gpui::test]
fn tab_walks_from_list_options_to_the_hide_list_door(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    run_shell(cx);
    crate::tests::sidebar::layout::focus_row(cx, window, "sidebar-list-options");
    press_key(cx, window, "f6");
    assert!(
        crate::tests::sidebar::layout::tab_to(cx, window, "left-sidebar-toggle"),
        "Tab never reached the Hide list door"
    );
    press_key(cx, window, "space");
    assert!(
        !shows(cx, window, "sidebar-new-thread"),
        "Space on the door did not hide the list"
    );
}

#[gpui::test]
fn the_restore_shortcut_brings_an_archived_thread_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    click(cx, window, &format!("thread-{}", id.0));

    cx.simulate_keystrokes(window, &chord("RestoreThread"));
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_none());
}

#[gpui::test]
fn the_sidebar_selects_a_project_and_opens_a_thread_from_the_keyboard(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);

    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "project-prj_kagan"), Some(true));
    // C23: Enter on a project opens its New thread form and starts nothing.
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        Some(ProjectId("prj_kagan".into()))
    );
    assert!(shows(cx, window, "start-prompt"));
    let records = cx.update(|cx| Workspace::global(cx).read(cx).thread_records(cx));
    assert!(
        records.iter().all(|thread| thread.id == id),
        "Enter started a thread"
    );
    assert_eq!(selected_of(cx, window, "project-prj_kagan"), Some(true));

    crate::tests::sidebar::layout::focus_row(cx, window, &format!("thread-{}", id.0));
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), Some(id));
}

#[gpui::test]
fn focus_sidebar_lands_on_the_open_thread_and_opens_nothing(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        cx.update(|cx| screen_read::terminal_fitted(kagan.read(cx), cx))
            .is_some()
    });
    let view = cx.update(|cx| screen_read::terminal_view(kagan.read(cx)));

    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, &format!("thread-{}", id.0)),
        Some(true)
    );
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        None
    );
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), Some(id));
    assert_eq!(
        cx.update(|cx| screen_read::terminal_view(kagan.read(cx))),
        view
    );
    assert!(!shows(cx, window, "start-prompt"));
    assert!(shows(cx, window, "terminal"));
}

#[gpui::test]
fn focus_sidebar_from_hidden_sidebar_selects_the_thread_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    wait_until(cx, |cx| {
        focused_of(cx, window, &format!("thread-{}", id.0)) == Some(true)
    });
}

// C26, checked against the code: the popup's own cursor moves with the arrows, Enter runs the
// highlighted row, and Enter with nothing highlighted runs nothing.
#[gpui::test]
fn the_thread_menu_cursor_moves_with_the_arrows(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("ThreadActions"));
    cx.run_until_parked();
    assert!(shows(cx, window, "popup-menu"));
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert!(
        shows(cx, window, "popup-menu"),
        "Enter ran a row no arrow had reached"
    );
    assert!(!thread_record(cx, &id).pinned);
    assert!(thread_record(cx, &id).archived_at.is_none());
    press_key(cx, window, "down");
    press_key(cx, window, "down");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| thread_record(cx, &id).pinned);
}

// Q3-5: Shift+F10 is listed in the shortcut sheet, so the focused thread row answers it with the
// same menu its `...` opens.
#[gpui::test]
fn shift_f10_opens_the_menu_of_the_focused_thread_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    press_key(cx, window, "shift-f10");
    cx.run_until_parked();
    assert!(shows(cx, window, "popup-menu"), "Shift+F10 drew no menu");
    cx.simulate_keystrokes(window, "down enter");
    wait_until(cx, |cx| thread_record(cx, &id).pinned);
}

// The list's last rows and then the foot's two doors are one Tab stop each.
#[gpui::test]
fn tab_walks_from_archived_to_the_foots_doors(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| shows(cx, window, "archived"));
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    crate::tests::plugin::tab_to(cx, window, "add-project");
    crate::tests::plugin::tab_to(cx, window, "archived");
    crate::tests::plugin::tab_to(cx, window, "automations-door");
    crate::tests::plugin::tab_to(cx, window, "skills-door");
    crate::tests::plugin::tab_to(cx, window, "plugins-door");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "plugins-shelf"));
    press_key(cx, window, "escape");
    assert_eq!(focused_of(cx, window, "plugins-door"), Some(true));
}

#[gpui::test]
fn enter_activates_the_list_doors_and_up_leaves_add_project(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    assert!(focus_by_tab(cx, window, "sidebar-new-thread"));
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        Some(ProjectId("prj_kagan".into())),
        "Enter on New thread did not open the form"
    );
    press_key(cx, window, "escape");
    cx.run_until_parked();

    assert!(focus_by_tab(cx, window, "sidebar-search"));
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        shows(cx, window, "command-list"),
        "Enter on Search threads opened no list"
    );
    press_key(cx, window, "escape");
    cx.run_until_parked();

    crate::tests::sidebar::layout::focus_row(cx, window, "sidebar-list-options");
    press_key(cx, window, "f6");
    assert!(
        crate::tests::sidebar::layout::tab_to(cx, window, "left-sidebar-toggle"),
        "Tab never reached the list toggle"
    );
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "sidebar-new-thread"),
        "Enter on the list toggle did not hide the list"
    );
}

#[gpui::test]
fn up_from_add_project_returns_to_the_list(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let _thread = run_shell(cx);
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    crate::tests::plugin::tab_to(cx, window, "add-project");
    assert_eq!(focused_of(cx, window, "add-project"), Some(true));
    press_key(cx, window, "up");
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, "add-project"),
        Some(false),
        "Up stayed trapped on Add project"
    );
    let on_list_row = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::snapshots(window)
                .into_iter()
                .any(|element| {
                    element.focused == Some(true)
                        && element.path.last().is_some_and(|id| match id {
                            gpui::ElementId::Name(name) => {
                                name.starts_with("project-") || name.starts_with("thread-")
                            }
                            _ => false,
                        })
                })
        })
        .unwrap();
    assert!(on_list_row, "Up from Add project reached no list row");
    press_key(cx, window, "down");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "add-project"), Some(true));
}

#[gpui::test]
fn the_panels_door_tip_follows_the_live_keymap(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    let set = |cx: &mut TestAppContext, key: &str| {
        let task = cx.update(|cx| {
            Workspace::dispatch(
                Op::Keymap(KeymapOp::Set {
                    action: "ToggleRightSidebar".into(),
                    key: key.into(),
                    reset: false,
                    replace: false,
                }),
                cx,
            )
        });
        cx.foreground_executor().block_test(task).unwrap();
        cx.run_until_parked();
    };
    set(cx, "f9");
    let hint = hint_of(cx, window, "right-sidebar-toggle").unwrap_or_default();
    assert!(hint.contains("F9"), "{hint}");
    assert!(!hint.contains("⌘⌥B"), "{hint}");
    set(cx, "f10");
    let hint = hint_of(cx, window, "right-sidebar-toggle").unwrap_or_default();
    assert!(hint.contains("F10"), "{hint}");
}

#[gpui::test]
fn space_on_the_project_selects_it_and_opens_nothing(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    run_shell(cx);
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        None
    );
    cx.simulate_keystrokes(window, "space");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        Some(kg_domain::ProjectId("prj_kagan".into()))
    );
    assert_eq!(selected_of(cx, window, "project-prj_kagan"), Some(true));
    assert!(shows(cx, window, "start-prompt"));
}

#[gpui::test]
fn a_second_action_does_not_cancel_the_first_follow_up(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    cx.dispatch_action(window, TogglePinned);
    cx.dispatch_action(window, ToggleSidebar);
    wait_until(cx, |cx| thread_record(cx, &id).pinned);
}

#[gpui::test]
fn an_archived_thread_that_stays_open_says_it_is_archived_not_an_error(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    click(cx, window, "changes-header");
    wait_until(cx, |cx| shows(cx, window, "changes-not-git"));
    let archive = cx.update(|cx| {
        Workspace::dispatch(
            kg_domain::Op::Thread(kg_domain::ThreadOp::Archive { id: id.clone() }),
            cx,
        )
    });
    cx.foreground_executor().block_test(archive).unwrap();
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    wait_until(cx, |cx| shows(cx, window, "changes-archived"));
    assert!(!shows(cx, window, "changes-error"));
}

#[gpui::test]
fn the_section_key_walks_the_sidebar_the_terminal_and_the_panels(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.run_until_parked();
    let row = format!("thread-{}", id.0);
    let terminal = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            screen_read::terminal_focused(kagan.read(cx), window, cx)
        })
        .unwrap()
    };

    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, &row), Some(true));
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert!(terminal(cx), "the second press reaches the terminal");
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "details-header"), Some(true));
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, &row), Some(true));
}

#[gpui::test]
fn hiding_the_panels_while_a_header_has_the_keyboard_gives_it_back_to_the_terminal(
    cx: &mut TestAppContext,
) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.run_until_parked();
    for _ in 0..3 {
        cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    }
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "details-header"), Some(true));
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    cx.run_until_parked();
    assert!(!cx.update(|cx| kagan.read(cx).right_open()));
    let terminal = cx
        .update_window(window, |_, window, cx| {
            screen_read::terminal_focused(kagan.read(cx), window, cx)
        })
        .unwrap();
    assert!(
        terminal,
        "hiding the panels hands the keyboard to the terminal"
    );
}

#[gpui::test]
fn the_section_key_reaches_the_panels_while_a_question_waits(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let _asking = crate::tests::kagan::ask_yes_no(cx, &id, "Ship it?");
    wait_until(cx, |cx| !pending(cx, &id).is_empty());
    let question = pending(cx, &id).into_iter().next().expect("question");
    wait_until(cx, |cx| {
        shows(cx, window, &format!("ask-card-{}", question.id.0))
    });

    // The walk lands on the sidebar first, then the terminal at the centre, then the panels.
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, &format!("thread-{}", id.0)),
        Some(true)
    );
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    let terminal = cx
        .update_window(window, |_, window, cx| {
            screen_read::terminal_focused(kagan.read(cx), window, cx)
        })
        .unwrap();
    assert!(terminal, "the centre step is the terminal");
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, "needs-you-header"),
        Some(true),
        "the panels follow the centre"
    );
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, &format!("thread-{}", id.0)),
        Some(true)
    );
}

#[gpui::test]
fn the_terminal_key_returns_to_the_program_from_the_sidebar_and_from_settings(
    cx: &mut TestAppContext,
) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("FocusTerminal"));
    cx.run_until_parked();
    let terminal = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            screen_read::terminal_focused(kagan.read(cx), window, cx)
        })
        .unwrap()
    };
    assert!(terminal(cx));

    cx.simulate_keystrokes(window, &chord("OpenSettings"));
    cx.run_until_parked();
    assert!(shows(cx, window, "settings-page"));
    cx.simulate_keystrokes(window, &chord("FocusTerminal"));
    cx.run_until_parked();
    assert!(!shows(cx, window, "settings-page"));
    assert!(terminal(cx));
}

#[gpui::test]
fn f2_renames_the_shown_thread(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "thread-title"));
    cx.simulate_keystrokes(window, &chord("RenameThread"));
    wait_until(cx, |cx| shows(cx, window, "thread-title-input"));
    assert_eq!(focused_of(cx, window, "thread-title-input"), Some(true));
    cx.simulate_input(window, "Renamed");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| thread_record(cx, &id).title == "Renamed");
}

#[gpui::test]
fn an_empty_archived_page_says_so_and_keeps_its_search_away(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("restore-{}", id.0)));
    click(cx, window, "archived-search");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "archived-search"), Some(true));
    // Restored from somewhere else, as another window or `kg thread unarchive` does.
    let restored =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Unarchive { id: id.clone() }), cx));
    cx.foreground_executor().block_test(restored).unwrap();
    wait_until(cx, |cx| shows(cx, window, "archived-empty"));
    assert_eq!(label(cx, window, "archived-empty"), "No archived threads.");
    assert!(!shows(cx, window, "archived-search"));
    assert!(!shows(cx, window, "archived-note"));
    wait_until(cx, |cx| {
        focused_of(cx, window, "archived-close") == Some(true)
    });

    // Center focus is the Close the empty page draws, not the search it hides.
    cx.dispatch_action(window, FocusSidebar);
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "archived-close"), Some(true));

    // Escape closes from the Close, as it did from the search before the list emptied.
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "archived-title"), "Escape did not close");
}

// U4: the archive dialog holds the keyboard, so the row it was opened from is remembered and the
// row that takes over gets the keyboard when the dialog closes.
#[gpui::test]
fn an_archive_confirmed_in_the_dialog_hands_the_keyboard_to_the_next_row(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let shown = run_shell(cx);
    let leaving = run_shell(cx);
    let _child = run_child(cx, &leaving);
    click(cx, window, &format!("thread-{}", shown.0));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)).as_ref() == Some(&shown)
    });
    crate::tests::sidebar::layout::focus_row(cx, window, &format!("thread-{}", leaving.0));
    assert_eq!(
        focused_of(cx, window, &format!("thread-{}", leaving.0)),
        Some(true)
    );

    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| shows(cx, window, "archive-prompt"));
    press_key(cx, window, "enter");
    wait_until(cx, |cx| thread_record(cx, &leaving).archived_at.is_some());
    wait_until(cx, |cx| {
        focused_of(cx, window, &format!("thread-{}", shown.0)) == Some(true)
    });
}
