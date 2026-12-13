use gpui_kit::{AnyWindowHandle, AppContext as _, TestAppContext};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, Program, ProgramOp, ProgramSource};

#[cfg(unix)]
use super::picker::fixture_programs;
use super::picker::{open_programs, start_in_plain_folder};
#[cfg(unix)]
use crate::tests::kagan::shown;
#[cfg(unix)]
use crate::tests::kagan::thread_record;
use crate::tests::kagan::{
    choice_focused, chord, click, label, open, open_change, press_key, selected_of, shows,
    value_of, wait_until,
};

fn save(cx: &mut TestAppContext, name: &str, line: &str) {
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Program(ProgramOp::Save {
                name: name.into(),
                line: line.into(),
                acp: false,
                icon: None,
            }),
            cx,
        )
    });
    cx.foreground_executor()
        .block_test(task)
        .expect("the program is saved");
}

fn saved(cx: &mut TestAppContext) -> Vec<Program> {
    let listed =
        cx.update(|cx| Workspace::dispatch(Op::Program(ProgramOp::List { project_id: None }), cx));
    let OpResult::Programs(list) = cx.foreground_executor().block_test(listed).unwrap() else {
        panic!("programs");
    };
    list.programs
        .into_iter()
        .filter(|program| program.source == ProgramSource::Saved)
        .collect()
}

fn pinned(cx: &mut TestAppContext, name: &str) -> bool {
    saved(cx)
        .iter()
        .any(|program| program.label == name && program.pinned)
}

// Deleting a saved program asks the person first, so the test answers the question.
fn approve_delete(cx: &mut TestAppContext) {
    let id = cx
        .read(|cx| {
            Workspace::global(cx)
                .read(cx)
                .approvals()
                .next()
                .map(|a| a.id.clone())
        })
        .expect("the delete is waiting for the person");
    let answer = cx.update(|cx| Workspace::answer_standalone(id, "approve".into(), cx));
    cx.foreground_executor().block_test(answer).unwrap();
    cx.run_until_parked();
}

fn row_id(name: &str) -> String {
    format!("program-saved-{name}")
}

// A saved card keeps its actions in a menu, so a test opens the card's menu first.
fn open_card_menu(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    click(cx, window, &format!("program-actions-{key}"));
    wait_until(cx, |cx| shows(cx, window, &format!("program-pin-{key}")));
}

// Puts the picker's search on `text`, so the first match is the selected row.
fn search(cx: &mut TestAppContext, window: AnyWindowHandle, text: &str) {
    open_programs(cx, window);
    click(cx, window, "program-search");
    cx.simulate_input(window, text);
    cx.run_until_parked();
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_saved_program_is_listed_by_name_and_picking_it_starts_its_line(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["aider"]);
    save(cx, "Fast aider", "aider --fast");
    start_in_plain_folder(cx, window, data.path());
    // The label also says ", selected" when the row is the selected one, so only the name is checked.
    assert!(label(cx, window, &row_id("Fast aider")).starts_with("Fast aider"));
    click(cx, window, &row_id("Fast aider"));
    assert!(
        shown(cx, &kagan).is_none(),
        "a click selects the saved card and starts nothing"
    );
    assert_eq!(
        label(cx, window, &row_id("Fast aider")),
        "Fast aider, selected"
    );
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(thread_record(cx, &started).provider, "aider --fast");
}

#[gpui_kit::test]
fn a_custom_command_saved_under_a_name_is_listed_and_the_form_closes(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    cx.simulate_input(window, "agy");
    cx.simulate_keystrokes(window, "tab");
    cx.simulate_input(window, "--yolo");
    click(cx, window, "custom-name");
    cx.simulate_input(window, "Antigravity, yolo");
    click(cx, window, "saved-program-save");
    cx.run_until_parked();
    // The machine's own agents can fill the list, so a saved program is found by its name.
    search(cx, window, "Antigravity");
    wait_until(cx, |cx| shows(cx, window, &row_id("Antigravity, yolo")));
    assert!(label(cx, window, &row_id("Antigravity, yolo")).starts_with("Antigravity, yolo"));
    assert!(!shows(cx, window, "custom-program"));
    assert_eq!(saved(cx).len(), 1);
}

// Two names that share one line get their own rows, ids and buttons.
#[gpui_kit::test]
fn two_names_sharing_a_line_each_pin_rename_and_delete_their_own_row(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    save(cx, "Alpha", "codex --shared");
    save(cx, "Zulu", "codex --shared");
    start_in_plain_folder(cx, window, data.path());
    // Both rows share a line, so the search keeps both on screen, below the agents.
    search(cx, window, "shared");
    // The selected row's label also says ", selected", so only its start is the name.
    assert!(label(cx, window, &row_id("Alpha")).starts_with("Alpha"));
    assert!(label(cx, window, &row_id("Zulu")).starts_with("Zulu"));

    open_card_menu(cx, window, "saved-Zulu");
    click(cx, window, "program-pin-saved-Zulu");
    wait_until(cx, |cx| pinned(cx, "Zulu"));
    assert!(!pinned(cx, "Alpha"), "pinning one name leaves the other");

    open_card_menu(cx, window, "saved-Alpha");
    click(cx, window, "program-rename-saved-Alpha");
    wait_until(cx, |cx| shows(cx, window, "custom-name"));
    cx.simulate_input(window, " two");
    click(cx, window, "saved-program-save");
    wait_until(cx, |cx| {
        saved(cx).iter().any(|program| program.label == "Alpha two")
    });

    open_card_menu(cx, window, "saved-Zulu");
    click(cx, window, "program-delete-saved-Zulu");
    approve_delete(cx);
    wait_until(cx, |cx| {
        saved(cx).iter().all(|program| program.label != "Zulu")
    });
    assert_eq!(saved(cx).len(), 1);
}

#[gpui_kit::test]
fn a_save_without_a_program_points_at_the_program_field(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    click(cx, window, "custom-name");
    cx.simulate_input(window, "Nothing");
    click(cx, window, "saved-program-save");
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "custom-program-note"),
        "Enter a program to start."
    );
    assert!(shows(cx, window, "custom-program"), "the form stays open");
    assert!(saved(cx).is_empty());
}

#[gpui_kit::test]
fn a_refused_save_says_why_and_the_notice_clears_when_the_name_changes(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    cx.simulate_input(window, "codex");
    click(cx, window, "saved-program-save");
    wait_until(cx, |cx| shows(cx, window, "saved-program-notice"));
    assert_eq!(
        label(cx, window, "saved-program-notice"),
        "a saved program needs a name"
    );
    click(cx, window, "custom-name");
    cx.simulate_input(window, "Named");
    wait_until(cx, |cx| !shows(cx, window, "saved-program-notice"));
    assert!(saved(cx).is_empty());
}

#[gpui_kit::test]
fn the_save_chord_saves_the_custom_command_under_its_name(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    cx.simulate_input(window, "agy");
    click(cx, window, "custom-name");
    cx.simulate_input(window, "Keyed");
    cx.simulate_keystrokes(window, &chord("SaveSavedProgram"));
    wait_until(cx, |cx| {
        saved(cx).iter().any(|program| program.label == "Keyed")
    });
}

#[gpui_kit::test]
fn the_pin_chord_pins_the_selected_saved_program_only(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    save(cx, "Zulu", "codex --zulu");
    save(cx, "Alpha", "codex --alpha");
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "Zulu");
    cx.simulate_keystrokes(window, &chord("PinSavedProgram"));
    wait_until(cx, |cx| pinned(cx, "Zulu"));
    assert!(!pinned(cx, "Alpha"));
}

#[gpui_kit::test]
fn the_pin_chord_does_nothing_on_a_program_that_is_not_saved(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    save(cx, "Zulu", "codex --zulu");
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "codex");
    cx.simulate_keystrokes(window, &chord("PinSavedProgram"));
    cx.run_until_parked();
    assert!(!pinned(cx, "Zulu"));
}

#[gpui_kit::test]
fn the_rename_chord_renames_the_selected_saved_program(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    save(cx, "Zulu", "codex --zulu");
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "Zulu");
    cx.simulate_keystrokes(window, &chord("RenameSavedProgram"));
    wait_until(cx, |cx| shows(cx, window, "custom-name"));
    cx.simulate_input(window, " two");
    cx.simulate_keystrokes(window, &chord("SaveSavedProgram"));
    wait_until(cx, |cx| {
        saved(cx).iter().any(|program| program.label == "Zulu two")
    });
}

#[gpui_kit::test]
fn the_delete_chord_deletes_the_selected_saved_program(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    save(cx, "Zulu", "codex --zulu");
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "Zulu");
    cx.simulate_keystrokes(window, &chord("DeleteSavedProgram"));
    approve_delete(cx);
    wait_until(cx, |cx| saved(cx).is_empty());
}

#[gpui_kit::test]
fn enter_in_the_rename_box_renames_once_and_leaves_no_error(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    save(cx, "Second", "codex --second");
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "second");
    open_card_menu(cx, window, "saved-Second");
    click(cx, window, "program-rename-saved-Second");
    wait_until(cx, |cx| shows(cx, window, "custom-name"));
    for _ in 0.."Second".len() {
        cx.simulate_keystrokes(window, "backspace");
    }
    cx.simulate_input(window, "Third");
    cx.simulate_keystrokes(window, "enter enter");
    wait_until(cx, |cx| {
        saved(cx).iter().any(|program| program.label == "Third")
    });
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "saved-program-notice"),
        "a rename that worked leaves no error"
    );
    assert!(!shows(cx, window, "custom-name"), "the rename box closes");
}

#[gpui_kit::test]
fn pinning_keeps_the_selected_row_in_place(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    save(cx, "Alpha", "codex --alpha");
    save(cx, "Mid", "codex --mid");
    save(cx, "Zulu", "codex --zulu");
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "codex");
    focus_grid(cx, window, &kagan);
    for _ in 0..10 {
        if label(cx, window, &row_id("Zulu")).contains("selected") {
            break;
        }
        cx.simulate_keystrokes(window, "right");
    }
    assert!(label(cx, window, &row_id("Zulu")).contains("selected"));

    open_card_menu(cx, window, "saved-Alpha");
    click(cx, window, "program-pin-saved-Alpha");
    wait_until(cx, |cx| pinned(cx, "Alpha"));
    cx.run_until_parked();
    assert!(
        label(cx, window, &row_id("Zulu")).contains("selected"),
        "the row the person picked stays selected after a pin"
    );
}

#[gpui_kit::test]
fn a_reopened_picker_starts_with_an_empty_search(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    save(cx, "Zulu", "codex --zulu");
    let project = start_in_plain_folder(cx, window, data.path());
    search(cx, window, "zulu");
    wait_until(cx, |cx| {
        value_of(cx, window, "program-search").as_deref() == Some("zulu")
    });
    click(cx, window, &format!("project-new-{}", project.0));
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    open_programs(cx, window);
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "program-search").unwrap_or_default(),
        "",
        "a search from an earlier visit is cleared"
    );
}

// The arrow keys move the grid once it has the focus; the search box keeps Left and Right.
fn focus_grid(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &gpui_kit::Entity<crate::kagan::Kagan>,
) {
    let picker = cx.update(|cx| kagan.read(cx).picker_entity());
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus_list(window, cx));
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_saved_row_shows_its_menu_only_while_it_is_selected(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    save(cx, "Alpha", "codex --alpha");
    save(cx, "Zulu", "codex --zulu");
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "codex");
    focus_grid(cx, window, &kagan);
    for _ in 0..10 {
        if label(cx, window, &row_id("Zulu")).contains("selected") {
            break;
        }
        cx.simulate_keystrokes(window, "right");
    }
    assert!(label(cx, window, &row_id("Zulu")).contains("selected"));
    assert!(
        shows(cx, window, "program-actions-saved-Zulu"),
        "the selected row shows its menu"
    );
    assert!(
        !shows(cx, window, "program-actions-saved-Alpha"),
        "a row that is not selected or under the pointer shows none"
    );
    open_card_menu(cx, window, "saved-Zulu");
    assert!(
        shows(cx, window, "program-pin-saved-Zulu"),
        "the menu holds Pin"
    );
    assert!(shows(cx, window, "program-rename-saved-Zulu"));
    assert!(shows(cx, window, "program-delete-saved-Zulu"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_saved_seals_menu_never_sits_on_its_ring(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    save(cx, "Zulu", "codex --zulu");
    fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "zulu");
    assert!(shows(cx, window, "program-actions-saved-Zulu"));
    let (seal_x, seal_y, seal_width, seal_height) = bounds(cx, window, "program-saved-Zulu");
    let (action_x, action_y, action_width, action_height) =
        bounds(cx, window, "program-actions-saved-Zulu");
    // The target is a 24-point box; the 12-point mark it centres keeps the free corner.
    assert!(
        action_width >= 24. && action_height >= 24.,
        "the menu's target is {action_width}x{action_height}, under 24 points"
    );
    let mark = 12.;
    let (mark_x, mark_y) = (
        action_x + (action_width - mark) / 2.,
        action_y + (action_height - mark) / 2.,
    );
    let (circle_x, circle_y) = (seal_x + seal_width / 2., seal_y + seal_height / 2.);
    let nearest = (
        circle_x.clamp(mark_x, mark_x + mark),
        circle_y.clamp(mark_y, mark_y + mark),
    );
    let distance = ((nearest.0 - circle_x).powi(2) + (nearest.1 - circle_y).powi(2)).sqrt();
    assert!(
        distance > seal_width / 2.,
        "the menu's mark sits {distance:.1} from the seal's centre, inside its \
         {seal_width}-point circle"
    );
}

#[cfg(unix)]
fn bounds(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> (f32, f32, f32, f32) {
    cx.update_window(window, |_, window, _| {
        let element = crate::ui_registry::find(window, &gpui_kit::ElementId::Name(id.into()))
            .unwrap_or_else(|| panic!("{id} is drawn"));
        let bounds = element.bounds;
        (
            f32::from(bounds.origin.x),
            f32::from(bounds.origin.y),
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        )
    })
    .unwrap()
}

// The selected card's menu is a Tab stop, so the keyboard reaches Pin, Rename and Delete.
#[gpui_kit::test]
fn the_keyboard_opens_a_saved_cards_menu(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    save(cx, "Zulu", "codex --zulu");
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "zulu");
    focus_grid(cx, window, &kagan);
    let button = "program-actions-saved-Zulu";
    for _ in 0..4 {
        if choice_focused(cx, window, button) == Some(true) {
            break;
        }
        press_key(cx, window, "tab");
    }
    assert_eq!(
        choice_focused(cx, window, button),
        Some(true),
        "the selected card's menu is a Tab stop"
    );
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "program-pin-saved-Zulu"));
    assert!(shows(cx, window, "program-rename-saved-Zulu"));
    assert!(shows(cx, window, "program-delete-saved-Zulu"));
    // The menu works from there: Pin is its first item.
    press_key(cx, window, "down");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| pinned(cx, "Zulu"));
}

#[gpui_kit::test]
fn a_saved_program_has_a_letter_mark_like_a_built_in_one(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    save(cx, "Alpha", "codex --alpha");
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "Alpha");
    assert!(
        shows(cx, window, "program-mark-saved-Alpha"),
        "the saved row has its letter mark"
    );
}

#[gpui_kit::test]
fn a_saved_acp_program_defaults_to_chat_and_shows_its_icon(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let icons = data.path().join("icons");
    std::fs::create_dir_all(&icons).unwrap();
    std::fs::write(icons.join("agent.svg"), "<svg></svg>").unwrap();
    let icon = dunce::canonicalize(icons.join("agent.svg")).unwrap();
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Program(ProgramOp::Save {
                name: "Agent".into(),
                line: "tool --acp".into(),
                acp: true,
                icon: Some(icon.clone()),
            }),
            cx,
        )
    });
    cx.foreground_executor()
        .block_test(task)
        .expect("the acp program is saved");
    let acp = cx.read(|cx| crate::kagan::picker::mark::is_acp_program("tool --acp", cx));
    assert!(acp, "a saved acp program answers ACP");
    let plain = cx.read(|cx| crate::kagan::picker::mark::is_acp_program("tool --plain", cx));
    assert!(!plain);
    #[cfg(unix)]
    fixture_programs(cx, data.path(), &["tool"]);
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "Agent");
    assert!(
        shows(cx, window, "program-icon-saved-Agent"),
        "the saved row draws its icon"
    );
    #[cfg(unix)]
    {
        click(cx, window, "program-saved-Agent");
        cx.run_until_parked();
        open_change(cx, window);
        wait_until(cx, |cx| shows(cx, window, "run-as-segments"));
        assert_eq!(label(cx, window, "run-as-caption"), "Run as");
        assert_eq!(selected_of(cx, window, "run-as-chat"), Some(true));
        assert_eq!(selected_of(cx, window, "run-as-terminal"), Some(false));
    }
    std::fs::remove_file(icon).unwrap();
    let pin = cx.update(|cx| {
        Workspace::dispatch(
            Op::Program(ProgramOp::Pin {
                name: "Agent".into(),
                pinned: true,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(pin).unwrap();
    cx.run_until_parked();
    let missing = cx.read(|cx| {
        kg_core::Workspace::global(cx)
            .read(cx)
            .saved_icon_for_line("tool --acp")
            .is_none()
    });
    assert!(missing, "a deleted icon falls back to the letter mark");
    wait_until(cx, |cx| shows(cx, window, "program-mark-saved-Agent"));
    assert!(
        !shows(cx, window, "program-icon-saved-Agent"),
        "a deleted icon renders the letter fallback"
    );
}

// Whether an element lies inside the picker list, top and bottom.
#[cfg(unix)]
fn inside_list(cx: &mut TestAppContext, window: AnyWindowHandle, row: &str) -> bool {
    cx.update_window(window, |_, window, _| {
        let within = crate::ui_registry::find(
            window,
            &gpui_kit::ElementId::Name("program-list".to_owned().into()),
        )
        .expect("the program list");
        let element =
            crate::ui_registry::find(window, &gpui_kit::ElementId::Name(row.to_owned().into()))
                .expect("the row");
        element.bounds.top() >= within.bounds.top()
            && element.bounds.bottom() <= within.bounds.bottom()
    })
    .unwrap()
}

// A long list scrolls. Pinning the picked row with the keyboard moves it to the top and reloads the
// list, and the row stays selected and on screen.
#[cfg(unix)]
#[gpui_kit::test]
fn pinning_the_picked_row_keeps_it_selected_and_on_screen(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    // An installed agent is the default, so a reload that picks the default would show it.
    fixture_programs(cx, data.path(), &["codex"]);
    for n in 0..12 {
        save(cx, &format!("Prog{n:02}"), &format!("codex --p{n:02}"));
    }
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, "codex");
    focus_grid(cx, window, &kagan);
    for _ in 0..40 {
        if label(cx, window, "program-option-saved-Prog10").contains("selected") {
            break;
        }
        cx.simulate_keystrokes(window, "right");
    }
    cx.run_until_parked();
    let option = "program-option-saved-Prog10";
    assert!(label(cx, window, option).contains("selected"));
    cx.simulate_keystrokes(window, &chord("PinSavedProgram"));
    wait_until(cx, |cx| pinned(cx, "Prog10"));
    cx.run_until_parked();
    assert!(label(cx, window, option).contains("selected"));
    assert!(
        inside_list(cx, window, option),
        "the picked row is still in the visible list"
    );
}
