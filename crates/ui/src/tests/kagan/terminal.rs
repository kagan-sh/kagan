use crate::kagan::screen_read;
use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    Action, AnyWindowHandle, AppContext as _, ClipboardItem, ElementId, Entity, NoAction,
    TestAppContext, px,
};
use gpui_kit::{
    InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, point,
};
use kg_core::Workspace;
use kg_domain::{
    Appearance, EnvironmentSpec, KeyPlatform, Keymap, Link, Op, OpResult, Project, Run, ThemeOp,
    ThreadId, ThreadOp,
};

use crate::kagan::{
    ActualSize, AddProject, ArchiveThread, Bigger, FocusSidebar, Kagan, NewThread, OpenSettings,
    RestoreThread, RetryBranches, RetryPrograms, Smaller, StartAgain, StopThread, ThreadActions,
    ToggleCustomCommand, TogglePinned, ToggleRightSidebar, ToggleSidebar, UseProjectFolder,
    UseWorktreeFolder, chord_for, is_chord,
};
use crate::theme::{Source, SpaceStep, ThemeState, space};

use super::{
    bounds_of, click, committed_repo, contrast, grid_text, input, open, repo_thread, run_shell,
    shows, value_of, wait_for_output, wait_for_screen,
};
#[cfg(unix)]
use super::{notice_of, thread_record, wait_until};

#[gpui_kit::test]
fn the_header_names_the_folder_a_terminal_runs_in(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    repo_thread(cx, window, data.path());
    assert_eq!(
        value_of(cx, window, "thread-place").as_deref(),
        Some("repo · project folder"),
        "the page header names where the thread runs"
    );
}

#[gpui_kit::test]
fn the_header_names_the_personal_folder(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let folder = cx.update(|cx| {
        let workspace = Workspace::global(cx);
        let workspace = workspace.read(cx);
        let thread = workspace.thread(&id).unwrap().read(cx).record().clone();
        let id = thread.environment_id.clone().unwrap();
        let environment = workspace.environment(&id).unwrap();
        let path = environment.read(cx).record().path.clone();
        path.file_name().unwrap().to_string_lossy().into_owned()
    });
    assert_eq!(
        value_of(cx, window, "thread-place").as_deref(),
        Some(format!("Kagan project · {folder}").as_str()),
        "the page header names the personal folder, not only its kind"
    );
}

fn worktree_thread(cx: &mut TestAppContext, project: &Project, branch: &str) -> ThreadId {
    let run = Run {
        link: Link::Terminal,
        project_id: project.id.clone(),
        program: shell().into(),
        title: None,
        environment: EnvironmentSpec::Worktree {
            base_branch: None,
            branch: Some(branch.into()),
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
    let started = cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Run(Box::new(run))), cx));
    let OpResult::Thread(thread) = cx.foreground_executor().block_test(started).unwrap() else {
        panic!("a worktree thread");
    };
    cx.run_until_parked();
    thread.id
}

#[gpui_kit::test]
fn a_worktree_names_its_branch_once(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_, project) = committed_repo(cx, data.path());
    let id = worktree_thread(cx, &project, "feat/check");
    click(cx, window, &format!("thread-{}", id.0));
    assert_eq!(
        value_of(cx, window, "thread-place").as_deref(),
        Some("repo · worktree feat/check"),
        "a worktree's folder is named after its branch, so the branch is said once"
    );
}

// A long place never takes the title's room: the slot keeps its 240-point cap, so the same name
// paints its whole width whether the branch is short or long.
#[gpui_kit::test]
fn a_long_place_never_clips_the_threads_title(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_, project) = committed_repo(cx, data.path());
    let short = worktree_thread(cx, &project, "feat/a");
    click(cx, window, &format!("thread-{}", short.0));
    let whole = f32::from(bounds_of(cx, window, "thread-title").size.width);
    let long = worktree_thread(
        cx,
        &project,
        &"feat/a-branch-that-runs-past-its-slot-".repeat(4),
    );
    click(cx, window, &format!("thread-{}", long.0));
    let clipped = f32::from(bounds_of(cx, window, "thread-title").size.width);
    assert!(
        (whole - clipped).abs() < 1.,
        "the place took the title from {whole} points to {clipped}"
    );
    let place = bounds_of(cx, window, "thread-place");
    assert!(
        place.size.width.as_f32() <= crate::design::fixed::HEADER_PROJECT + 1.,
        "the place paints {} points, past its {} cap",
        place.size.width.as_f32(),
        crate::design::fixed::HEADER_PROJECT
    );
}

// The place words sit in the page header, on the page's muted ink, in every built-in theme.
#[gpui_kit::test]
fn the_place_words_read_on_every_built_in_theme(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    let themes: Vec<String> = cx.update(|cx| {
        ThemeState::global(cx)
            .read(cx)
            .catalog
            .iter()
            .filter(|entry| entry.source == Source::Builtin)
            .map(|entry| entry.id.clone())
            .collect()
    });
    assert!(!themes.is_empty(), "the theme catalog holds a built-in");
    for theme in themes {
        for mode in [Appearance::Light, Appearance::Dark] {
            let set = cx.update(|cx| {
                Workspace::dispatch(
                    Op::Theme(ThemeOp::Set {
                        theme: theme.clone(),
                        mode,
                    }),
                    cx,
                )
            });
            cx.foreground_executor().block_test(set).unwrap();
            cx.run_until_parked();
            let (ink, ground) =
                cx.update(|cx| (cx.theme().muted_foreground, cx.theme().background));
            let ratio = contrast(ink, ground);
            assert!(
                ratio >= 4.5,
                "{theme} {mode:?}: the place words read {ratio:.2}:1"
            );
        }
    }
}

#[gpui_kit::test]
fn the_terminal_grid_is_inset_on_every_side(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let terminal = bounds_of(cx, window, "terminal");
    let grid = bounds_of(cx, window, "terminal-grid");
    let left = (grid.origin.x - terminal.origin.x).as_f32();
    let right =
        (terminal.origin.x + terminal.size.width - (grid.origin.x + grid.size.width)).as_f32();
    let top = (grid.origin.y - terminal.origin.y).as_f32();
    let bottom =
        (terminal.origin.y + terminal.size.height - (grid.origin.y + grid.size.height)).as_f32();
    let (sides, edges) = cx.update(|cx| (space(SpaceStep::Lg, cx), space(SpaceStep::Sm, cx)));
    assert!(
        (left - sides).abs() < 0.01 && (right - sides).abs() < 0.01,
        "the grid keeps the large step at both sides: {left} left, {right} right, {sides} wanted"
    );
    assert!(
        (top - edges).abs() < 0.01 && (bottom - edges).abs() < 0.01,
        "the grid keeps the small step above and below the text: {top} top, {bottom} bottom, {edges} wanted"
    );
}

#[gpui_kit::test]
fn the_place_words_sit_outside_the_terminal_grid(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    repo_thread(cx, window, data.path());
    assert!(
        !bounds_of(cx, window, "thread-place").intersects(&bounds_of(cx, window, "terminal-grid")),
        "the place words stay in the header, clear of every terminal cell"
    );
}

#[gpui_kit::test]
fn a_click_at_the_grids_top_right_reaches_the_terminal(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &super::chord("FocusSidebar"));
    cx.run_until_parked();
    assert!(
        !cx.update_window(window, |_, window, cx| {
            screen_read::terminal_focused(kagan.read(cx), window, cx)
        })
        .unwrap(),
        "the sidebar took the keyboard"
    );
    let grid = bounds_of(cx, window, "terminal-grid");
    let corner = point(
        grid.origin.x + grid.size.width - px(1.),
        grid.origin.y + px(1.),
    );
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click_at(window, corner, cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        cx.update_window(window, |_, window, cx| {
            screen_read::terminal_focused(kagan.read(cx), window, cx)
        })
        .unwrap(),
        "a click at the grid's top right reaches the terminal"
    );
}

#[gpui_kit::test]
fn a_program_that_ends_keeps_its_last_output_on_screen(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.update(|cx| {
        Workspace::dispatch(input(&id, &line(&split_command("ke", "yed"))), cx).detach();
    });
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("keyed"));

    cx.dispatch_action(window, StopThread);
    wait_for_screen(cx, &kagan, |cx| shows(cx, window, "ended"));
    assert!(
        shows(cx, window, "terminal"),
        "the terminal left the window"
    );
    assert!(shows(cx, window, "ended"));
    assert!(grid_text(cx, &kagan).contains("keyed"));
}

#[test]
fn a_saved_chord_that_does_not_parse_falls_back_to_the_default() {
    let mut keymap = Keymap::default();
    keymap.set(
        "NewThread".into(),
        kg_domain::KeyContext::Window,
        "ctrl-n-x".into(),
    );
    assert_eq!(
        chord_for("NewThread", &keymap, KeyPlatform::Linux),
        "ctrl-shift-n"
    );
}

#[test]
fn the_window_rebinds_its_chords() {
    let chords: [&dyn Action; 20] = [
        &Bigger,
        &Smaller,
        &ActualSize,
        &NewThread,
        &StopThread,
        &ArchiveThread,
        &TogglePinned,
        &AddProject,
        &StartAgain,
        &FocusSidebar,
        &RestoreThread,
        &ToggleSidebar,
        &ToggleRightSidebar,
        &OpenSettings,
        &UseProjectFolder,
        &UseWorktreeFolder,
        &RetryBranches,
        &RetryPrograms,
        &ToggleCustomCommand,
        &ThreadActions,
    ];
    for chord in chords {
        assert!(is_chord(chord));
    }
    assert!(!is_chord(&NoAction));
}

#[gpui_kit::test]
fn a_running_program_has_no_not_running_note(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    assert!(!shows(cx, window, "ended"));
}

#[gpui_kit::test]
fn choosing_a_thread_shows_its_terminal(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(id.clone())
    );

    cx.update(|cx| {
        Workspace::dispatch(input(&id, &line(&split_command("shown", "-out"))), cx).detach();
    });
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("shown-out"));
}

#[gpui_kit::test]
fn a_key_reaches_the_program(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    // The echo shows the split command, so "keyed" can only appear once Enter runs it.
    cx.simulate_input(window, &split_command("ke", "yed"));
    wait_for_screen(cx, &kagan, |cx| {
        grid_text(cx, &kagan).contains(&split_command("ke", "yed"))
    });
    assert!(!grid_text(cx, &kagan).contains("keyed"));
    cx.simulate_keystrokes(window, "enter");
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("keyed"));
}

#[gpui_kit::test]
fn paste_sends_the_clipboard_to_the_program(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));

    cx.write_to_clipboard(ClipboardItem::new_string("pasted-words".into()));
    cx.dispatch_action(window, crate::terminal::Paste);
    wait_for_screen(cx, &kagan, |cx| {
        grid_text(cx, &kagan).contains("pasted-words")
    });
}

#[gpui_kit::test]
fn shift_page_up_scrolls_back_and_the_program_gets_no_keys(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let rows = if cfg!(windows) {
        "for /l %i in (1,1,200) do @echo row%i"
    } else {
        "for i in $(seq 1 200); do echo row$i; done"
    };
    cx.simulate_input(window, &line(rows));
    wait_for_output(cx, &kagan, |cx| grid_text(cx, &kagan).contains("row200"));

    cx.simulate_keystrokes(window, "shift-pageup");
    wait_for_screen(cx, &kagan, |cx| !grid_text(cx, &kagan).contains("row200"));
    assert!(!grid_text(cx, &kagan).contains("5;2~"));
}

#[gpui_kit::test]
fn the_copy_key_copies_the_selected_word(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, &split_command("pick", "ed"));
    cx.simulate_keystrokes(window, "enter");
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("picked"));

    let grid = cx
        .update(|cx| screen_read::terminal_grid(kagan.read(cx), cx))
        .unwrap();
    let (row, line) = grid
        .lines
        .iter()
        .enumerate()
        .find(|(_, line)| {
            line.iter()
                .map(|cell| cell.c)
                .collect::<String>()
                .contains("picked")
        })
        .unwrap();
    let text: String = line.iter().map(|cell| cell.c).collect();
    let column = text.find("picked").unwrap() + 1;
    let select = ThreadOp::Select {
        id: id.clone(),
        mode: kg_domain::SelectMode::Word,
        column: u16::try_from(column).unwrap(),
        row: u16::try_from(row).unwrap(),
        right: false,
        terminal: None,
    };
    cx.update(|cx| Workspace::dispatch(Op::Thread(select), cx))
        .detach();
    cx.run_until_parked();

    let copy = if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-shift-c"
    };
    cx.simulate_keystrokes(window, copy);
    wait_for_screen(cx, &kagan, |cx| {
        cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text())
            .is_some_and(|text| text == "picked")
    });
}

#[gpui_kit::test]
fn a_double_click_selects_a_word_that_copies(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, &split_command("pick", "ed"));
    cx.simulate_keystrokes(window, "enter");
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("picked"));

    let (row, _) = shown_row(cx, &kagan, "picked");
    let at = cell_point(cx, window, &kagan, row, 2);
    press(cx, window, at, 1, Modifiers::default());
    release(cx, window, at, 1, Modifiers::default());
    press(cx, window, at, 2, Modifiers::default());
    release(cx, window, at, 2, Modifiers::default());

    let copy = if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-shift-c"
    };
    cx.simulate_keystrokes(window, copy);
    wait_for_screen(cx, &kagan, |cx| {
        cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text())
            .is_some_and(|text| text == "picked")
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_program_that_asks_for_mouse_gets_the_click_and_shift_selects_instead(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, "printf '\\033[?1000h\\033[?1006h'");
    cx.simulate_keystrokes(window, "enter");
    wait_for_output(cx, &kagan, |cx| {
        cx.update(|cx| screen_read::terminal_grid(kagan.read(cx), cx))
            .is_some_and(|grid| grid.mouse.is_some())
    });

    // The program asked for the mouse, so a plain click goes to it and selects nothing.
    let plain = cell_point(cx, window, &kagan, 6, 10);
    press(cx, window, plain, 1, Modifiers::default());
    release(cx, window, plain, 1, Modifiers::default());
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    assert!(selection(cx, &kagan).is_empty());

    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let shifted = cell_point(cx, window, &kagan, 6, 20);
    press(cx, window, shifted, 1, shift);
    let dragged = cell_point(cx, window, &kagan, 6, 24);
    drag_to(cx, window, dragged);
    wait_for_screen(cx, &kagan, |cx| !selection(cx, &kagan).is_empty());
    release(cx, window, dragged, 1, shift);
    wait_for_screen(cx, &kagan, |cx| selection(cx, &kagan).is_empty());
}

#[gpui_kit::test]
fn a_press_in_the_left_half_and_a_drag_into_the_right_half_selects_the_character(
    cx: &mut TestAppContext,
) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, &split_command("pick", "ed"));
    cx.simulate_keystrokes(window, "enter");
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("picked"));

    // The character at column 2 of "picked" is "c".
    let (row, _) = shown_row(cx, &kagan, "picked");
    let left = cell_point_at(cx, window, &kagan, row, 2, 0.2);
    press(cx, window, left, 1, Modifiers::default());
    let right = cell_point_at(cx, window, &kagan, row, 2, 0.8);
    drag_to(cx, window, right);
    wait_for_screen(cx, &kagan, |cx| !selection(cx, &kagan).is_empty());
    assert_eq!(selection(cx, &kagan), vec![(row, 2..3)]);
    release(cx, window, right, 1, Modifiers::default());
    wait_for_screen(cx, &kagan, |cx| selection(cx, &kagan).is_empty());
    assert_eq!(
        cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text()),
        Some("c".to_owned()),
        "the release copied the character and took the highlight"
    );
}

#[gpui_kit::test]
fn the_release_is_where_a_selection_ends(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, &split_command("pick", "ed"));
    cx.simulate_keystrokes(window, "enter");
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("picked"));

    let (row, _) = shown_row(cx, &kagan, "picked");
    let start = cell_point_at(cx, window, &kagan, row, 0, 0.3);
    press(cx, window, start, 1, Modifiers::default());
    let middle = cell_point(cx, window, &kagan, row, 2);
    drag_to(cx, window, middle);
    // The last move is to column 2; the release is in the right half of column 4, so the
    // selection ends with that character.
    let end = cell_point_at(cx, window, &kagan, row, 4, 0.8);
    release(cx, window, end, 1, Modifiers::default());
    wait_for_screen(cx, &kagan, |cx| {
        cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text())
            .as_deref()
            == Some("picke")
    });
    wait_for_screen(cx, &kagan, |cx| selection(cx, &kagan).is_empty());
}

#[gpui_kit::test]
fn a_release_outside_the_terminal_ends_the_selection(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, &split_command("one two", " three"));
    cx.simulate_keystrokes(window, "enter");
    wait_for_screen(cx, &kagan, |cx| {
        grid_text(cx, &kagan).contains("one two three")
    });

    let (row, _) = shown_row(cx, &kagan, "one two three");
    let start = cell_point(cx, window, &kagan, row, 0);
    press(cx, window, start, 1, Modifiers::default());
    let end = cell_point(cx, window, &kagan, row, 4);
    drag_to(cx, window, end);
    wait_for_screen(cx, &kagan, |cx| !selection(cx, &kagan).is_empty());
    let before = selection(cx, &kagan);

    // The release is lost, so the pointer comes back with no button down.
    hover_to(cx, window, point(px(2.), px(2.)));
    let back = cell_point(cx, window, &kagan, row, 10);
    hover_to(cx, window, back);
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    assert_eq!(selection(cx, &kagan), before);
}

pub(in crate::tests) fn selection(
    cx: &mut TestAppContext,
    kagan: &Entity<Kagan>,
) -> Vec<(usize, std::ops::Range<usize>)> {
    cx.update(|cx| screen_read::terminal_grid(kagan.read(cx), cx))
        .map_or_else(Vec::new, |grid| grid.selection)
}

/// The row and column of the first line that is exactly `text`, on the shown terminal.
pub(in crate::tests) fn shown_row(
    cx: &mut TestAppContext,
    kagan: &Entity<Kagan>,
    text: &str,
) -> (usize, usize) {
    let grid = cx
        .update(|cx| screen_read::terminal_grid(kagan.read(cx), cx))
        .expect("a grid");
    grid.lines
        .iter()
        .enumerate()
        .find_map(|(row, line)| {
            let line: String = line.iter().map(|cell| cell.c).collect();
            line.trim_end().find(text).map(|column| (row, column))
        })
        .expect("the line on screen")
}

/// The pixel at the middle of a cell of the shown terminal, from its bounds and its grid's size.
pub(in crate::tests) fn cell_point(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &Entity<Kagan>,
    row: usize,
    column: usize,
) -> Point<Pixels> {
    cell_point_at(cx, window, kagan, row, column, 0.5)
}

/// A pixel across a cell, `across` of the way from its left edge to its right edge.
pub(in crate::tests) fn cell_point_at(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &Entity<Kagan>,
    row: usize,
    column: usize,
    across: f32,
) -> Point<Pixels> {
    let grid = cx
        .update(|cx| screen_read::terminal_grid(kagan.read(cx), cx))
        .expect("a grid");
    let rows = f32::from(u16::try_from(grid.lines.len()).unwrap());
    let cols = f32::from(u16::try_from(grid.lines.first().map_or(1, Vec::len)).unwrap());
    let row = f32::from(u16::try_from(row).unwrap());
    let column = f32::from(u16::try_from(column).unwrap());
    let bounds = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name("terminal-grid".into()))
                .expect("the terminal grid")
                .bounds
        })
        .unwrap();
    point(
        bounds.origin.x + bounds.size.width * ((column + across) / cols),
        bounds.origin.y + bounds.size.height * ((row + 0.5) / rows),
    )
}

pub(in crate::tests) fn send(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    event: gpui_kit::PlatformInput,
) {
    cx.update_window(window, |_, window, cx| window.dispatch_event(event, cx))
        .unwrap();
    cx.run_until_parked();
}

pub(in crate::tests) fn press(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: Point<Pixels>,
    clicks: usize,
    modifiers: Modifiers,
) {
    let event = MouseDownEvent {
        button: MouseButton::Left,
        position: at,
        modifiers,
        click_count: clicks,
        first_mouse: false,
    };
    send(cx, window, event.to_platform_input());
}

pub(in crate::tests) fn release(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: Point<Pixels>,
    clicks: usize,
    modifiers: Modifiers,
) {
    let event = MouseUpEvent {
        button: MouseButton::Left,
        position: at,
        modifiers,
        click_count: clicks,
    };
    send(cx, window, event.to_platform_input());
}

pub(in crate::tests) fn drag_to(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: Point<Pixels>,
) {
    let event = MouseMoveEvent {
        position: at,
        pressed_button: Some(MouseButton::Left),
        modifiers: Modifiers::default(),
    };
    send(cx, window, event.to_platform_input());
}

pub(in crate::tests) fn hover_to(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    at: Point<Pixels>,
) {
    let event = MouseMoveEvent {
        position: at,
        pressed_button: None,
        modifiers: Modifiers::default(),
    };
    send(cx, window, event.to_platform_input());
}

/// The program every test thread runs: a shell on each platform.
pub(in crate::tests) fn shell() -> &'static str {
    if cfg!(windows) { "cmd.exe" } else { "/bin/sh" }
}

/// The shell as a file, which a configured program environment needs: `cmd.exe` alone is a name on
/// `PATH`, not a path.
pub(in crate::tests) fn shell_path() -> std::path::PathBuf {
    std::env::var_os("COMSPEC").map_or_else(
        || std::path::PathBuf::from(shell()),
        std::path::PathBuf::from,
    )
}

/// One line as typed into that shell.
pub(in crate::tests) fn line(command: &str) -> String {
    if cfg!(windows) {
        format!("{command}\r\n")
    } else {
        format!("{command}\n")
    }
}

/// An echo command as typed. Its output is `left` + `right`, but the typed text is not, so
/// output can be told from the echo of the command.
pub(in crate::tests) fn split_command(left: &str, right: &str) -> String {
    if cfg!(windows) {
        format!("echo {left}^{right}")
    } else {
        format!("echo {left}''{right}")
    }
}

#[gpui_kit::test]
fn copy_on_select_copies_a_drag_only_while_the_switch_is_on(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, &split_command("pick", "ed"));
    cx.simulate_keystrokes(window, "enter");
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("picked"));
    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));

    let drag = |cx: &mut TestAppContext| {
        let (row, _) = shown_row(cx, &kagan, "picked");
        let start = cell_point_at(cx, window, &kagan, row, 0, 0.3);
        press(cx, window, start, 1, Modifiers::default());
        let middle = cell_point(cx, window, &kagan, row, 2);
        drag_to(cx, window, middle);
        let end = cell_point_at(cx, window, &kagan, row, 4, 0.8);
        release(cx, window, end, 1, Modifiers::default());
    };
    let clipboard = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text())
    };

    drag(cx);
    wait_for_screen(cx, &kagan, |cx| clipboard(cx).as_deref() == Some("picke"));
    assert_eq!(
        value_of(cx, window, "toast-message").as_deref(),
        Some("Copied"),
        "a release that copied says so"
    );
    wait_for_screen(cx, &kagan, |cx| selection(cx, &kagan).is_empty());

    // The first word has had its moment, so the quiet drag below is quiet on its own.
    cx.executor().advance_clock(Duration::from_secs(6));
    cx.run_until_parked();

    let off = Op::Preference(kg_domain::PreferenceOp::Set {
        key: kg_domain::prefs::TERMINAL_COPY_ON_SELECT.into(),
        value: serde_json::json!(false),
    });
    let task = cx.update(|cx| kg_core::Workspace::dispatch(off, cx));
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));
    drag(cx);
    wait_for_screen(cx, &kagan, |cx| selection(cx, &kagan).len() == 1);
    cx.run_until_parked();
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("before"),
        "the switch is off"
    );
    assert!(
        !shows(cx, window, "toast"),
        "the switch is off, so there is nothing to say"
    );

    let on = Op::Preference(kg_domain::PreferenceOp::Set {
        key: kg_domain::prefs::TERMINAL_COPY_ON_SELECT.into(),
        value: serde_json::json!(true),
    });
    let task = cx.update(|cx| kg_core::Workspace::dispatch(on, cx));
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    drag(cx);
    wait_for_screen(cx, &kagan, |cx| clipboard(cx).as_deref() == Some("picke"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn copy_on_select_skips_a_reported_release_and_copies_a_shift_drag(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, &split_command("pick", "ed"));
    cx.simulate_keystrokes(window, "enter");
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("picked"));
    cx.simulate_input(window, "printf '\\033[?1000h\\033[?1006h'");
    cx.simulate_keystrokes(window, "enter");
    wait_for_output(cx, &kagan, |cx| {
        cx.update(|cx| screen_read::terminal_grid(kagan.read(cx), cx))
            .is_some_and(|grid| grid.mouse.is_some())
    });
    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));

    let drag = |cx: &mut TestAppContext, modifiers: Modifiers| {
        let (row, _) = shown_row(cx, &kagan, "picked");
        let start = cell_point_at(cx, window, &kagan, row, 0, 0.3);
        press(cx, window, start, 1, modifiers);
        let middle = cell_point(cx, window, &kagan, row, 2);
        drag_to(cx, window, middle);
        let end = cell_point_at(cx, window, &kagan, row, 4, 0.8);
        release(cx, window, end, 1, modifiers);
    };
    let clipboard = |cx: &mut TestAppContext| {
        cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text())
    };

    // The program asked for the mouse, so this release is its own.
    drag(cx, Modifiers::default());
    cx.executor().advance_clock(Duration::from_millis(500));
    cx.run_until_parked();
    assert!(selection(cx, &kagan).is_empty(), "a reported drag selected");
    assert_eq!(
        clipboard(cx).as_deref(),
        Some("before"),
        "a reported release copied"
    );

    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    drag(cx, shift);
    wait_for_screen(cx, &kagan, |cx| clipboard(cx).as_deref() == Some("picke"));
}

#[gpui_kit::test]
fn a_plain_click_with_copy_on_leaves_the_clipboard_alone(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, &split_command("pick", "ed"));
    cx.simulate_keystrokes(window, "enter");
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("picked"));
    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));

    let (row, _) = shown_row(cx, &kagan, "picked");
    let at = cell_point(cx, window, &kagan, row, 2);
    press(cx, window, at, 1, Modifiers::default());
    release(cx, window, at, 1, Modifiers::default());
    cx.run_until_parked();
    let clipboard = cx
        .update(|cx| cx.read_from_clipboard())
        .and_then(|item| item.text());
    assert_eq!(clipboard.as_deref(), Some("before"), "a plain click copied");
}

#[gpui_kit::test]
fn a_double_click_with_copy_on_copies_the_word(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, &split_command("pick", "ed"));
    cx.simulate_keystrokes(window, "enter");
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("picked"));
    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));
    let (row, _) = shown_row(cx, &kagan, "picked");
    let at = cell_point(cx, window, &kagan, row, 2);
    press(cx, window, at, 1, Modifiers::default());
    release(cx, window, at, 1, Modifiers::default());
    press(cx, window, at, 2, Modifiers::default());
    release(cx, window, at, 2, Modifiers::default());
    wait_for_screen(cx, &kagan, |cx| {
        cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text())
            .is_some_and(|text| text == "picked")
    });
}

// Cmd+C is the person asking, so it copies and says so even while copy on select is off.
#[gpui_kit::test]
fn the_keyboard_copy_says_so_with_copy_on_select_off(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_input(window, &split_command("pick", "ed"));
    cx.simulate_keystrokes(window, "enter");
    wait_for_screen(cx, &kagan, |cx| grid_text(cx, &kagan).contains("picked"));

    let off = Op::Preference(kg_domain::PreferenceOp::Set {
        key: kg_domain::prefs::TERMINAL_COPY_ON_SELECT.into(),
        value: serde_json::json!(false),
    });
    let task = cx.update(|cx| kg_core::Workspace::dispatch(off, cx));
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();

    let (row, _) = shown_row(cx, &kagan, "picked");
    let start = cell_point_at(cx, window, &kagan, row, 0, 0.3);
    press(cx, window, start, 1, Modifiers::default());
    let end = cell_point_at(cx, window, &kagan, row, 4, 0.8);
    drag_to(cx, window, end);
    release(cx, window, end, 1, Modifiers::default());
    wait_for_screen(cx, &kagan, |cx| !selection(cx, &kagan).is_empty());
    cx.update(|cx| cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("before".into())));

    cx.dispatch_action(window, crate::terminal::CopySelection);

    wait_for_screen(cx, &kagan, |cx| {
        cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text())
            .as_deref()
            == Some("picke")
    });
    assert_eq!(
        value_of(cx, window, "toast-message").as_deref(),
        Some("Copied"),
        "the keyboard copy says so"
    );
    wait_for_screen(cx, &kagan, |cx| selection(cx, &kagan).is_empty());
}

// The rows the terminal wrapped at the edge (a prompt that fills a row) must read as one line, or
// a word typed across the edge is missed.
#[test]
fn a_row_the_terminal_wrapped_reads_as_one_line() {
    use kg_core::{Cell, Color, Grid, Weight};
    let row = |text: &str| {
        text.chars()
            .map(|c| Cell {
                c,
                zerowidth: Vec::new(),
                fg: Color::Foreground,
                bg: Color::Background,
                weight: Weight::Normal,
                italic: false,
                underline: false,
                strikeout: false,
            })
            .collect::<Vec<_>>()
    };
    let grid = Grid {
        lines: vec![row("C:\\personal\\cmd>pa"), row("sted-words")],
        wrapped: vec![true, false],
        ..Grid::default()
    };
    assert!(super::screen_text(&grid).contains("pasted-words"));
}

// A thread whose archive took its screen says where its terminal went, not the id of a thread that
// is still there (K14). An archived thread is shown the way a restart shows the one that was on
// screen when the window closed.
#[cfg(unix)]
#[gpui_kit::test]
fn typing_into_an_archived_thread_says_to_restore_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    wait_for_screen(cx, &kagan, |cx| {
        cx.update(|cx| screen_read::terminal_view(kagan.read(cx)).is_some())
    });
    cx.dispatch_action(window, ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    // Past the archive grace the screen is gone, which is when the notice used to name the id.
    cx.executor().advance_clock(Duration::from_secs(12));
    cx.run_until_parked();
    // The Archived page shows a row's thread the way the window does at a restart.
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    click(cx, window, &format!("thread-{}", id.0));
    wait_for_screen(cx, &kagan, |cx| {
        cx.update(|cx| screen_read::terminal_view(kagan.read(cx)).is_some())
    });

    cx.simulate_input(window, "x");
    wait_until(cx, |cx| notice_of(cx, &kagan).is_some());
    let notice = notice_of(cx, &kagan).unwrap_or_default();
    assert!(notice.contains("archived"), "{notice}");
    assert!(
        !notice.contains(&id.0),
        "the notice names the thread's id: {notice}"
    );
}
