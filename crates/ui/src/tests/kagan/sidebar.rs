use super::chord;
use crate::kagan::screen_read;

use gpui_kit::{AppContext as _, TestAppContext};
use kg_core::Workspace;
use kg_domain::{InteractionOption, Op, ProgramOp, ProjectId, ProjectOp, ThreadOp};

use crate::kagan::{ArchiveThread, FocusSidebar, TogglePinned, ToggleSidebar};

use super::terminal::shell;
use super::{
    click, focused_of, label, open, pending, press_key, run_shell, selected_of, show_panels, shows,
    thread_record, wait_until,
};

#[gpui_kit::test]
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

#[gpui_kit::test]
fn the_sidebar_selects_a_project_and_opens_a_thread_from_the_keyboard(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    // No agent is installed here, so the project's program is the shell, saved by name.
    for op in [
        Op::Program(ProgramOp::Save {
            name: "Shell here".into(),
            line: shell().into(),
        }),
        Op::Project(ProjectOp::SetProgram {
            id: ProjectId("prj_kagan".into()),
            program: Some(shell().into()),
        }),
    ] {
        let task = cx.update(|cx| Workspace::dispatch(op, cx));
        cx.foreground_executor().block_test(task).unwrap();
    }
    cx.run_until_parked();

    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "project-prj_kagan"), Some(true));
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| {
        let records = cx.update(|cx| Workspace::global(cx).read(cx).thread_records(cx));
        records
            .iter()
            .any(|t| t.project_id.0 == "prj_kagan" && t.id != id)
    });
    assert_eq!(selected_of(cx, window, "project-prj_kagan"), Some(false));

    crate::tests::sidebar::layout::focus_row(cx, window, &format!("thread-{}", id.0));
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), Some(id));
}

#[gpui_kit::test]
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
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(id.clone())
    );
    assert_eq!(
        cx.update(|cx| screen_read::terminal_view(kagan.read(cx))),
        view
    );
    assert!(!shows(cx, window, "start-prompt"));
    assert!(shows(cx, window, "terminal"));
}

#[gpui_kit::test]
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
#[gpui_kit::test]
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
    press_key(cx, window, "enter");
    wait_until(cx, |cx| thread_record(cx, &id).pinned);
}

// Q3-5: Shift+F10 is listed in the shortcut sheet, so the focused thread row answers it with the
// same menu its `...` opens.
#[gpui_kit::test]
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
#[gpui_kit::test]
fn tab_walks_from_archived_to_the_foots_doors(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| shows(cx, window, "archived"));
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    crate::tests::plugin::tab_to(cx, window, "archived");
    crate::tests::plugin::tab_to(cx, window, "add-project");
    crate::tests::plugin::tab_to(cx, window, "kagan-door");
    crate::tests::plugin::tab_to(cx, window, "plugins-door");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "plugins-shelf"));
    press_key(cx, window, "escape");
    assert_eq!(focused_of(cx, window, "plugins-door"), Some(true));
}

#[gpui_kit::test]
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

#[gpui_kit::test]
fn a_second_action_does_not_cancel_the_first_follow_up(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    cx.dispatch_action(window, TogglePinned);
    cx.dispatch_action(window, ToggleSidebar);
    wait_until(cx, |cx| thread_record(cx, &id).pinned);
}

#[gpui_kit::test]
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

#[gpui_kit::test]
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

#[gpui_kit::test]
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

#[gpui_kit::test]
fn the_section_key_reaches_the_panels_while_a_question_waits(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let _asking = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: id.clone(),
                title: "Ship it?".into(),
                options: vec![
                    InteractionOption {
                        id: "yes".into(),
                        label: "Yes".into(),
                        description: None,
                        role: None,
                    },
                    InteractionOption {
                        id: "no".into(),
                        label: "No".into(),
                        description: None,
                        role: None,
                    },
                ],
                describe: Vec::new(),
                other: false,
                fields: None,
            }),
            cx,
        )
    });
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

#[gpui_kit::test]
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

#[gpui_kit::test]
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

#[gpui_kit::test]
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
