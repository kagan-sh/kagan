use crate::kagan::screen_read;
use std::path::Path;

use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, px, size};
use kg_domain::ProjectId;

#[cfg(unix)]
use crate::kagan::Kagan;
use crate::tests::kagan::{add_project, click, label, open, shows, wait_until};
#[cfg(unix)]
use crate::tests::kagan::{
    committed_repo, focused_of, open_fold, ringed_with, role_of, scroll_form_to_end, selected_of,
    shown, thread_record, threads_in, value_of,
};
#[cfg(unix)]
use crate::tests::kagan::{press, release};
#[cfg(unix)]
use gpui_kit::Entity;
#[cfg(unix)]
use gpui_kit::Role;
#[cfg(unix)]
use gpui_kit::{Modifiers, point};
#[cfg(unix)]
use kg_core::Workspace;
#[cfg(unix)]
use kg_domain::ProjectOp;
#[cfg(unix)]
use kg_domain::{EnvironmentSpec, Op, OpResult, ProgramOp, Run, ThreadOp};
#[cfg(unix)]
use std::path::PathBuf;

/// Points this workspace's program discovery at fake programs named `names`, and at a fake shell,
/// in a new folder under `data`. Each fake prints its own name and its arguments, so a thread's screen shows which
/// program ran. Returns the folder.
#[cfg(unix)]
pub(crate) fn fixture_programs(cx: &mut TestAppContext, data: &Path, names: &[&str]) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = data.join("programs");
    std::fs::create_dir_all(&bin).unwrap();
    for name in names.iter().copied().chain(["fixture-shell"]) {
        let path = bin.join(name);
        let script = format!(
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"{name} 1.2.3 (fixture build)\"; else echo \"FIXTURE {name} $*\"; fi\n"
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let shell = bin.join("fixture-shell");
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(&bin, &shell);
        });
    });
    bin
}

/// Opens the start screen of a plain folder project, once the picker has its programs.
pub(crate) fn start_in_plain_folder(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    data: &Path,
) -> ProjectId {
    let folder = data.join("plain");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| {
        label(cx, window, "folder").contains("No git commit to start a worktree from")
    });
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    project.id
}

/// Opens the searchable list the seal row's opener shows, when it is closed.
pub(crate) fn open_programs(cx: &mut TestAppContext, window: AnyWindowHandle) {
    if !shows(cx, window, "program-list") {
        click(cx, window, "program-more");
        wait_until(cx, |cx| shows(cx, window, "program-list"));
    }
}

#[cfg(unix)]
fn picker(cx: &mut TestAppContext, kagan: &Entity<Kagan>) -> Entity<crate::kagan::picker::Picker> {
    cx.update(|cx| kagan.read(cx).picker_entity())
}

// Left and Right belong to the search box while it has the focus, so the grid takes it first.
#[cfg(unix)]
fn focus_grid(cx: &mut TestAppContext, window: AnyWindowHandle, kagan: &Entity<Kagan>) {
    let picker = picker(cx, kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus_list(window, cx));
    })
    .unwrap();
}

#[cfg(unix)]
fn command(cx: &mut TestAppContext, kagan: &Entity<Kagan>) -> Result<String, String> {
    let picker = picker(cx, kagan);
    cx.update(|cx| picker.read(cx).command(cx))
}

#[cfg(unix)]
fn programs(cx: &mut TestAppContext) -> Vec<kg_domain::Program> {
    let listed =
        cx.update(|cx| Workspace::dispatch(Op::Program(ProgramOp::List { project_id: None }), cx));
    let OpResult::Programs(list) = cx.foreground_executor().block_test(listed).unwrap() else {
        panic!("programs");
    };
    list.programs
}

#[cfg(unix)]
fn default_program(cx: &mut TestAppContext) -> Option<String> {
    let listed =
        cx.update(|cx| Workspace::dispatch(Op::Program(ProgramOp::List { project_id: None }), cx));
    let OpResult::Programs(list) = cx.foreground_executor().block_test(listed).unwrap() else {
        panic!("programs");
    };
    list.default
}

/// The bounds of an element, as x, y, width and height in points.
fn bounds(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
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

#[cfg(unix)]
#[gpui_kit::test]
fn the_list_names_every_installed_agent_and_the_shell(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["claude", "codex", "gemini"]);
    start_in_plain_folder(cx, window, data.path());
    let listed = programs(cx);
    let installed = |command: &str| {
        listed
            .iter()
            .find(|program| program.command == command)
            .map(kg_domain::Program::installed)
    };
    assert_eq!(installed("claude"), Some(true));
    assert_eq!(installed("codex"), Some(true));
    // A third agent on the PATH is listed. One that is missing and not always listed is not.
    assert_eq!(installed("gemini"), Some(true));
    assert_eq!(installed("opencode"), None);
    let shell = bin.join("fixture-shell").display().to_string();
    assert!(
        listed
            .iter()
            .any(|program| program.command == shell && program.installed())
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_custom_command_typed_in_its_fields_runs_as_one_program(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["gemini"]);
    let _ = start_in_plain_folder(cx, window, data.path());
    // The card can sit below the visible rows, where a click would first scroll it, so the
    // picker's own toggle opens the fields here.
    let picker = picker(cx, &kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.toggle_custom(window, cx));
    })
    .unwrap();
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    let program = bin.join("gemini").display().to_string();
    cx.simulate_input(window, &program);
    cx.simulate_keystrokes(window, "tab");
    cx.simulate_input(window, "hello");
    assert_eq!(command(cx, &kagan), Ok(format!("{program} hello")));
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(
        thread_record(cx, &started).provider,
        format!("{program} hello")
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_card_click_selects_it_and_closes_the_custom_command(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["aider"]);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    cx.simulate_input(window, "/does/not/exist");
    click(cx, window, "program-aider");
    wait_until(cx, |cx| !shows(cx, window, "custom-program"));
    assert_eq!(label(cx, window, "program-aider"), "Aider, selected");
    assert_eq!(command(cx, &kagan), Ok("aider".to_owned()));
    assert!(
        shown(cx, &kagan).is_none(),
        "one click selects the card and starts nothing"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_click_selects_a_card_and_start_starts_that_one(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    let project = start_in_plain_folder(cx, window, data.path());
    assert_eq!(selected_of(cx, window, "program-codex"), Some(true));
    click(cx, window, "program-gemini");
    assert_eq!(selected_of(cx, window, "program-gemini"), Some(true));
    assert_eq!(selected_of(cx, window, "program-codex"), Some(false));
    assert_eq!(command(cx, &kagan), Ok("gemini".to_owned()));
    assert!(
        shown(cx, &kagan).is_none(),
        "the click moves the selection and starts nothing"
    );
    assert!(threads_in(cx, &project).is_empty());
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(thread_record(cx, &started).provider, "gemini");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_click_and_enter_pick_the_seal_and_only_start_starts_it(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["aider"]);
    let project = start_in_plain_folder(cx, window, data.path());
    click(cx, window, "program-aider");
    assert!(
        shown(cx, &kagan).is_none(),
        "a click on the selected seal starts nothing"
    );
    assert!(threads_in(cx, &project).is_empty());
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        shown(cx, &kagan).is_none(),
        "Enter picks the seal and starts nothing"
    );
    assert_eq!(label(cx, window, "program-aider"), "Aider, selected");
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(thread_record(cx, &started).provider, "aider");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_double_click_on_another_seal_selects_it_and_enter_keeps_it(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    let project = start_in_plain_folder(cx, window, data.path());
    click(cx, window, "program-gemini");
    click(cx, window, "program-gemini");
    assert_eq!(label(cx, window, "program-gemini"), "Gemini CLI, selected");
    assert!(threads_in(cx, &project).is_empty());
    assert!(
        shown(cx, &kagan).is_none(),
        "a double click on a seal selects it again and starts nothing"
    );
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        shown(cx, &kagan).is_none(),
        "Enter picks the seal and starts nothing"
    );
    assert_eq!(label(cx, window, "program-gemini"), "Gemini CLI, selected");
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(thread_record(cx, &started).provider, "gemini");
}

#[cfg(unix)]
#[gpui_kit::test]
fn space_selects_the_card_and_closes_the_custom_command(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    focus_grid(cx, window, &kagan);
    cx.simulate_keystrokes(window, "space");
    wait_until(cx, |cx| !shows(cx, window, "custom-program"));
    assert_eq!(label(cx, window, "program-codex"), "Codex, selected");
    assert!(
        shown(cx, &kagan).is_none(),
        "Space selects the card and starts nothing"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_row_that_holds_every_seal_ends_in_all_programs(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    // Codex and the shell fit, so the opener says the list's name and counts nothing.
    assert_eq!(label(cx, window, "program-more"), "All programs");
    assert_eq!(
        label(cx, window, "program-more-name"),
        "All programs",
        "the name under the circle says the same word as its accessible name"
    );
    click(cx, window, "program-more");
    wait_until(cx, |cx| shows(cx, window, "program-list"));
    assert!(shows(cx, window, "program-codex"));
    click(cx, window, "program-more");
    wait_until(cx, |cx| !shows(cx, window, "program-list"));
    assert!(shows(cx, window, "program-row"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_form_with_no_agents_still_offers_the_shell(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let empty = data.path().join("empty-programs");
    std::fs::create_dir_all(&empty).unwrap();
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(&empty, &crate::tests::kagan::shell_path());
        });
    });
    let folder = data.path().join("plain");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    // The shell is always a program, so a machine with no agent still has one seal.
    let shell = format!("program-{}", crate::tests::kagan::shell_path().display());
    wait_until(cx, |cx| shows(cx, window, &shell));
    assert_eq!(label(cx, window, "program-more"), "All programs");
    open_programs(cx, window);
    assert!(shows(cx, window, "custom-command-toggle"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_search_keeps_only_the_matching_program_selected(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, &kagan, "gemini");
    assert_eq!(command(cx, &kagan), Ok("gemini".to_owned()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_closed_cards_search_is_cleared_for_the_row(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, &kagan, "gem");
    assert!(
        !shows(cx, window, "program-codex"),
        "the query filtered the row"
    );
    // Escape closes the card, and its query with it: the row shows every program again.
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "program-search"), "the card is closed");
    assert!(
        shows(cx, window, "program-codex"),
        "the row kept the filter"
    );
    assert!(shows(cx, window, "program-gemini"));
    assert_eq!(label(cx, window, "program-more"), "All programs");
    // A card opened again starts with an empty field and every program.
    open_programs(cx, window);
    assert_eq!(value_of(cx, window, "program-search"), Some(String::new()));
    assert!(shows(cx, window, "program-option-codex"));
    assert!(shows(cx, window, "program-option-gemini"));
}

// A query that leaves no row, however the temp folder is named: a fixture program's command is
// its own path, so every prefix of the typed query must be one no path can hold. A path holds no
// `#`, so no prefix of this query can match one.
#[cfg(unix)]
const NO_MATCH: &str = "#nothing-matches";

// A query that matches nothing never moves the choice: the card opened on it, so closing it
// leaves the row on the same program.
#[cfg(unix)]
#[gpui_kit::test]
fn a_closed_card_keeps_the_chosen_program_when_no_row_matched(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, &kagan, "gemini");
    // The row follows the query once the list is loaded, which a loaded machine can take a frame.
    wait_until(cx, |cx| {
        command(cx, &kagan).is_ok_and(|chosen| chosen == "gemini")
    });
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    open_programs(cx, window);
    let picker = picker(cx, &kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus(window, cx));
    })
    .unwrap();
    cx.simulate_input(window, NO_MATCH);
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert_eq!(
        command(cx, &kagan),
        Ok("gemini".to_owned()),
        "the no-match query reset the chosen program"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_closed_cards_search_does_not_filter_the_next_screen(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    let project = start_in_plain_folder(cx, window, data.path());
    search(cx, window, &kagan, "gemini");
    assert_eq!(command(cx, &kagan), Ok("gemini".to_owned()));
    // The search belongs to the card, so a new screen starts on every program and the project's
    // own program, not on the query an earlier visit typed.
    click(cx, window, &format!("project-new-{}", project.0));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    cx.run_until_parked();
    assert!(shows(cx, window, "program-codex"));
    assert!(shows(cx, window, "program-gemini"));
    assert_eq!(command(cx, &kagan), Ok("codex".to_owned()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn escape_closes_the_custom_command_from_its_fields_and_its_opener(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    // From the Program field.
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "custom-program"));
    // From the Arguments field.
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    click(cx, window, "custom-arguments");
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "custom-program"));
    // From the list's opener, which closes the fields and leaves the row.
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    click(cx, window, "program-more");
    wait_until(cx, |cx| !shows(cx, window, "custom-program"));
    assert_eq!(command(cx, &kagan), Ok("codex".to_owned()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_chosen_seal_wears_the_ember_ring_and_says_so_in_words(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    let brand = cx.update(|cx| crate::theme::brand_color(cx));
    let line = cx.update(|cx| {
        use gpui_kit::component::ActiveTheme as _;
        cx.theme().border
    });
    assert_eq!(label(cx, window, "program-codex"), "Codex, selected");
    assert!(
        ringed_with(cx, window, "program-codex", brand),
        "the chosen seal wears the ember ring"
    );
    let shell = bin.join("fixture-shell").display().to_string();
    let other = format!("program-{shell}");
    assert!(
        !ringed_with(cx, window, &other, brand),
        "a seal nobody chose wears no ember ring"
    );
    assert!(
        ringed_with(cx, window, &other, line),
        "a seal nobody chose stays quiet"
    );
    let (chosen_height, other_height) = (
        bounds(cx, window, "program-codex")
            .expect("the chosen seal")
            .3,
        bounds(cx, window, &other).expect("the other seal").3,
    );
    assert_eq!(
        chosen_height, other_height,
        "choosing a seal moves nothing in the row"
    );
    // The row takes the keyboard, so the seal under it draws its own ring as well.
    focus_grid(cx, window, &kagan);
    cx.simulate_keystrokes(window, "right");
    wait_until(cx, |cx| {
        label(cx, window, &format!("program-{shell}")) == "Shell, selected"
    });
    assert_eq!(label(cx, window, "program-codex"), "Codex");
    assert!(ringed_with(cx, window, &other, brand));
    assert!(!ringed_with(cx, window, "program-codex", brand));
    let ring = cx.update(|cx| {
        use gpui_kit::component::ActiveTheme as _;
        cx.theme().ring
    });
    let (x, y, width, height) = bounds(cx, window, &other).expect("the chosen seal");
    let ring_bounds = (x - 2., y - 2., width + 4., height + 4.);
    assert!(
        painted_borders_at(cx, window, ring_bounds).contains(&ring),
        "the focus ring is its own frame just outside the circle"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_search_with_no_match_says_what_to_do_and_gives_no_second_reason(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, &kagan, NO_MATCH);
    wait_until(cx, |cx| {
        label(cx, window, "program-empty").contains(NO_MATCH)
    });
    assert_eq!(
        label(cx, window, "program-empty"),
        format!("No program matches “{NO_MATCH}”. Clear the search to see them all.")
    );
    assert!(!shows(cx, window, "program-reason"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_known_agent_row_shows_its_version_and_a_shell_row_shows_its_command(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    wait_until(cx, |cx| {
        value_of(cx, window, "program-codex") == Some("1.2.3".to_owned())
    });
    // A command is the seal's tip, not a line on its face.
    let shell = bin.join("fixture-shell").display().to_string();
    assert_eq!(label(cx, window, &format!("program-name-{shell}")), "Shell");
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_start_title_keeps_its_spine_when_the_custom_command_opens(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    let (closed_x, _, closed_width, _) = bounds(cx, window, "start-prompt").unwrap();
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    let (open_x, _, open_width, _) = bounds(cx, window, "start-prompt").unwrap();
    // The page centres its column, so a taller form re-centres it; the heading keeps its own
    // spine and width, and the name field follows the same edge.
    assert_close(open_x, closed_x, "the heading's left edge");
    assert_close(open_width, closed_width, "the heading's width");
    let (field_x, _, field_width, _) = bounds(cx, window, "start-title").unwrap();
    assert_close(field_x, open_x, "the field's left edge");
    assert_close(field_width, open_width, "the field's width");
}

#[cfg(unix)]
#[gpui_kit::test]
fn start_sits_under_the_last_field_and_on_screen_in_a_worktree(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    // A program that does not answer ACP, so the last field is the worktree hint and the form's
    // height does not depend on what this machine has installed.
    let _bin = fixture_programs(cx, data.path(), &["aider"]);
    let (_repo, project) = committed_repo(cx, data.path());
    click(cx, window, &format!("project-new-{}", project.id.0));
    open_fold(cx, window);
    wait_until(cx, |cx| shows(cx, window, "worktree-hint"));
    // The form scrolls, and the hint is measured where a person reads it: at the end of the fields.
    scroll_form_to_end(cx, window);
    let (_, hint_y, _, hint_height) = bounds(cx, window, "worktree-hint").unwrap();
    let (_, start_y, _, start_height) = bounds(cx, window, "start").unwrap();
    // The fields' bottom padding and the footer's top padding stand between them.
    // The footer is fixed at the window's bottom, so a short form leaves space above it.
    let gap = start_y - (hint_y + hint_height);
    assert!(gap >= 0., "Start sits above the last field: gap {gap}");
    assert!(
        start_y + start_height <= 720.,
        "start ends at {}",
        start_y + start_height
    );
    assert!(shows(cx, window, "start"));
}

#[gpui_kit::test]
fn the_program_form_keeps_a_readable_width_and_reads_top_down(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    for width in [2000., 1120., 528.] {
        cx.simulate_window_resize(window, size(px(width), px(720.)));
        cx.run_until_parked();
        let (field_x, field_y, field_width, _) = bounds(cx, window, "start-title").unwrap();
        // The form is one 560-point column with 24 points of padding, so its fields are 512 wide
        // and they never stretch across a wide window.
        assert!(field_width <= 512. + 1., "field {field_width} at {width}");
        if width >= 1120. {
            assert!(
                (field_width - 512.).abs() < 1.,
                "field {field_width} at {width}"
            );
        }
        assert!(
            field_x + field_width <= width + 0.5,
            "the field leaves the window at {width}"
        );
        // The column is centred in the centre panel, not hugging its left edge.
        let (center_x, _, center_width, _) = bounds(cx, window, "center").unwrap();
        assert!(
            ((field_x + field_width / 2.) - (center_x + center_width / 2.)).abs() < 0.5,
            "field centre {} vs panel centre {} at {width}",
            field_x + field_width / 2.,
            center_x + center_width / 2.
        );
        let (_, start_y, _, _) = bounds(cx, window, "start").unwrap();
        assert!(
            start_y > field_y,
            "Start sits below the form's fields at {width}"
        );
    }
}

#[gpui_kit::test]
fn an_empty_center_offers_a_personal_thread_and_a_project(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    // While the guide shows, its next step is the one action; the two buttons return once hidden.
    click(cx, window, "setup-guide-dismiss");
    assert!(shows(cx, window, "new-personal-thread"));
    assert!(shows(cx, window, "welcome-add-project"));
    assert_eq!(label(cx, window, "welcome-title"), "");
    click(cx, window, "new-personal-thread");
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        Some(ProjectId("personal".into()))
    );
}

#[gpui_kit::test]
fn escape_leaves_the_program_picker(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    click(cx, window, "setup-guide-dismiss");
    click(cx, window, "new-personal-thread");
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    // One layer at a time: the fields take the card's place, so leaving them lands on the row,
    // and the screen follows.
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "custom-program"));
    assert!(
        !shows(cx, window, "program-search"),
        "leaving the fields redrew the card"
    );
    assert!(shows(cx, window, "start-cancel"), "the form stays");
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        None
    );
    assert!(shows(cx, window, "new-personal-thread"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn escape_from_the_title_closes_the_card_and_keeps_the_name(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    // The reported path: the card is open and the keyboard is back in the title, so Escape is the
    // form's, not the card's. The card hangs off the program row's right end, so the title's left
    // edge is the part the person can still click.
    let (title_x, title_y, _, title_height) = bounds(cx, window, "start-title").expect("the title");
    let at = point(px(title_x + 8.), px(title_y + title_height / 2.));
    press(cx, window, at, 1, Modifiers::default());
    release(cx, window, at, 1, Modifiers::default());
    cx.simulate_input(window, "A kept name");
    assert_eq!(command(cx, &kagan), Ok("codex".to_owned()));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "program-list"),
        "the first Escape closes the card"
    );
    assert!(shows(cx, window, "start-cancel"), "the form stays");
    assert_eq!(
        focused_of(cx, window, "start-title"),
        Some(true),
        "the keyboard stays where the person left it"
    );
    assert_eq!(
        value_of(cx, window, "start-title").as_deref(),
        Some("A kept name"),
        "the name typed under the card stays"
    );
    assert_eq!(command(cx, &kagan), Ok("codex".to_owned()));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        None,
        "the second Escape leaves the form"
    );
    assert_eq!(command(cx, &kagan), Ok("codex".to_owned()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_archived_program_is_not_the_default(cx: &mut TestAppContext) {
    let (_kagan, _window, data) = open(cx);
    let data = data.path().to_path_buf();
    let bin = fixture_programs(cx, &data, &["codex", "gemini"]);
    let run = Run {
        link: kg_domain::Link::Terminal,
        project_id: ProjectId("personal".into()),
        program: bin.join("gemini").display().to_string(),
        title: None,
        environment: EnvironmentSpec::Personal,
        visibility: None,
        parent_thread_id: None,
        quiet: false,
        lifecycle_owner_thread_id: None,
        options: Vec::new(),
        metadata: None,
    };
    let started = cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Run(run)), cx));
    let OpResult::Thread(thread) = cx.foreground_executor().block_test(started).unwrap() else {
        panic!("thread");
    };
    cx.run_until_parked();
    let archive = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Archive {
                id: thread.id.clone(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(archive).unwrap();
    cx.run_until_parked();
    // A program a thread ran never becomes the default: the first installed agent does.
    assert_eq!(default_program(cx), Some("codex".to_owned()));
    // A restart reopens the same data folder, and the archived program is still not the default.
    let reopened = cx.update(|cx| {
        Workspace::open(
            data.as_path().into(),
            std::env::current_exe().unwrap(),
            None,
            cx,
        )
    });
    cx.foreground_executor().block_test(reopened).unwrap();
    cx.run_until_parked();
    // The reopened workspace has no fixture PATH yet: give it the same one as before.
    let shell = bin.join("fixture-shell");
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(&bin, &shell);
        });
    });
    cx.run_until_parked();
    assert_eq!(default_program(cx), Some("codex".to_owned()));
}

#[gpui_kit::test]
fn the_custom_command_key_opens_and_closes_the_fields(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    assert!(!shows(cx, window, "custom-program"));
    cx.simulate_keystrokes(window, &crate::tests::kagan::chord("ToggleCustomCommand"));
    cx.run_until_parked();
    assert!(shows(cx, window, "custom-program"));
    cx.simulate_keystrokes(window, &crate::tests::kagan::chord("ToggleCustomCommand"));
    cx.run_until_parked();
    assert!(!shows(cx, window, "custom-program"));
}

#[gpui_kit::test]
fn an_empty_custom_command_says_why_start_is_off(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    cx.update_window(window, |_, window, cx| {
        let picker = kagan.read(cx).picker_entity();
        picker.update(cx, |picker, cx| picker.use_custom("", "", window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    // Shown once, under the field it is about and above Arguments.
    assert!(!shows(cx, window, "program-reason"));
    assert!(!shows(cx, window, "custom-arguments-note"));
    assert_eq!(
        label(cx, window, "custom-program-note"),
        "Enter a program to start."
    );
    let (_, program_y, _, program_height) = bounds(cx, window, "custom-program").unwrap();
    let (_, arguments_y, _, _) = bounds(cx, window, "custom-arguments").unwrap();
    let (_, hint_y, _, _) = bounds(cx, window, "custom-program-note").unwrap();
    assert!(
        hint_y >= program_y + program_height,
        "the hint sits under the Program field"
    );
    assert!(hint_y < arguments_y, "the hint is above Arguments");
}

#[gpui_kit::test]
fn the_custom_command_entry_opens_its_fields(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    assert_eq!(
        label(cx, window, "custom-command-toggle"),
        "Custom command…"
    );
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    // The opener ends the custom command, and the card opens again with its entry.
    click(cx, window, "program-more");
    wait_until(cx, |cx| !shows(cx, window, "custom-program"));
    open_programs(cx, window);
    assert_eq!(
        label(cx, window, "custom-command-toggle"),
        "Custom command…"
    );
}

#[gpui_kit::test]
fn the_custom_preview_says_the_argument_count_in_plain_words(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    for (arguments, preview) in [
        ("", "Runs claude"),
        ("--fast", "Runs claude with 1 argument"),
        ("--fast --x", "Runs claude with 2 arguments"),
    ] {
        cx.update_window(window, |_, window, cx| {
            let picker = kagan.read(cx).picker_entity();
            picker.update(cx, |picker, cx| {
                picker.use_custom("claude", arguments, window, cx);
            });
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(label(cx, window, "custom-arguments-note"), preview);
    }
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_command_line_in_program_shows_a_hint(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["claude"]);
    start_in_plain_folder(cx, window, data.path());
    cx.update_window(window, |_, window, cx| {
        let picker = kagan.read(cx).picker_entity();
        picker.update(cx, |picker, cx| {
            picker.use_custom("bash -c 'echo hi'", "", window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "custom-program-note"),
        "Put arguments in Arguments. Quote a program path containing spaces."
    );
    assert!(!shows(cx, window, "custom-arguments-note"));
    assert_eq!(selected_of(cx, window, "program-claude"), Some(false));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_start_that_works_clears_an_earlier_start_error(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["aider"]);
    start_in_plain_folder(cx, window, data.path());
    let use_program = |cx: &mut TestAppContext, program: &'static str| {
        cx.update_window(window, |_, window, cx| {
            let picker = kagan.read(cx).picker_entity();
            picker.update(cx, |picker, cx| picker.use_custom(program, "", window, cx));
        })
        .unwrap();
        cx.run_until_parked();
    };
    use_program(cx, "/nonexistent/kagan-missing-program");
    scroll_form_to_end(cx, window);
    click(cx, window, "start");
    wait_until(cx, |cx| shows(cx, window, "note"));
    assert!(label(cx, window, "note").contains("Could not start the thread"));
    use_program(cx, "aider");
    scroll_form_to_end(cx, window);
    click(cx, window, "start");
    wait_until(cx, |cx| !shows(cx, window, "note"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_broken_argument_is_said_under_arguments(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    cx.update_window(window, |_, window, cx| {
        let picker = kagan.read(cx).picker_entity();
        picker.update(cx, |picker, cx| {
            picker.use_custom("claude", "'open", window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!shows(cx, window, "custom-program-note"));
    assert_eq!(
        label(cx, window, "custom-arguments-note"),
        "The arguments have an unfinished quote."
    );
    let (_, arguments_y, _, arguments_height) = bounds(cx, window, "custom-arguments").unwrap();
    let (_, hint_y, _, _) = bounds(cx, window, "custom-arguments-note").unwrap();
    assert!(
        hint_y >= arguments_y + arguments_height,
        "the hint sits under the Arguments field"
    );
}

/// Seven known agents, plus the shell: a search can leave one row, or overflow the list.
#[cfg(unix)]
const ROW_NAMES: [&str; 7] = [
    "claude",
    "codex",
    "gemini",
    "opencode",
    "cursor-agent",
    "amp",
    "copilot",
];

#[cfg(unix)]
fn search(cx: &mut TestAppContext, window: AnyWindowHandle, kagan: &Entity<Kagan>, text: &str) {
    open_programs(cx, window);
    let picker = picker(cx, kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus(window, cx));
    })
    .unwrap();
    cx.simulate_input(window, text);
    cx.run_until_parked();
}

#[cfg(unix)]
fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() < 0.5,
        "{what}: {actual} is not {expected}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn tab_from_the_search_reaches_the_grid_where_the_arrows_move_the_seals(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    let picker = picker(cx, &kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus(window, cx));
    })
    .unwrap();
    // Off the search, the picker's own controls take the arrows.
    cx.simulate_keystrokes(window, "tab");
    cx.simulate_keystrokes(window, "right");
    wait_until(cx, |cx| {
        selected_of(cx, window, "program-gemini") == Some(true)
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_search_leaves_only_its_matching_cards_and_the_custom_button(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &ROW_NAMES);
    start_in_plain_folder(cx, window, data.path());
    assert!(shows(cx, window, "program-claude"));
    search(cx, window, &kagan, "codex");
    wait_until(cx, |cx| !shows(cx, window, "program-claude"));
    assert!(shows(cx, window, "program-codex"));
    assert!(shows(cx, window, "custom-command-toggle"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn escape_closes_the_custom_command_and_start_starts_exactly_one_thread(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["aider"]);
    let project = start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "custom-program"));
    assert_eq!(label(cx, window, "program-aider"), "Aider, selected");
    assert_eq!(command(cx, &kagan), Ok("aider".to_owned()));
    // Enter picks and closes the list; Start is the one door that starts.
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(!shows(cx, window, "program-list"));
    assert!(shown(cx, &kagan).is_none(), "Enter started a thread");
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    assert_eq!(threads_in(cx, &project).len(), 1);
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(thread_record(cx, &started).provider, "aider");
}

#[gpui_kit::test]
fn the_welcome_add_project_opens_the_new_projects_start_screen(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    click(cx, window, "setup-guide-dismiss");
    assert!(shows(cx, window, "welcome-add-project"));
    let folder = data.path().join("picked");
    std::fs::create_dir(&folder).unwrap();
    // The folder prompt hands its folder to this step, so the step is what the test drives.
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |_, cx| {
            crate::kagan::Kagan::add_picked_project(folder.clone(), window, cx);
        });
    })
    .unwrap();
    wait_until(cx, |cx| {
        cx.update(|cx| screen_read::start_project(kagan.read(cx)))
            .is_some()
    });
    let project = cx
        .update(|cx| screen_read::start_project(kagan.read(cx)))
        .unwrap();
    assert_eq!(label(cx, window, "start-prompt"), "New thread in picked");
    assert!(project.0.starts_with("prj_"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_second_workspace_does_not_inherit_the_first_discovery(cx: &mut TestAppContext) {
    let (_kagan, _window, data) = open(cx);
    let first = fixture_programs(cx, data.path(), &["amp"]);
    let first_shell = first.join("fixture-shell").display().to_string();
    assert!(
        programs(cx)
            .iter()
            .any(|program| program.command == first_shell)
    );
    // A second workspace, in its own folder, reads its own PATH and shell.
    let other = tempfile::tempdir().unwrap();
    let opened = cx.update(|cx| {
        Workspace::open(
            other.path().into(),
            std::env::current_exe().unwrap(),
            None,
            cx,
        )
    });
    cx.foreground_executor().block_test(opened).unwrap();
    cx.run_until_parked();
    assert!(
        !programs(cx)
            .iter()
            .any(|program| program.command == first_shell)
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_long_program_list_scrolls_to_its_last_row(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &ROW_NAMES);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    let listed = programs(cx);
    let picker = picker(cx, &kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus(window, cx));
    })
    .unwrap();
    for _ in 1..listed.len() {
        cx.simulate_keystrokes(window, "down");
        cx.run_until_parked();
    }
    let last = listed.last().expect("programs").command.clone();
    let (_, top, _, height) = bounds(cx, window, "program-list").unwrap();
    let (_, row, _, row_height) = bounds(cx, window, &format!("program-option-{last}")).unwrap();
    assert!(
        row >= top - 0.5 && row + row_height <= top + height + 0.5,
        "row {row}+{row_height} is outside the list {top}+{height}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_offscreen_default_program_is_visible_when_the_picker_opens(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &ROW_NAMES);
    let shell = bin.join("fixture-shell").display().to_string();
    let project = start_in_plain_folder(cx, window, data.path());
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Project(ProjectOp::SetProgram {
                id: project.clone(),
                program: Some(shell.clone()),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    click(cx, window, &format!("project-new-{}", project.0));
    let row = format!("program-{shell}");
    let option = format!("program-option-{shell}");
    // The remembered program keeps the row's last seal, so the choice is never hidden.
    wait_until(cx, |cx| shows(cx, window, &row));
    assert_eq!(selected_of(cx, window, &row), Some(true));
    open_programs(cx, window);
    wait_until(cx, |cx| in_program_list(cx, window, &option));
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_version_shows_its_number_without_its_build_suffix_or_full_stop(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["codex", "copilot"]);
    std::fs::write(
        bin.join("codex"),
        "#!/bin/sh\necho \"codex-cli 0.16.0-beta+build.7\"\n",
    )
    .unwrap();
    std::fs::write(
        bin.join("copilot"),
        "#!/bin/sh\necho \"GitHub Copilot 1.0.10.\"\n",
    )
    .unwrap();
    start_in_plain_folder(cx, window, data.path());
    wait_until(cx, |cx| {
        value_of(cx, window, "program-copilot") == Some("1.0.10".to_owned())
    });
    assert_eq!(
        value_of(cx, window, "program-codex"),
        Some("0.16.0".to_owned())
    );
}

#[cfg(unix)]
#[cfg(unix)]
#[gpui_kit::test]
fn a_version_written_with_a_v_shows_its_number(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["opencode"]);
    std::fs::write(
        bin.join("opencode"),
        "#!/bin/sh\necho \"opencode v2.2.5\"\n",
    )
    .unwrap();
    start_in_plain_folder(cx, window, data.path());
    wait_until(cx, |cx| {
        value_of(cx, window, "program-opencode") == Some("2.2.5".to_owned())
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn reopening_the_screen_closes_the_custom_command(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["codex"]);
    let project = start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    click(cx, window, &format!("project-new-{}", project.0));
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    assert!(!shows(cx, window, "custom-program"));
    assert!(
        !shows(cx, window, "program-search"),
        "the list opens closed"
    );
}

/// Whether the row sits fully inside the program list's visible rows.
#[cfg(unix)]
fn in_program_list(cx: &mut TestAppContext, window: AnyWindowHandle, row: &str) -> bool {
    let (Some((_, y, _, height)), Some((_, list_y, _, list_height))) =
        (bounds(cx, window, row), bounds(cx, window, "program-list"))
    else {
        return false;
    };
    y >= list_y && y + height <= list_y + list_height
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_remembered_program_past_the_row_is_in_view_on_every_open(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &ROW_NAMES);
    let shell = bin.join("fixture-shell").display().to_string();
    let project = start_in_plain_folder(cx, window, data.path());
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Project(ProjectOp::SetProgram {
                id: project.clone(),
                program: Some(shell.clone()),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    let row = format!("program-{shell}");
    let option = format!("program-option-{shell}");
    let reopen = |cx: &mut TestAppContext| {
        click(cx, window, &format!("project-new-{}", project.0));
    };
    reopen(cx);
    wait_until(cx, |cx| selected_of(cx, window, &row) == Some(true));
    open_programs(cx, window);
    wait_until(cx, |cx| in_program_list(cx, window, &option));
    // The person scrolls the list up, then leaves and comes back.
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::scroll_within(
            window,
            &ElementId::Name("program-list".into()),
            None,
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(2000.))),
            cx,
        )
        .unwrap();
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "escape");
    reopen(cx);
    wait_until(cx, |cx| selected_of(cx, window, &row) == Some(true));
    open_programs(cx, window);
    wait_until(cx, |cx| in_program_list(cx, window, &option));
}

#[cfg(unix)]
#[gpui_kit::test]
fn programs_show_while_versions_are_loading_and_keep_the_choice(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["codex", "gemini"]);
    let started = data.path().join("version-started");
    let release = data.path().join("version-release");
    std::fs::write(
        bin.join("codex"),
        format!(
            "#!/bin/sh\n/usr/bin/touch '{}'\nwhile [ ! -f '{}' ]; do /bin/sleep 0.05; done\necho codex-version\n",
            started.display(),
            release.display()
        ),
    )
    .unwrap();
    start_in_plain_folder(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "program-codex"));
    wait_until(cx, |_| started.exists());
    assert_eq!(selected_of(cx, window, "program-codex"), Some(true));
    focus_grid(cx, window, &kagan);
    cx.simulate_keystrokes(window, "right");
    wait_until(cx, |cx| {
        selected_of(cx, window, "program-gemini") == Some(true)
    });
    std::fs::write(&release, "").unwrap();
    wait_until(cx, |cx| {
        selected_of(cx, window, "program-gemini") == Some(true)
    });
    assert_eq!(selected_of(cx, window, "program-codex"), Some(false));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_selected_program_row_reports_selected_as_the_arrow_keys_move(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    let shell_row = format!("program-{}", bin.join("fixture-shell").display());
    assert_eq!(selected_of(cx, window, "program-codex"), Some(true));
    assert_eq!(selected_of(cx, window, &shell_row), Some(false));

    focus_grid(cx, window, &kagan);
    cx.simulate_keystrokes(window, "right");
    wait_until(cx, |cx| selected_of(cx, window, &shell_row) == Some(true));
    assert_eq!(selected_of(cx, window, "program-codex"), Some(false));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_program_and_arguments_fields_report_which_one_has_focus(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["gemini"]);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    let program_before = value_of(cx, window, "custom-program");

    click(cx, window, "custom-program");
    assert_eq!(focused_of(cx, window, "custom-program"), Some(true));
    assert_eq!(focused_of(cx, window, "custom-arguments"), Some(false));

    click(cx, window, "custom-arguments");
    assert_eq!(focused_of(cx, window, "custom-program"), Some(false));
    assert_eq!(focused_of(cx, window, "custom-arguments"), Some(true));
    cx.simulate_input(window, "--fast");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "custom-arguments"),
        Some("--fast".into())
    );
    assert_eq!(value_of(cx, window, "custom-program"), program_before);
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_search_box_filters_the_programs_as_you_type(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["codex", "gemini"]);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "program-search");
    assert_eq!(focused_of(cx, window, "program-search"), Some(true));

    cx.simulate_input(window, "gem");
    wait_until(cx, |cx| {
        value_of(cx, window, "program-search") == Some("gem".into())
    });
    assert!(shows(cx, window, "program-gemini"), "the match stays");
    assert!(
        !shows(cx, window, "program-codex"),
        "the rest are filtered out"
    );
    assert_eq!(selected_of(cx, window, "program-gemini"), Some(true));

    cx.simulate_keystrokes(window, "backspace backspace backspace");
    wait_until(cx, |cx| shows(cx, window, "program-codex"));
    assert_eq!(value_of(cx, window, "program-search"), Some(String::new()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn retry_lists_the_programs_once_the_shell_is_back(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["codex"]);
    // The shell is missing, so the programs cannot be listed.
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(&bin, &bin.join("no-shell"));
        });
    });
    let folder = data.path().join("plain");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| shows(cx, window, "programs-retry"));
    assert_eq!(label(cx, window, "programs-retry"), "Retry");
    assert_eq!(role_of(cx, window, "programs-retry"), Some(Role::Button));

    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(&bin, &bin.join("fixture-shell"));
        });
    });
    click(cx, window, "programs-retry");
    wait_until(cx, |cx| shows(cx, window, "program-codex"));
    assert!(
        !shows(cx, window, "programs-retry"),
        "the failure goes away"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn enter_in_the_search_picks_the_program_not_the_custom_command(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["codex", "gemini"]);
    let project = start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "program-search");
    cx.simulate_input(window, "gem");
    wait_until(cx, |cx| {
        value_of(cx, window, "program-search") == Some("gem".into())
    });
    // Enter picks the matching program, never the custom entry at the card's foot.
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        shown(cx, &kagan).is_none(),
        "Enter in the search picks and starts nothing"
    );
    assert!(
        !shows(cx, window, "program-list"),
        "the list closes on a pick"
    );
    assert_eq!(command(cx, &kagan), Ok("gemini".to_owned()));
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    assert_eq!(
        threads_in(cx, &project).len(),
        1,
        "exactly one thread starts"
    );
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(thread_record(cx, &started).provider, "gemini");
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_agent_shows_its_icon_and_an_unknown_program_keeps_its_letter(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["claude"]);
    start_in_plain_folder(cx, window, data.path());
    wait_until(cx, |cx| {
        value_of(cx, window, "program-claude") == Some("1.2.3".to_owned())
    });
    // Marks are named by the program key, which is the command for a known program.
    assert!(shows(cx, window, "program-icon-claude"));
    assert!(!shows(cx, window, "program-mark-claude"));
    let shell = bin.join("fixture-shell").display().to_string();
    assert!(shows(cx, window, &format!("program-icon-{shell}")));
    // Codex is listed as a row while it is missing, and it has its icon all the same.
    assert!(shows(cx, window, "program-icon-codex"));
}

// The border colour the window paints around the element with this id, from the quad that
// covers the element's bounds.
#[cfg(unix)]
fn painted_border(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &str,
) -> Option<gpui_kit::Hsla> {
    painted_borders(cx, window, id).first().copied()
}

// Every border colour the window paints on the quads that cover the bounds, in points.
#[cfg(unix)]
fn painted_borders_at(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    (x, y, width, height): (f32, f32, f32, f32),
) -> Vec<gpui_kit::Hsla> {
    cx.update_window(window, |_, window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                let bounds = quad.bounds;
                quad.border_widths.top.as_f32() > 0.
                    && (bounds.origin.x.as_f32() / scale - x).abs() < 1.
                    && (bounds.origin.y.as_f32() / scale - y).abs() < 1.
                    && (bounds.size.width.as_f32() / scale - width).abs() < 1.
                    && (bounds.size.height.as_f32() / scale - height).abs() < 1.
            })
            .map(|quad| quad.border_color)
            .collect()
    })
    .unwrap()
}

// Every border colour the window paints on the quads that cover the element's bounds.
#[cfg(unix)]
fn painted_borders(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &str,
) -> Vec<gpui_kit::Hsla> {
    let Some(bounds) = bounds(cx, window, id) else {
        return Vec::new();
    };
    painted_borders_at(cx, window, bounds)
}

// A row that holds every seal still ends in its opener; the seals past it are one click away.
#[cfg(unix)]
#[gpui_kit::test]
fn a_row_past_its_seals_offers_the_rest(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    for n in 0..10 {
        let saved = cx.update(|cx| {
            Workspace::dispatch(
                Op::Program(ProgramOp::Save {
                    name: format!("Prog{n:02}"),
                    line: format!("codex --p{n:02}"),
                }),
                cx,
            )
        });
        cx.foreground_executor().block_test(saved).unwrap();
    }
    start_in_plain_folder(cx, window, data.path());
    let listed = programs(cx);
    assert!(!shows(cx, window, "program-list"), "the list opens closed");
    assert!(shows(cx, window, "program-codex"));
    // The opener names the programs its row cannot hold.
    let opener = label(cx, window, "program-more");
    let hidden: usize = opener
        .trim_start_matches('+')
        .split_whitespace()
        .next()
        .expect("a count")
        .parse()
        .expect("a number");
    assert_eq!(hidden + 5, listed.len(), "{opener}");
    assert!(opener.ends_with("more programs"), "{opener}");
    // A seal past the row is not drawn until the opener is pressed.
    let key = match listed.last().expect("programs").source {
        kg_domain::ProgramSource::Saved => {
            format!("saved-{}", listed.last().expect("programs").label)
        }
        _ => listed.last().expect("programs").command.clone(),
    };
    assert!(!shows(cx, window, &format!("program-{key}")));
    click(cx, window, "program-more");
    wait_until(cx, |cx| shows(cx, window, "program-list"));
    // The card scrolls to its end, where the rest of the programs wait.
    let picker = picker(cx, &kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus_list(window, cx));
    })
    .unwrap();
    for _ in 1..listed.len() {
        cx.simulate_keystrokes(window, "down");
        cx.run_until_parked();
    }
    assert!(
        shows(cx, window, &format!("program-option-{key}")),
        "every program is in the card"
    );
    // The custom command takes the card's place, so its fields have the column.
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    assert!(
        !shows(cx, window, "program-list"),
        "the card closes for the custom fields"
    );
}

// A narrower form holds fewer seals in its row, so every name still reads.
#[cfg(unix)]
#[gpui_kit::test]
fn a_narrow_form_holds_fewer_seals_in_its_row(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &ROW_NAMES);
    start_in_plain_folder(cx, window, data.path());
    let count = |cx: &mut TestAppContext| -> usize {
        label(cx, window, "program-more")
            .trim_start_matches('+')
            .split_whitespace()
            .next()
            .and_then(|count| count.parse().ok())
            .unwrap_or_default()
    };
    let wide = count(cx);
    assert!(
        wide > 0,
        "eight programs overflow the row at the default window"
    );
    cx.simulate_window_resize(window, size(px(528.), px(720.)));
    wait_until(cx, |cx| count(cx) > wide);
}

// The card opens beside its opener, inside the column, and inside the window when the window is
// narrower than the column. It draws four whole rows of `ROW_ONE_LINE`, never shrunk to fit.
#[cfg(unix)]
#[gpui_kit::test]
fn the_program_card_stays_inside_the_column_and_the_window(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &ROW_NAMES);
    start_in_plain_folder(cx, window, data.path());
    assert_card_in_its_column(cx, window);
    cx.simulate_window_resize(window, size(px(528.), px(720.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "program-list"));
    assert_card_in_its_column(cx, window);
}

#[cfg(unix)]
fn assert_card_in_its_column(cx: &mut TestAppContext, window: AnyWindowHandle) {
    use crate::design::ROW_ONE_LINE;
    open_programs(cx, window);
    let (card_x, card_y, card_width, card_height) =
        bounds(cx, window, "program-list-card").expect("the card");
    let (column_x, _, column_width, _) = bounds(cx, window, "start-fields").expect("the column");
    let (opener_x, _, opener_width, _) = bounds(cx, window, "program-more").expect("the opener");
    let (_, name_y, _, name_height) = bounds(cx, window, "program-more-name").expect("its name");
    assert!(
        card_x >= column_x - 0.5 && card_x + card_width <= column_x + column_width + 0.5,
        "the card {card_x}..{} leaves the column {column_x}..{}",
        card_x + card_width,
        column_x + column_width
    );
    assert!(
        card_x + card_width >= opener_x + opener_width - 0.5,
        "the card is not under its opener"
    );
    assert!(
        card_y + card_height <= name_y + 0.5 || card_y >= name_y + name_height - 0.5,
        "the card covers its opener"
    );
    for control in ["start-cancel", "start"] {
        let (x, y, width, height) =
            bounds(cx, window, control).unwrap_or_else(|| panic!("{control}"));
        assert!(
            card_x + card_width <= x
                || card_x >= x + width
                || card_y + card_height <= y
                || card_y >= y + height,
            "the card covers {control}: {card_x}..{} by {card_y}..{} against {x}..{} by {y}..{}",
            card_x + card_width,
            card_y + card_height,
            x + width,
            y + height
        );
    }
    let (viewport_width, viewport_height) = cx
        .update_window(window, |_, window, _| window.viewport_size())
        .map(|size| (f32::from(size.width), f32::from(size.height)))
        .unwrap();
    assert!(
        card_x >= 0.
            && card_y >= 0.
            && card_x + card_width <= viewport_width + 0.5
            && card_y + card_height <= viewport_height + 0.5,
        "the card leaves the {viewport_width} by {viewport_height} window"
    );
    let (_, _, _, list_height) = bounds(cx, window, "program-list").expect("the list");
    assert!(
        (list_height - ROW_ONE_LINE * 4.).abs() < 0.5,
        "the list is {list_height} high, not four whole rows"
    );
    let (_, _, _, row_height) = bounds(cx, window, "program-option-claude").expect("a program row");
    assert!(
        (row_height - ROW_ONE_LINE).abs() < 0.5,
        "a row is {row_height} high, not {ROW_ONE_LINE}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn an_agent_with_no_readable_version_draws_no_version_line(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["codex"]);
    std::fs::write(
        bin.join("codex"),
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then exit 0; fi\n",
    )
    .unwrap();
    start_in_plain_folder(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "program-codex"));
    assert_eq!(
        value_of(cx, window, "program-codex"),
        None,
        "no version is read before the probe lands, and none when it finds none"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_focused_search_has_the_focus_ring_and_an_idle_field_the_line_border(
    cx: &mut TestAppContext,
) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    let (ring, line) = cx.update(|cx| {
        use gpui_kit::component::ActiveTheme as _;
        (cx.theme().ring, cx.theme().border)
    });
    search(cx, window, &kagan, "");
    assert_eq!(focused_of(cx, window, "program-search"), Some(true));
    assert_eq!(painted_border(cx, window, "program-search"), Some(ring));
    // Move the focus to the grid: the search goes back to the input border.
    let picker = picker(cx, &kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus_list(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "program-search"), Some(false));
    assert_eq!(painted_border(cx, window, "program-search"), Some(line));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_custom_fields_sit_under_the_row_of_seals(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &ROW_NAMES);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    assert!(
        !shows(cx, window, "program-list"),
        "the custom fields take the card's place"
    );
    let (_, row_y, _, row_height) = bounds(cx, window, "program-row").expect("the row");
    let (_, fields_y, _, _) = bounds(cx, window, "custom-program").expect("the program field");
    let gap = fields_y - (row_y + row_height);
    assert!(
        (0. ..=64.).contains(&gap),
        "the fields follow the seals: {gap}"
    );
    assert!(shows(cx, window, "custom-arguments"));
}
