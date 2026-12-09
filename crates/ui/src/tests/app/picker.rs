use crate::kagan::screen_read;
use std::path::Path;

use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, px, size};
use kg_domain::ProjectId;

#[cfg(unix)]
use crate::kagan::Kagan;
use crate::tests::kagan::{add_project, click, label, open, shows, wait_until};
#[cfg(unix)]
use crate::tests::kagan::{
    committed_repo, filled_with, focused_of, ringed_with, role_of, scroll_form_to_end, selected_of,
    shown, thread_record, threads_in, value_of,
};
#[cfg(unix)]
use gpui_kit::Entity;
#[cfg(unix)]
use gpui_kit::Role;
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
    wait_until(cx, |cx| shows(cx, window, "program-list"));
    project.id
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
fn a_click_on_the_selected_card_starts_nothing_and_enter_starts_it(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["aider"]);
    let project = start_in_plain_folder(cx, window, data.path());
    click(cx, window, "program-aider");
    assert!(
        shown(cx, &kagan).is_none(),
        "a click on the selected card starts nothing"
    );
    assert!(threads_in(cx, &project).is_empty());
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(thread_record(cx, &started).provider, "aider");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_double_click_on_another_card_selects_it_and_enter_starts_it(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    let project = start_in_plain_folder(cx, window, data.path());
    click(cx, window, "program-gemini");
    click(cx, window, "program-gemini");
    assert_eq!(label(cx, window, "program-gemini"), "Gemini CLI, selected");
    assert!(threads_in(cx, &project).is_empty());
    assert!(
        shown(cx, &kagan).is_none(),
        "a double click on a card selects it again and starts nothing"
    );
    cx.simulate_keystrokes(window, "enter");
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
fn a_search_keeps_only_the_matching_program_selected(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    start_in_plain_folder(cx, window, data.path());
    let picker = picker(cx, &kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus(window, cx));
    })
    .unwrap();
    cx.simulate_input(window, "gemini");
    cx.run_until_parked();
    assert_eq!(command(cx, &kagan), Ok("gemini".to_owned()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn reopening_keeps_the_search_and_its_selection(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    let project = start_in_plain_folder(cx, window, data.path());
    let picker = picker(cx, &kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus(window, cx));
    })
    .unwrap();
    cx.simulate_input(window, "gemini");
    cx.run_until_parked();
    // Reopen: the same project's start screen is shown again, and its programs are read again.
    click(cx, window, &format!("project-new-{}", project.0));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "program-list"));
    cx.run_until_parked();
    assert_eq!(command(cx, &kagan), Ok("gemini".to_owned()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn escape_closes_the_custom_command_from_its_fields_and_from_the_list(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    // From the Program field.
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "custom-program"));
    // From the Arguments field.
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    click(cx, window, "custom-arguments");
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "custom-program"));
    // From the list, where focus goes back when the custom command closes.
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    let picker = picker(cx, &kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus(window, cx));
    })
    .unwrap();
    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "custom-program"));
    assert_eq!(command(cx, &kagan), Ok("codex".to_owned()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_selected_row_is_marked_on_screen_and_in_words(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    assert_eq!(label(cx, window, "program-codex"), "Codex, selected");
    let (x, y, width, height) = bounds(cx, window, "program-codex").unwrap();
    let (color, scale) = cx
        .update_window(window, |_, window, cx| {
            use gpui_kit::component::ActiveTheme as _;
            (cx.theme().secondary, window.scale_factor())
        })
        .unwrap();
    let quads = cx
        .update_window(window, |_, window, _| window.painted_quads())
        .unwrap();
    let center = ((x + width / 2.) * scale, (y + height / 2.) * scale);
    assert!(
        quads.iter().any(|quad| {
            let bounds = quad.bounds;
            quad.background == color.into()
                && bounds.origin.x.as_f32() <= center.0
                && bounds.origin.y.as_f32() <= center.1
                && bounds.origin.x.as_f32() + bounds.size.width.as_f32() >= center.0
                && bounds.origin.y.as_f32() + bounds.size.height.as_f32() >= center.1
        }),
        "selected row has the raised fill"
    );
    let shell = bin.join("fixture-shell").display().to_string();
    assert_eq!(label(cx, window, &format!("program-name-{shell}")), "Shell");
    focus_grid(cx, window, &kagan);
    cx.simulate_keystrokes(window, "right");
    wait_until(cx, |cx| {
        label(cx, window, &format!("program-name-{shell}")) == "Shell, selected"
    });
    assert_eq!(label(cx, window, "program-codex"), "Codex");
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_search_with_no_match_says_what_to_do_and_gives_no_second_reason(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, &kagan, "zzz");
    wait_until(cx, |cx| label(cx, window, "program-empty").contains("zzz"));
    assert_eq!(
        label(cx, window, "program-empty"),
        "No program matches “zzz”. Clear the search to see them all."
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
        label(cx, window, "program-version-codex") == "1.2.3"
    });
    // A card's command is its tooltip, not a line on the card.
    let shell = bin.join("fixture-shell").display().to_string();
    assert_eq!(label(cx, window, &format!("program-name-{shell}")), "Shell");
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_start_title_stays_put_when_the_custom_command_opens(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    let (_, closed_y, _, _) = bounds(cx, window, "start-prompt").unwrap();
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    let (_, open_y, _, _) = bounds(cx, window, "start-prompt").unwrap();
    assert_close(open_y, closed_y, "the title");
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
        let (list_x, list_y, list_width, _) = bounds(cx, window, "program-list").unwrap();
        // The form is one 760-point column with 24 points of padding, so its fields are 712 wide
        // and they never stretch across a wide window.
        assert!(list_width <= 712. + 1., "list {list_width} at {width}");
        if width >= 1120. {
            assert!(
                (list_width - 712.).abs() < 1.,
                "list {list_width} at {width}"
            );
        }
        assert!(
            list_x + list_width <= width + 0.5,
            "list leaves the window at {width}"
        );
        // The column is centred in the centre panel, not hugging its left edge.
        let (center_x, _, center_width, _) = bounds(cx, window, "center").unwrap();
        assert!(
            ((list_x + list_width / 2.) - (center_x + center_width / 2.)).abs() < 0.5,
            "list centre {} vs panel centre {} at {width}",
            list_x + list_width / 2.,
            center_x + center_width / 2.
        );
        let (_, start_y, _, _) = bounds(cx, window, "start").unwrap();
        assert!(
            start_y > list_y,
            "Start sits below the program list at {width}"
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
    wait_until(cx, |cx| shows(cx, window, "program-search"));
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "custom-program"));
    assert!(shows(cx, window, "program-search"));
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
fn escape_in_the_program_list_leaves_the_screen_and_keeps_the_program(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    let picker = picker(cx, &kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus_list(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(command(cx, &kagan), Ok("codex".to_owned()));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "program-list"));
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        None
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
fn the_custom_command_button_is_named_in_both_states(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    assert_eq!(label(cx, window, "custom-command-toggle"), "Custom command");
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    assert_eq!(
        label(cx, window, "custom-command-toggle"),
        "Hide custom command"
    );
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| !shows(cx, window, "custom-program"));
    assert_eq!(label(cx, window, "custom-command-toggle"), "Custom command");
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
    click(cx, window, "start");
    wait_until(cx, |cx| shows(cx, window, "note"));
    assert!(label(cx, window, "note").contains("Could not start the thread"));
    use_program(cx, "aider");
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
fn tab_from_the_search_reaches_the_grid_where_the_arrows_move_the_cards(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    start_in_plain_folder(cx, window, data.path());
    let picker = picker(cx, &kagan);
    cx.update_window(window, |_, window, cx| {
        picker.update(cx, |picker, cx| picker.focus(window, cx));
    })
    .unwrap();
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
fn escape_closes_the_custom_command_and_enter_starts_exactly_one_thread(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["aider"]);
    let project = start_in_plain_folder(cx, window, data.path());
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "custom-program"));
    assert_eq!(label(cx, window, "program-aider"), "Aider, selected");
    assert_eq!(command(cx, &kagan), Ok("aider".to_owned()));
    cx.simulate_keystrokes(window, "enter");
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
    let (_, row, _, row_height) = bounds(cx, window, &format!("program-{last}")).unwrap();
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
    wait_until(cx, |cx| shows(cx, window, &row));
    assert_eq!(selected_of(cx, window, &row), Some(true));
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
        label(cx, window, "program-version-copilot") == "1.0.10"
    });
    assert_eq!(label(cx, window, "program-version-codex"), "0.16.0");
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
        label(cx, window, "program-version-opencode") == "2.2.5"
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_version_stays_clear_of_the_list_scrollbar(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    wait_until(cx, |cx| {
        label(cx, window, "program-version-codex") == "1.2.3"
    });
    let (version_x, _, version_w, _) = bounds(cx, window, "program-version-codex").unwrap();
    let (list_x, _, list_w, _) = bounds(cx, window, "program-list").unwrap();
    assert!(
        version_x + version_w <= list_x + list_w - 12.0,
        "the version ends {} before the list's edge; the scrollbar needs about 12",
        list_x + list_w - (version_x + version_w)
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn reopening_the_screen_closes_the_custom_command(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["codex"]);
    let project = start_in_plain_folder(cx, window, data.path());
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    click(cx, window, &format!("project-new-{}", project.0));
    wait_until(cx, |cx| shows(cx, window, "program-search"));
    assert!(!shows(cx, window, "custom-program"));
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
fn a_selected_program_below_the_cap_is_in_view_on_every_open(cx: &mut TestAppContext) {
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
    let reopen = |cx: &mut TestAppContext| {
        click(cx, window, &format!("project-new-{}", project.0));
    };
    reopen(cx);
    wait_until(cx, |cx| in_program_list(cx, window, &row));
    assert_eq!(selected_of(cx, window, &row), Some(true));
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
    wait_until(cx, |cx| in_program_list(cx, window, &row));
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
fn enter_in_the_search_starts_the_selected_program_not_the_custom_command(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let _bin = fixture_programs(cx, data.path(), &["codex", "gemini"]);
    let project = start_in_plain_folder(cx, window, data.path());
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    click(cx, window, "custom-program");
    cx.simulate_input(window, "custom-tool");
    cx.run_until_parked();

    // Back to the search: pick gemini there, and press Enter.
    click(cx, window, "program-search");
    cx.simulate_input(window, "gem");
    wait_until(cx, |cx| {
        value_of(cx, window, "program-search") == Some("gem".into())
    });
    cx.simulate_keystrokes(window, "enter");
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
        label(cx, window, "program-version-claude") == "1.2.3"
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

// The chosen card fills with `raised`, takes one `line` hairline and an ink check; keyboard focus
// draws its own 2-point ring just outside, so a person never reads the choice as the focus box.
#[cfg(unix)]
#[gpui_kit::test]
fn the_chosen_card_is_quiet_and_the_focus_ring_is_separate(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let bin = fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    let (raised, line, ring, brand) = cx.update(|cx| {
        use gpui_kit::component::ActiveTheme as _;
        (
            cx.theme().secondary,
            cx.theme().border,
            cx.theme().ring,
            crate::theme::brand_color(cx),
        )
    });
    assert_ne!(raised, line, "the chosen fill and its hairline must differ");
    // The search keeps the keyboard, so the chosen card shows no focus ring.
    search(cx, window, &kagan, "");
    assert!(
        filled_with(cx, window, "program-codex", raised),
        "the chosen card fills with the raised token"
    );
    assert!(
        ringed_with(cx, window, "program-codex", line),
        "the chosen card takes one line hairline"
    );
    assert!(
        shows(cx, window, "program-check-codex"),
        "the chosen card ends with a check"
    );
    let shell = bin.join("fixture-shell").display().to_string();
    let other = format!("program-{shell}");
    assert!(
        !filled_with(cx, window, &other, raised),
        "a card nobody chose takes no raised fill"
    );
    assert!(
        !shows(cx, window, &format!("program-check-{shell}")),
        "a card nobody chose carries no check"
    );
    let (chosen_height, other_height) = (
        bounds(cx, window, "program-codex")
            .expect("the chosen card")
            .3,
        bounds(cx, window, &other).expect("the other card").3,
    );
    assert_eq!(
        chosen_height, other_height,
        "choosing a card moves nothing on the grid"
    );
    let rest = painted_borders(cx, window, "program-codex");
    assert!(!rest.contains(&ring), "no focus ring without the keyboard");
    assert!(
        !rest.contains(&brand),
        "the choice is never drawn in the brand's ember"
    );
    assert!(
        !filled_with(cx, window, "program-codex", brand),
        "the chosen card is not filled with the action colour"
    );
    // The grid takes the keyboard, so the chosen card draws the ring as well.
    focus_grid(cx, window, &kagan);
    cx.simulate_keystrokes(window, "right");
    wait_until(cx, |cx| {
        label(cx, window, &format!("program-name-{shell}")) == "Shell, selected"
    });
    let card = format!("program-{shell}");
    assert!(
        filled_with(cx, window, &card, raised),
        "the focused chosen card keeps its quiet fill"
    );
    assert!(shows(cx, window, &format!("program-check-{shell}")));
    assert!(
        !shows(cx, window, "program-check-codex"),
        "the card left behind keeps no check"
    );
    assert!(
        !filled_with(cx, window, "program-codex", raised),
        "the card left behind keeps no raised fill"
    );
    let (x, y, width, height) = bounds(cx, window, &card).expect("the chosen card");
    let ring_bounds = (x - 2., y - 2., width + 4., height + 4.);
    assert!(
        painted_borders_at(cx, window, ring_bounds).contains(&ring),
        "the focus ring is its own frame just outside the card"
    );
}

// A grid that holds every card counts them and says nothing about cards below.
#[cfg(unix)]
#[gpui_kit::test]
fn a_short_program_list_counts_its_cards_alone(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    for name in ["Pick A", "Pick B"] {
        let saved = cx.update(|cx| {
            Workspace::dispatch(
                Op::Program(ProgramOp::Save {
                    name: name.to_owned(),
                    line: "codex".to_owned(),
                }),
                cx,
            )
        });
        cx.foreground_executor().block_test(saved).unwrap();
    }
    start_in_plain_folder(cx, window, data.path());
    search(cx, window, &kagan, "Pick");
    wait_until(cx, |cx| shows(cx, window, "program-list"));
    assert_eq!(label(cx, window, "program-count"), "2 programs");
}

// Six cards, then one ghost door: it expands the grid where it is, so nothing below is hidden
// behind a scroll the card count only hinted at.
#[cfg(unix)]
#[gpui_kit::test]
fn a_program_list_longer_than_six_cards_offers_the_rest(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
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
    wait_until(cx, |cx| shows(cx, window, "program-list"));
    let listed = programs(cx);
    assert_eq!(
        label(cx, window, "program-count"),
        format!("{} programs", listed.len())
    );
    assert!(shows(cx, window, "program-show-all"));
    assert_eq!(
        label(cx, window, "program-show-all"),
        format!("Show all {}", listed.len()),
        "the door names the whole list, not the cards behind it"
    );
    // The first six cards only: the sixth match is drawn, the seventh is not until the grid
    // expands.
    let card = |program: &kg_domain::Program| match program.source {
        kg_domain::ProgramSource::Saved => format!("program-saved-{}", program.label),
        _ => format!("program-{}", program.command),
    };
    assert!(shows(cx, window, &card(&listed[0])));
    assert!(shows(cx, window, &card(&listed[5])));
    assert!(!shows(cx, window, &card(&listed[6])));
    let (_, _, _, grid_height) = bounds(cx, window, "program-list").expect("the grid");
    assert!(
        (grid_height - 128.).abs() < 0.5,
        "two rows of 56 at a 12 gap"
    );

    click(cx, window, "program-show-all");
    wait_until(cx, |cx| !shows(cx, window, "program-show-all"));
    assert!(shows(cx, window, &card(&listed[listed.len() - 1])));
    assert_eq!(
        label(cx, window, "program-count"),
        format!("{} programs", listed.len())
    );

    // The custom command folds the grid to one row of cards, so its own fields stay in view.
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    assert!(!shows(cx, window, "program-saved-Prog03"));
}

// Under 600 points of fields the cards read two a row, so a long name still fits.
#[cfg(unix)]
#[gpui_kit::test]
fn a_narrow_column_puts_the_cards_in_two_columns(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex", "gemini"]);
    start_in_plain_folder(cx, window, data.path());
    let ids: Vec<String> = programs(cx)
        .iter()
        .take(3)
        .map(|program| format!("program-{}", program.command))
        .collect();
    let y = |cx: &mut TestAppContext, id: &str| bounds(cx, window, id).unwrap().1;
    // Three columns at the default window: the first three cards share a row.
    assert_eq!(y(cx, &ids[0]), y(cx, &ids[1]));
    assert_eq!(y(cx, &ids[0]), y(cx, &ids[2]));
    cx.simulate_window_resize(window, size(px(528.), px(720.)));
    wait_until(cx, |cx| {
        (y(cx, &ids[0]) - y(cx, &ids[1])).abs() < 0.5 && y(cx, &ids[2]) > y(cx, &ids[0])
    });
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
    wait_until(cx, |cx| shows(cx, window, "program-list"));
    assert!(shows(cx, window, "program-codex"));
    assert!(
        !shows(cx, window, "program-version-codex"),
        "no version is drawn before the probe lands, and none when it finds none"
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
fn enter_on_the_custom_command_button_opens_its_fields_and_starts_nothing(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    let project = start_in_plain_folder(cx, window, data.path());
    let before = threads_in(cx, &project).len();
    // The Title is the form's first Tab stop; Custom command follows it on the Program label row.
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.focus_start_form(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "tab");
    cx.simulate_keystrokes(window, "tab");
    assert_eq!(
        crate::tests::kagan::choice_focused(cx, window, "custom-command-toggle-button"),
        Some(true),
        "the form's second Tab stop is Custom command"
    );
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    cx.run_until_parked();
    assert_eq!(
        threads_in(cx, &project).len(),
        before,
        "Enter on the button starts no thread"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_custom_fields_sit_under_one_row_of_cards(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["aider"]);
    start_in_plain_folder(cx, window, data.path());
    let (_, _, _, tall_height) = bounds(cx, window, "program-list").expect("the grid");
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    let (_, folded_y, _, folded_height) = bounds(cx, window, "program-list").expect("the grid");
    assert!(
        folded_height < tall_height,
        "the grid folds: {folded_height} against {tall_height}"
    );
    // One row of 56 points, then the fields, without scrolling past a full grid.
    assert!(
        folded_height <= 60.,
        "the folded grid is {folded_height} high"
    );
    let (_, fields_y, _, _) = bounds(cx, window, "custom-program").expect("the program field");
    // The folded grid, its Custom command button, and then the fields.
    let gap = fields_y - (folded_y + folded_height);
    assert!(
        (0. ..=64.).contains(&gap),
        "the fields follow the folded grid: {gap}"
    );
    assert!(shows(cx, window, "custom-arguments"));
}
