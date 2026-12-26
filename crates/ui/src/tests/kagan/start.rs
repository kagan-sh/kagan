use super::chord;
use crate::kagan::screen_read;

use crate::design::Kbd;
use gpui::{
    AnyWindowHandle, AppContext as _, ElementId, Entity, TestAppContext, WindowBounds, px, size,
};
use kg_core::Workspace;
use kg_domain::{EnvironmentProvider, ProjectId, ThreadId, ThreadStatus};
#[cfg(unix)]
use kg_domain::{InteractionOption, Op, ProjectOp};
use kg_kit::component::{ActiveTheme as _, ThemeMode};

use crate::kagan::Kagan;
use crate::kagan::actions::{NewThread, StopThread};

#[cfg(unix)]
use super::open_change;
use super::setup::disabled;
use serde_json::json;

#[cfg(unix)]
use super::filled_with;
use super::{
    add_project, border_at_row, bounds_found as bounds, choose_project_folder,
    chosen_card_row_stands_out, click, commit_setup, committed_repo, environment_of, focused_name,
    git, label, open, open_fold, open_plain_folder_form, quad_at_row, run_shell,
    scroll_form_to_end, scroll_form_to_start, selected_of, set_preference, set_program, setup,
    shell, shown, shows, start_plugin, start_worktree_thread, thread_record, thread_status,
    value_of, wait_until,
};
use crate::tests::app::picker::open_programs;
#[cfg(unix)]
use crate::tests::app::picker::{fixture_programs, start_in_plain_folder};
use crate::theme::follow_system;

#[gpui::test]
fn stop_ends_the_program(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    assert!(
        cx.update(|cx| Workspace::global(cx).read(cx).terminal_process_id(&id))
            .is_some()
    );

    cx.dispatch_action(window, StopThread);
    wait_until(cx, |cx| {
        cx.update(|cx| {
            Workspace::global(cx)
                .read(cx)
                .terminal_process_id(&id)
                .is_none()
        })
    });
    assert_eq!(thread_status(cx, &id), ThreadStatus::Idle);
    wait_until(cx, |cx| shows(cx, window, "ended"));
}

#[gpui::test]
fn the_public_entry_point_opens_one_window(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let task = cx.update(crate::open_window);
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

#[gpui::test]
fn the_window_is_titled_kagan_and_opens_at_its_size(cx: &mut TestAppContext) {
    let options = cx.update(crate::kagan::window_options);
    assert!(options.window_min_size.is_some());
    let title = options.titlebar.and_then(|bar| bar.title);
    assert_eq!(title.as_deref(), Some("Kagan"));
    let Some(WindowBounds::Windowed(bounds)) = options.window_bounds else {
        panic!("the window opens windowed");
    };
    assert_eq!(bounds.size, size(px(1120.), px(720.)));
}

#[gpui::test]
fn the_new_thread_shortcut_asks_for_a_program(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        Some(ProjectId("prj_kagan".into()))
    );
}

#[gpui::test]
fn new_thread_closes_the_plugin_ask(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    start_plugin(cx);
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "plugin-ask"),
        "the ask stayed where it was"
    );
    assert!(
        shows(cx, window, "start-title"),
        "the New thread form did not open"
    );
}

#[gpui::test]
fn new_thread_asks_for_a_program_and_starts_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.dispatch_action(window, NewThread);
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        Some(ProjectId("prj_kagan".into()))
    );
    assert_eq!(
        label(cx, window, "start-prompt"),
        "New thread in Kagan project"
    );
    assert_eq!(selected_of(cx, window, "project-prj_kagan"), Some(true));
    cx.update_window(window, |_, window, cx| {
        let picker = kagan.read(cx).picker_entity();
        picker.update(cx, |picker, cx| picker.use_custom(shell(), "", window, cx));
    })
    .unwrap();
    click(cx, window, "start");
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)).is_some()
    });
    let started = cx.update(|cx| kagan.read(cx).shown_thread(cx)).unwrap();
    assert!(
        cx.update(|cx| Workspace::global(cx).read(cx).terminal_process_id(&started))
            .is_some()
    );
}

// C23: Enter on a project opens its New thread form and starts no program. A normal install's
// default is a real agent, and the old Enter spent it on one keystroke the row gave no cue for.
#[cfg(unix)]
#[gpui::test]
fn enter_on_a_project_opens_the_form_and_never_starts_a_thread(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    fixture_programs(cx, data.path(), &["aider"]);
    crate::tests::sidebar::layout::focus_row(cx, window, "project-prj_kagan");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "start-prompt"));
    assert_eq!(
        label(cx, window, "start-prompt"),
        "New thread in Kagan project",
        "Enter did not open the New thread form"
    );
    assert!(
        !cx.update(|cx| Workspace::global(cx).read(cx).thread_records(cx))
            .iter()
            .any(|thread| thread.provider == "aider"),
        "Enter started a thread"
    );
}

#[gpui::test]
fn a_folder_that_is_not_git_starts_a_thread_in_itself(cx: &mut TestAppContext) {
    let (kagan, window, _data, _project, folder) = open_plain_folder_form(cx);
    assert!(!shows(cx, window, "folder-worktree"));
    set_program(cx, window, &kagan, shell());
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    let environment = environment_of(cx, &started);
    assert_eq!(environment.provider, EnvironmentProvider::Project);
    assert_eq!(environment.path, dunce::canonicalize(&folder).unwrap());
}

#[gpui::test]
fn a_git_folder_starts_a_worktree_by_default(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_repo, project) = committed_repo(cx, data.path());
    let started = start_worktree_thread(cx, window, &kagan, &project.id);
    let environment = environment_of(cx, &started);
    assert_eq!(environment.provider, EnvironmentProvider::Worktree);
}

#[gpui::test]
fn the_project_folder_choice_runs_in_the_git_folder(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    click(cx, window, &format!("project-new-{}", project.id.0));
    open_fold(cx, window);
    wait_until(cx, |cx| shows(cx, window, "folder-project"));
    click(cx, window, "folder-project");
    set_program(cx, window, &kagan, shell());
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    let environment = environment_of(cx, &started);
    assert_eq!(environment.provider, EnvironmentProvider::Project);
    assert_eq!(environment.path, dunce::canonicalize(&repo).unwrap());
}

#[gpui::test]
fn the_runs_in_sentence_says_where_each_choice_writes(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_repo, project) = committed_repo(cx, data.path());
    click(cx, window, &format!("project-new-{}", project.id.0));
    open_fold(cx, window);
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "worktree-hint"));
    let hint = label(cx, window, "worktree-hint");
    assert!(hint.starts_with("New folder on a branch from "), "{hint}");
    let tail = format!("{}worktrees", std::path::MAIN_SEPARATOR);
    assert!(hint.ends_with(&tail), "{hint}");
    click(cx, window, "folder-project");
    wait_until(cx, |cx| shows(cx, window, "project-hint"));
    assert_eq!(
        label(cx, window, "project-hint"),
        "Changes land in the project folder."
    );
}

#[gpui::test]
fn cancel_leaves_the_new_thread_screen(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_repo, project) = committed_repo(cx, data.path());
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| shows(cx, window, "start-cancel"));
    click(cx, window, "start-cancel");
    wait_until(cx, |cx| {
        cx.update(|cx| screen_read::start_project(kagan.read(cx)))
            .is_none()
    });
    assert!(!shows(cx, window, "start"));
}

#[gpui::test]
fn tab_walks_the_form_and_never_lands_on_a_folded_control(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_repo, project) = committed_repo(cx, data.path());
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    // The folded controls are not drawn, so the keyboard cannot reach one.
    for id in [
        "folder-project",
        "folder-worktree",
        "branch-from",
        "run-as-chat",
    ] {
        assert!(!shows(cx, window, id), "{id} is drawn while folded");
    }
    // Start is a stop only while it is ready, so the form is given the shell to run.
    set_program(cx, window, &kagan, shell());
    wait_until(cx, |cx| disabled(cx, window, "start") == Some(false));
    // The form root is not a Tab stop, so Tab from it starts at the title.
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.focus_start_form(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let stops = [
        "start-project",
        "start-title",
        "program-row",
        "start-change",
        "start-cancel",
        "start",
    ];
    let mut order = Vec::new();
    for _ in 0..stops.len() + 6 {
        if order.last().is_some_and(|last| *last == "start") {
            break;
        }
        press_key(cx, window, "tab");
        // The row contains its opener, so it reports the focus of a child too; a stop counts once.
        if let Some(name) = stops.into_iter().find(|name| {
            crate::tests::kagan::focused_of(cx, window, name) == Some(true)
                || choice_focused(cx, window, name) == Some(true)
        }) && order.last() != Some(&name)
        {
            order.push(name);
        }
    }
    assert_eq!(order, stops.to_vec());
    press_key(cx, window, "escape");
    wait_until(cx, |cx| {
        cx.update(|cx| screen_read::start_project(kagan.read(cx)))
            .is_none()
    });
}

#[gpui::test]
fn the_project_picker_defaults_to_the_chosen_project_and_starts_there(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.dispatch_action(window, NewThread);
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "start-project"));
    assert_eq!(
        label(cx, window, "start-prompt"),
        "New thread in Kagan project"
    );
    assert_eq!(label(cx, window, "start-project"), "Project: Kagan project");
    set_program(cx, window, &kagan, shell());
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(
        thread_record(cx, &started).project_id,
        ProjectId("prj_kagan".into())
    );
}

#[gpui::test]
fn the_project_picker_opens_on_the_current_project(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("current-second");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    cx.run_until_parked();
    let projects = cx.update(|cx| Workspace::global(cx).read(cx).sidebar(cx).projects);
    let current = ProjectId("prj_kagan".into());
    let index = projects
        .iter()
        .position(|project| project.id == current)
        .unwrap();
    assert!(index > 0, "the current project is not first");
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| shows(cx, window, "start-project"));
    click(cx, window, "start-project");
    wait_until(cx, |cx| shows(cx, window, "start-project-popover"));
    assert_eq!(
        selected_of(cx, window, "start-project-pick-prj_kagan"),
        Some(true),
        "the cursor is not on the current project"
    );
    assert_eq!(
        selected_of(cx, window, &format!("start-project-pick-{}", project.id.0)),
        Some(false)
    );
}

#[gpui::test]
fn project_picker_rows_and_search_sit_on_the_popover_chrome(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("picker-chrome");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    cx.run_until_parked();
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| shows(cx, window, "start-project"));
    click(cx, window, "start-project");
    wait_until(cx, |cx| shows(cx, window, "start-project-popover"));
    let (sky, ring, quiet) = cx.update(|cx| {
        (
            crate::theme::sky(cx),
            cx.theme().ring,
            cx.theme().muted_foreground,
        )
    });
    let row = format!("start-project-pick-{}", project.id.0);
    assert!(
        !quad_at_row(cx, window, &row, sky),
        "an unselected row paints the sky over the popover"
    );
    assert!(
        border_at_row(cx, window, "project-pick-search", quiet),
        "the focused search field draws its quiet edge"
    );
    assert!(
        !border_at_row(cx, window, "project-pick-search", ring),
        "the focused search field draws the ink focus ring"
    );
    let fill = cx.update(|cx| cx.theme().input_background());
    assert!(
        !quad_at_row(cx, window, "project-pick-search", fill),
        "the search field paints its own fill over the popover"
    );
}

fn keyboard_cursor_row_stands_out_on_the_project_picker_card(
    cx: &mut TestAppContext,
    mode: ThemeMode,
) {
    let (_kagan, window, data) = open(cx);
    cx.update(|cx| follow_system(mode, cx));
    cx.run_until_parked();
    let folder = data.path().join("picker-cursor");
    std::fs::create_dir_all(&folder).unwrap();
    let _project = add_project(cx, &folder);
    cx.run_until_parked();
    let projects = cx.update(|cx| Workspace::global(cx).read(cx).sidebar(cx).projects);
    let current = projects
        .iter()
        .position(|project| project.id == ProjectId("prj_kagan".into()))
        .unwrap();
    let next = projects
        .get(current + 1)
        .expect("another row follows the current one")
        .id
        .clone();
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| shows(cx, window, "start-project"));
    click(cx, window, "start-project");
    wait_until(cx, |cx| shows(cx, window, "start-project-popover"));
    press_key(cx, window, "down");
    let row = format!("start-project-pick-{}", next.0);
    wait_until(cx, |cx| selected_of(cx, window, &row) == Some(true));
    chosen_card_row_stands_out(cx, window, &row);
    let current = bounds(cx, window, "start-project-pick-prj_kagan-row-title").unwrap();
    let selected = bounds(cx, window, &format!("{row}-row-title")).unwrap();
    assert!(
        (current.0 - selected.0).abs() < 0.5,
        "choosing a row moved its title from {} to {}",
        current.0,
        selected.0
    );
}

#[gpui::test]
fn the_keyboard_cursor_row_stands_out_on_the_project_picker_card(cx: &mut TestAppContext) {
    keyboard_cursor_row_stands_out_on_the_project_picker_card(cx, ThemeMode::Light);
}

#[gpui::test]
fn the_keyboard_cursor_row_stands_out_on_the_project_picker_card_in_dark_mode(
    cx: &mut TestAppContext,
) {
    keyboard_cursor_row_stands_out_on_the_project_picker_card(cx, ThemeMode::Dark);
}

#[gpui::test]
fn picking_a_project_switches_the_form_and_creates_the_thread_there(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let folder = data.path().join("picked");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    cx.run_until_parked();
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| shows(cx, window, "start-project"));
    click(cx, window, "start-title");
    cx.simulate_input(window, "My review thread");
    cx.run_until_parked();
    click(cx, window, "start-project");
    wait_until(cx, |cx| shows(cx, window, "start-project-popover"));
    for id in [
        &project.id,
        &ProjectId("prj_kagan".into()),
        &ProjectId::personal(),
    ] {
        assert!(
            shows(cx, window, &format!("start-project-pick-{}", id.0)),
            "the picker is missing {}",
            id.0
        );
    }
    click(cx, window, &format!("start-project-pick-{}", project.id.0));
    wait_until(cx, |cx| {
        label(cx, window, "start-prompt") == format!("New thread in {}", project.name)
    });
    assert_eq!(
        label(cx, window, "start-project"),
        format!("Project: {}", project.name)
    );
    assert_eq!(
        selected_of(cx, window, &format!("project-{}", project.id.0)),
        Some(true)
    );
    assert_eq!(
        value_of(cx, window, "start-title").as_deref(),
        Some("My review thread")
    );
    wait_until(cx, |cx| {
        label(cx, window, "start-summary") == "Terminal · project folder"
    });
    set_program(cx, window, &kagan, shell());
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(thread_record(cx, &started).project_id, project.id);
    assert_eq!(thread_record(cx, &started).title, "My review thread");
    let environment = environment_of(cx, &started);
    assert_eq!(environment.provider, EnvironmentProvider::Project);
    assert_eq!(environment.path, dunce::canonicalize(&folder).unwrap());
}

#[cfg(unix)]
fn goose_project(
    cx: &mut TestAppContext,
    data: &std::path::Path,
    folder: &str,
) -> kg_domain::Project {
    fixture_programs(cx, data, &["aider", "goose"]);
    let folder = data.join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    set_project_program(cx, &project.id, "goose");
    cx.run_until_parked();
    project
}

#[cfg(unix)]
fn scroll_fold_into_view(cx: &mut TestAppContext, window: AnyWindowHandle) {
    open_fold(cx, window);
    wait_until(cx, |cx| shows(cx, window, "run-as-segments"));
    scroll_form_to_end(cx, window);
    let (_, fields_y, _, fields_height) = bounds(cx, window, "start-fields").unwrap();
    for id in [
        "run-as-segments",
        "folder-segments",
        "branch-from",
        "worktree-hint",
        "start",
    ] {
        let (_, y, _, height) = bounds(cx, window, id).unwrap();
        assert!(
            y >= fields_y && y + height <= fields_y + fields_height,
            "{id} is cut by the screen: {y}..{} outside {fields_y}..{}",
            y + height,
            fields_y + fields_height
        );
    }
}

#[cfg(unix)]
fn set_project_program(cx: &mut TestAppContext, project: &ProjectId, program: &str) {
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Project(ProjectOp::SetProgram {
                id: project.clone(),
                program: Some(program.to_owned()),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
}

#[cfg(unix)]
#[gpui::test]
fn picking_a_project_selects_its_own_default_program(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let project = goose_project(cx, data.path(), "default-goose");
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| {
        selected_of(cx, window, "program-aider") == Some(true)
    });
    click(cx, window, "start-project");
    wait_until(cx, |cx| shows(cx, window, "start-project-popover"));
    click(cx, window, &format!("start-project-pick-{}", project.id.0));
    wait_until(cx, |cx| {
        selected_of(cx, window, "program-goose") == Some(true)
    });
    assert_eq!(selected_of(cx, window, "program-aider"), Some(false));
    wait_until(cx, |cx| disabled(cx, window, "start") == Some(false));
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    let record = thread_record(cx, &started);
    assert_eq!(record.project_id, project.id);
    assert_eq!(record.provider, "goose");
}

#[cfg(unix)]
#[gpui::test]
fn start_waits_for_the_picked_projects_programs_and_uses_its_default(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let project = goose_project(cx, data.path(), "loading-goose");
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| {
        selected_of(cx, window, "program-aider") == Some(true)
    });
    click(cx, window, "start-project");
    wait_until(cx, |cx| shows(cx, window, "start-project-popover"));
    let row = format!("start-project-pick-{}", project.id.0);
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::click(window, &ElementId::Name(row.into()), cx).unwrap();
    })
    .unwrap();
    let picker = cx.update(|cx| kagan.read(cx).picker_entity());
    assert_eq!(
        cx.update(|cx| picker.read(cx).command(cx)),
        Err("Looking for programs…".to_owned())
    );
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
    assert_eq!(disabled(cx, window, "start"), Some(true));
    assert!(shows(cx, window, "program-loading"));
    assert_eq!(label(cx, window, "start-reason"), "Looking for programs…");
    cx.run_until_parked();
    wait_until(cx, |cx| {
        selected_of(cx, window, "program-goose") == Some(true)
    });
    wait_until(cx, |cx| disabled(cx, window, "start") == Some(false));
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    let record = thread_record(cx, &started);
    assert_eq!(record.project_id, project.id);
    assert_eq!(record.provider, "goose");
}

#[gpui::test]
fn a_project_hidden_by_hide_empty_projects_is_still_pickable(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let folder = data.path().join("hidden-empty");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    cx.run_until_parked();
    run_shell(cx);
    set_preference(
        cx,
        kg_domain::prefs::SIDEBAR_HIDE_EMPTY_PROJECTS,
        json!(true),
    );
    wait_until(cx, |cx| {
        !shows(cx, window, &format!("project-{}", project.id.0))
    });
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| shows(cx, window, "start-project"));
    click(cx, window, "start-project");
    wait_until(cx, |cx| {
        shows(cx, window, &format!("start-project-pick-{}", project.id.0))
    });
    assert!(
        !shows(cx, window, &format!("project-{}", project.id.0)),
        "the empty project should still be hidden in the list"
    );
    click(cx, window, &format!("start-project-pick-{}", project.id.0));
    wait_until(cx, |cx| {
        label(cx, window, "start-prompt") == format!("New thread in {}", project.name)
    });
    set_program(cx, window, &kagan, shell());
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(thread_record(cx, &started).project_id, project.id);
}

#[gpui::test]
fn the_project_picker_works_from_the_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("keyboard-pick");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    cx.run_until_parked();
    let projects = cx.update(|cx| Workspace::global(cx).read(cx).sidebar(cx).projects);
    let current = projects
        .iter()
        .position(|project| project.id == ProjectId("prj_kagan".into()))
        .unwrap();
    assert!(
        current + 1 < projects.len(),
        "another row follows the current one"
    );
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| shows(cx, window, "start-project"));
    tab_to(cx, window, "start-project");
    assert_eq!(
        crate::tests::kagan::focused_of(cx, window, "start-project"),
        Some(true)
    );
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "start-project-popover"));
    assert_eq!(
        crate::tests::kagan::focused_of(cx, window, "project-pick-search"),
        Some(true)
    );
    press_key(cx, window, "down");
    wait_until(cx, |cx| {
        selected_of(
            cx,
            window,
            &format!("start-project-pick-{}", projects[current + 1].id.0),
        ) == Some(true)
    });
    press_key(cx, window, "shift-tab");
    wait_until(cx, |cx| {
        selected_of(
            cx,
            window,
            &format!("start-project-pick-{}", projects[current].id.0),
        ) == Some(true)
    });
    press_key(cx, window, "down");
    wait_until(cx, |cx| {
        selected_of(
            cx,
            window,
            &format!("start-project-pick-{}", projects[current + 1].id.0),
        ) == Some(true)
    });
    press_key(cx, window, "up");
    wait_until(cx, |cx| {
        selected_of(
            cx,
            window,
            &format!("start-project-pick-{}", projects[current].id.0),
        ) == Some(true)
    });
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "start-project-popover"));
    assert_eq!(
        crate::tests::kagan::focused_of(cx, window, "start-project"),
        Some(true)
    );
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shows(cx, window, "start-project-popover"));
    cx.simulate_input(window, &project.name);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, &format!("start-project-pick-{}", project.id.0))
    });
    assert!(!shows(cx, window, "start-project-pick-prj_kagan"));
    assert_eq!(
        value_of(cx, window, "project-pick-search").as_deref(),
        Some("keyboard-pick")
    );
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        label(cx, window, "start-prompt") == "New thread in keyboard-pick"
    });
    assert!(!shows(cx, window, "start-project-popover"));
    assert_eq!(
        crate::tests::kagan::focused_of(cx, window, "start-project"),
        Some(true)
    );
}

#[gpui::test]
fn an_open_project_picker_does_not_take_tab_from_a_command_list(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let folder = data.path().join("picker-seam");
    std::fs::create_dir_all(&folder).unwrap();
    add_project(cx, &folder);
    cx.run_until_parked();
    click(cx, window, "project-prj_kagan");
    wait_until(cx, |cx| shows(cx, window, "start-project"));
    click(cx, window, "start-project");
    wait_until(cx, |cx| shows(cx, window, "start-project-popover"));
    let before = cx.update(|cx| screen_read::project_picker_selected(kagan.read(cx)));
    assert!(before.is_some(), "the picker opens on a row");

    cx.simulate_keystrokes(window, &chord("OpenCommandList"));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "command-list"));
    assert_eq!(focused_name(cx, window).as_deref(), Some("command-search"));
    press_key(cx, window, "shift-tab");
    assert_eq!(
        cx.update(|cx| screen_read::project_picker_selected(kagan.read(cx))),
        before,
        "Shift+Tab on the command list moved the hidden project picker"
    );
    press_key(cx, window, "tab");
    assert_eq!(focused_name(cx, window).as_deref(), Some("command-search"));
    assert_eq!(
        cx.update(|cx| screen_read::project_picker_selected(kagan.read(cx))),
        before,
        "Tab on the command list moved the hidden project picker"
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
        cx.update(|cx| screen_read::project_picker_selected(kagan.read(cx))),
        before,
        "Tab on the saved prompts moved the hidden project picker"
    );
    press_key(cx, window, "shift-tab");
    assert_eq!(focused_name(cx, window).as_deref(), Some("command-search"));
    assert_eq!(
        cx.update(|cx| screen_read::project_picker_selected(kagan.read(cx))),
        before,
        "Shift+Tab on the saved prompts moved the hidden project picker"
    );
}

#[gpui::test]
fn a_failed_program_list_refuses_start_and_says_retry(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    cx.dispatch_action(window, NewThread);
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "start-project"));
    click(cx, window, "start-project");
    wait_until(cx, |cx| shows(cx, window, "start-project-popover"));
    let missing = data.path().join("no-shell");
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(data.path(), &missing);
        });
    });
    click(
        cx,
        window,
        &format!("start-project-pick-{}", ProjectId::personal().0),
    );
    let picker = cx.update(|cx| kagan.read(cx).picker_entity());
    wait_until(cx, |cx| {
        cx.update(|cx| picker.read(cx).command(cx))
            == Err("Retry looking for programs to start.".to_owned())
    });
    cx.run_until_parked();
    assert_eq!(disabled(cx, window, "start"), Some(true));
    assert_eq!(
        label(cx, window, "start-reason"),
        "Retry looking for programs to start."
    );
}

fn thread_count(cx: &mut TestAppContext) -> usize {
    cx.update(|cx| Workspace::global(cx).read(cx).thread_records(cx).len())
}

fn tab_to(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) {
    for _ in 0..30 {
        if crate::tests::kagan::focused_of(cx, window, name) == Some(true)
            || choice_focused(cx, window, name) == Some(true)
        {
            return;
        }
        press_key(cx, window, "tab");
    }
    panic!("Tab never reached {name}");
}

// A git folder with Shell chosen, so Start is ready.
fn open_git_form(cx: &mut TestAppContext) -> (Entity<Kagan>, AnyWindowHandle, tempfile::TempDir) {
    let (kagan, window, data) = open(cx);
    let (_repo, project) = committed_repo(cx, data.path());
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| shows(cx, window, "start-cancel"));
    set_program(cx, window, &kagan, shell());
    wait_until(cx, |cx| disabled(cx, window, "start") == Some(false));
    (kagan, window, data)
}

// A plain folder with a fake terminal agent installed. Its program runs in a plain folder, and the
// first installed program is the one Start runs, so Start is ready.
#[cfg(unix)]
fn open_plain_form(cx: &mut TestAppContext) -> (Entity<Kagan>, AnyWindowHandle, tempfile::TempDir) {
    let (kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["aider"]);
    start_in_plain_folder(cx, window, data.path());
    wait_until(cx, |cx| disabled(cx, window, "start") == Some(false));
    (kagan, window, data)
}

#[gpui::test]
fn enter_on_a_focused_cancel_leaves_and_starts_no_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_git_form(cx);
    open_programs(cx, window);
    click(cx, window, "program-search");
    tab_to(cx, window, "start-cancel");
    let before = thread_count(cx);
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        cx.update(|cx| screen_read::start_project(kagan.read(cx)))
            .is_none()
    });
    cx.run_until_parked();
    assert_eq!(thread_count(cx), before);
}

#[gpui::test]
fn a_typed_title_names_the_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_git_form(cx);
    click(cx, window, "start-title");
    cx.simulate_input(window, "Retry policy");
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = cx.update(|cx| kagan.read(cx).shown_thread(cx)).unwrap();
    assert_eq!(super::thread_record(cx, &started).title, "Retry policy");
}

#[cfg(unix)]
#[gpui::test]
fn a_disabled_start_says_why_beside_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["codex"]);
    start_in_plain_folder(cx, window, data.path());
    open_programs(cx, window);
    click(cx, window, "custom-command-toggle");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    assert_eq!(disabled(cx, window, "start"), Some(true));
    assert_eq!(
        label(cx, window, "start-reason"),
        "Enter a program to start."
    );
    cx.simulate_input(window, "codex");
    cx.run_until_parked();
    assert_eq!(disabled(cx, window, "start"), Some(false));
}

#[cfg(unix)]
#[gpui::test]
fn enter_in_the_program_search_picks_and_starts_nothing(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_plain_form(cx);
    open_programs(cx, window);
    click(cx, window, "program-search");
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert!(shown(cx, &kagan).is_none(), "Enter started a thread");
    assert!(!shows(cx, window, "program-list"));
    assert_eq!(thread_count(cx), 0);
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    assert_eq!(thread_count(cx), 1);
}

#[cfg(unix)]
#[gpui::test]
fn enter_on_the_form_itself_starts_one_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_plain_form(cx);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.focus_start_form(window, cx));
    })
    .unwrap();
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    cx.run_until_parked();
    assert_eq!(thread_count(cx), 1);
}

#[cfg(unix)]
#[gpui::test]
fn enter_in_the_title_starts_the_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_plain_form(cx);
    press_key(cx, window, "enter");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    cx.run_until_parked();
    assert_eq!(thread_count(cx), 1);
}

#[gpui::test]
fn enter_in_the_branch_search_picks_a_branch_and_starts_nothing(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_git_form(cx);
    // The branch control lives in the form's fold, one door away.
    open_fold(cx, window);
    click(cx, window, "branch-from");
    wait_until(cx, |cx| shows(cx, window, "branch-search"));
    press_key(cx, window, "enter");
    cx.run_until_parked();
    assert_eq!(thread_count(cx), 0);
    assert!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx)))
            .is_some()
    );
}

#[gpui::test]
fn an_agent_that_answers_acp_is_started_as_a_chat_by_default(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_repo, project) = committed_repo(cx, data.path());
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    open_fold(cx, window);
    // A program with no ACP command only has a terminal, so the choice is not offered.
    set_program(cx, window, &kagan, shell());
    assert!(!shows(cx, window, "run-as-chat"));
    set_program(cx, window, &kagan, "opencode");
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "run-as-chat"));
    assert_eq!(label(cx, window, "run-as-caption"), "Run as");
    assert_eq!(selected_of(cx, window, "run-as-chat"), Some(true));
    assert_eq!(selected_of(cx, window, "run-as-terminal"), Some(false));
    set_program(cx, window, &kagan, "claude");
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "run-as-chat"));
    assert_eq!(selected_of(cx, window, "run-as-chat"), Some(true));
    assert_eq!(selected_of(cx, window, "run-as-terminal"), Some(false));
    click(cx, window, "run-as-terminal");
    assert_eq!(selected_of(cx, window, "run-as-terminal"), Some(true));
    assert_eq!(selected_of(cx, window, "run-as-chat"), Some(false));
}

// A waiting question opens the drawer over the page; the form keeps composing and the actions
// stay clear of the drawer and clickable.
#[cfg(unix)]
#[gpui::test]
fn a_waiting_question_leaves_the_start_actions_clickable(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_plain_form(cx);
    let _asked = cx.update(|cx| {
        Workspace::ask_for_person(
            None,
            None,
            "Install hello?".into(),
            vec![InteractionOption {
                id: "ok".into(),
                label: "OK".into(),
                description: None,
                role: None,
            }],
            cx,
        )
    });
    // A question over a page takes the drawer's own column when the window holds both.
    wait_until(cx, |cx| shows(cx, window, "page-drawer-column"));
    let (start_x, _, start_width, _) = bounds(cx, window, "start").unwrap();
    let (panel_x, _, _, _) = bounds(cx, window, "page-drawer-column").unwrap();
    assert!(
        start_x + start_width <= panel_x + 0.5,
        "Start sits under the drawer: {}..{} against {panel_x}",
        start_x,
        start_x + start_width
    );
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
}

// A question in the drawer's own column costs the page that column and nothing more, so the form
// keeps its 560-point column and every seal stays on it.
#[cfg(unix)]
#[gpui::test]
fn a_question_in_the_drawers_column_keeps_the_forms_width(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(
        cx,
        data.path(),
        &["claude", "codex", "agy", "grok", "aider"],
    );
    start_in_plain_folder(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Install hello?".into(), vec![], cx));
    wait_until(cx, |cx| shows(cx, window, "page-drawer-column"));
    let (fields_x, _, fields_width, _) = bounds(cx, window, "start-fields").expect("the fields");
    assert!(
        fields_width >= 500.,
        "the form lost the drawer's width twice: {fields_width} wide"
    );
    for id in ["program-aider", "program-name-aider", "program-more"] {
        let (x, _, width, _) = bounds(cx, window, id).unwrap_or_else(|| panic!("{id} is drawn"));
        assert!(
            x >= fields_x - 0.5 && x + width <= fields_x + fields_width + 0.5,
            "{id} sits outside the column: {x}..{} against {fields_x}..{}",
            x + width,
            fields_x + fields_width
        );
    }
}

// Too narrow for the drawer's column, it covers the page's right edge, and the form still ends
// clear of those 280 points.
#[cfg(unix)]
#[gpui::test]
fn a_narrow_window_keeps_the_form_left_of_the_questions_drawer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_plain_form(cx);
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Install hello?".into(), vec![], cx));
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));
    let (fields_x, _, fields_width, _) = bounds(cx, window, "start-fields").expect("the fields");
    let (_, _, drawer_width, _) =
        bounds(cx, window, "right-overlay-panel").expect("the drawer holds its own column");
    let viewport = cx
        .update_window(window, |_, window, _| window.viewport_size())
        .unwrap();
    // The page keeps clear of the drawer and the inset on each of its sides, not of its width
    // alone.
    let room = f32::from(viewport.width) - drawer_width - 2. * crate::design::fixed::PAGE_INSET;
    assert!(
        fields_x + fields_width <= room + 0.5,
        "the form ends at {} under the drawer's {room}",
        fields_x + fields_width
    );
}

// Tab onto the last control scrolls it into view, so the foot is reachable without a pointer.
#[cfg(unix)]
#[gpui::test]
fn tab_onto_the_last_control_scrolls_it_into_view(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_plain_form(cx);
    // A shorter window leaves the foot below the clip.
    cx.simulate_window_resize(window, gpui::size(gpui::px(900.), gpui::px(560.)));
    cx.run_until_parked();
    // A program line makes the form taller than the page, so the foot starts below the clip.
    set_program(cx, window, &kagan, "aider");
    wait_until(cx, |cx| shows(cx, window, "custom-program"));
    let (_, fields_y, _, fields_height) = bounds(cx, window, "start-fields").unwrap();
    let (_, start_y, _, _) = bounds(cx, window, "start").unwrap();
    assert!(
        start_y >= fields_y + fields_height,
        "the form is not taller than the page: {start_y} against {}",
        fields_y + fields_height
    );
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.focus_start_form(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    for _ in 0..24 {
        if crate::tests::kagan::focused_of(cx, window, "start") == Some(true) {
            break;
        }
        press_key(cx, window, "tab");
    }
    assert_eq!(
        crate::tests::kagan::focused_of(cx, window, "start"),
        Some(true),
        "Tab never reached Start"
    );
    wait_until(cx, |cx| {
        let (_, fields_y, _, fields_height) = bounds(cx, window, "start-fields").unwrap();
        let (_, y, _, height) = bounds(cx, window, "start").unwrap();
        y >= fields_y && y + height <= fields_y + fields_height
    });
}

// The branch picker is a card under its control, kept inside the window, and it never grows the
// form under it.
#[gpui::test]
fn the_branch_picker_opens_as_a_card_inside_the_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_git_form(cx);
    open_fold(cx, window);
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "branch-from"));
    let (_, start_y, _, _) = bounds(cx, window, "start").unwrap();
    click(cx, window, "branch-from");
    wait_until(cx, |cx| shows(cx, window, "branch-popover"));
    let (x, y, width, height) = bounds(cx, window, "branch-popover").unwrap();
    let (_, button_y, _, _) = bounds(cx, window, "branch-from").unwrap();
    assert!(
        (y + height - button_y).abs() < 0.5,
        "the card opens over its control: {} against {button_y}",
        y + height
    );
    let viewport = cx
        .update_window(window, |_, window, _| window.viewport_size())
        .unwrap();
    assert!(
        x >= 8. && x + width <= f32::from(viewport.width) - 8.,
        "the card stays inside the window: {x}..{} of {}",
        x + width,
        f32::from(viewport.width)
    );
    assert!(
        y + height <= f32::from(viewport.height) - 8.,
        "the card's foot stays inside the window: {} of {}",
        y + height,
        f32::from(viewport.height)
    );
    let (_, after_y, _, _) = bounds(cx, window, "start").unwrap();
    assert!(
        (after_y - start_y).abs() < 0.5,
        "the foot moved from {start_y} to {after_y}"
    );
}

#[gpui::test]
fn the_start_key_badge_shows_the_key_that_starts_the_thread(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_git_form(cx);
    assert_eq!(
        label(cx, window, "start-key"),
        Kbd::format(&crate::keys::parse_key("enter").unwrap())
    );
}

// The Cancel cap is the word, not the platform's escape glyph, so it cannot read as undo.
#[gpui::test]
fn the_cancel_key_cap_reads_esc(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_git_form(cx);
    assert_eq!(label(cx, window, "cancel-key"), "esc");
    let border = cx.update(|cx| cx.theme().border);
    assert!(
        crate::tests::kagan::ringed_with(cx, window, "cancel-key", border),
        "the esc cap has a border so it stays visible in dark mode"
    );
}

#[gpui::test]
fn the_start_sentence_shares_the_form_spine(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_git_form(cx);
    let (column_x, _, _, _) = bounds(cx, window, "start-fields").expect("the column");
    let (summary_x, _, _, _) = bounds(cx, window, "start-summary").expect("the sentence");
    assert!(
        (summary_x - column_x).abs() < 0.5,
        "the sentence starts at {summary_x}, not the column spine {column_x}"
    );
}

// The fields' scrollbar sits in the column's 24-point padding, so no field's text is under it.
#[gpui::test]
fn the_fields_scrollbar_clears_the_fields(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_git_form(cx);
    let (fields_x, _, fields_width, _) = bounds(cx, window, "start-fields").expect("the fields");
    let (bar_x, _, _, _) = bounds(cx, window, "start-fields-bar").expect("the bar");
    assert!(
        bar_x >= fields_x + fields_width - 0.5,
        "the bar starts at {bar_x}, inside the fields' {} end",
        fields_x + fields_width
    );
}

// A letter fallback sits straight on the round seal instead of drawing a second box inside it.
#[cfg(unix)]
#[gpui::test]
fn a_letter_seal_draws_no_inner_box(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["aider"]);
    start_in_plain_folder(cx, window, data.path());
    assert!(shows(cx, window, "program-mark-aider"));
    let border = cx.update(|cx| cx.theme().border);
    assert!(
        !filled_with(cx, window, "program-mark-aider", border),
        "the letter mark drew an inner bordered box inside the round seal"
    );
}

fn end_shell_thread(cx: &mut TestAppContext, window: AnyWindowHandle) -> ThreadId {
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, StopThread);
    wait_until(cx, |cx| shows(cx, window, "ended"));
    id
}

#[gpui::test]
fn new_thread_here_is_offered_only_by_an_ended_thread(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    assert!(!shows(cx, window, "new-thread-here"));
    cx.dispatch_action(window, StopThread);
    wait_until(cx, |cx| shows(cx, window, "new-thread-here"));
}

#[gpui::test]
fn new_thread_here_opens_the_start_screen_with_the_folder_fixed(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    end_shell_thread(cx, window);
    click(cx, window, "new-thread-here");
    wait_until(cx, |cx| shows(cx, window, "start-summary"));
    // The shell runs only in a terminal, so nothing is left to choose: the folder is fixed and
    // the program has no `Run as`.
    set_program(cx, window, &kagan, shell());
    let hint = label(cx, window, "start-summary");
    assert!(hint.contains("runs in "), "{hint}");
    let heading = label(cx, window, "start-prompt");
    assert!(heading.starts_with("New thread beside “"), "{heading}");
    assert!(heading.ends_with('”'), "{heading}");
    assert!(!shows(cx, window, "folder-worktree"));
    assert!(!shows(cx, window, "folder-project"));
    assert!(!shows(cx, window, "branch-from"));
    assert!(
        !shows(cx, window, "start-change"),
        "the folder is not a choice"
    );
}

#[gpui::test]
fn start_in_new_thread_here_runs_in_the_ended_threads_folder(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let ended = end_shell_thread(cx, window);
    let folder = environment_of(cx, &ended).id;
    click(cx, window, "new-thread-here");
    wait_until(cx, |cx| shows(cx, window, "start-summary"));
    set_program(cx, window, &kagan, shell());
    click(cx, window, "start");
    wait_until(cx, |cx| {
        shown(cx, &kagan).is_some_and(|started| started != ended)
    });
    let started = shown(cx, &kagan).unwrap();
    assert_eq!(environment_of(cx, &started).id, folder);
}

#[gpui::test]
fn escape_in_new_thread_here_goes_back_to_the_ended_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let ended = end_shell_thread(cx, window);
    click(cx, window, "new-thread-here");
    wait_until(cx, |cx| shows(cx, window, "start-summary"));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| shown(cx, &kagan) == Some(ended.clone()));
}

fn focus_folder_choice(cx: &mut TestAppContext, window: AnyWindowHandle, project: &ProjectId) {
    click(cx, window, &format!("project-new-{}", project.0));
    open_fold(cx, window);
    wait_until(cx, |cx| shows(cx, window, "folder-project"));
    for _ in 0..40 {
        if crate::tests::kagan::focused_of(cx, window, "folder-project") == Some(true) {
            break;
        }
        cx.update_window(window, |_, window, cx| window.focus_next(cx))
            .unwrap();
        cx.run_until_parked();
    }
}

#[gpui::test]
fn escape_leaves_the_new_thread_screen_from_a_choice(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_repo, project) = committed_repo(cx, data.path());
    focus_folder_choice(cx, window, &project.id);
    assert_eq!(
        crate::tests::kagan::focused_of(cx, window, "folder-project"),
        Some(true)
    );
    press_key(cx, window, "escape");
    wait_until(cx, |cx| {
        cx.update(|cx| screen_read::start_project(kagan.read(cx)))
            .is_none()
    });
}

#[gpui::test]
fn cancel_leaves_the_screen_with_the_branch_menu_open(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_repo, project) = committed_repo(cx, data.path());
    choose_project_folder(cx, window, &project.id);
    click(cx, window, "start-cancel");
    wait_until(cx, |cx| {
        cx.update(|cx| screen_read::start_project(kagan.read(cx)))
            .is_none()
    });
}

#[gpui::test]
fn the_consent_script_starts_on_the_spine_of_the_note_above_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    commit_setup(&repo, "echo from-commit\n");
    click(cx, window, &format!("project-new-{}", project.id.0));
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "setup-consent-script"));
    let (note_x, _, _, _) = bounds(cx, window, "setup-consent-note").unwrap();
    let (script_x, _, _, _) = bounds(cx, window, "setup-consent-script").unwrap();
    assert!((script_x - note_x).abs() < 0.5, "{script_x} vs {note_x}");
}

// A long branch: the label stays whole and the branch shrinks inside the half with an ellipsis;
// the whole branch stays in the segment's accessible name.
fn long_branch_fits_in_its_half(cx: &mut TestAppContext, window: AnyWindowHandle, branch: &str) {
    let (label_x, _, label_width, _) = bounds(cx, window, "folder-project-label").unwrap();
    let (detail_x, _, detail_width, _) = bounds(cx, window, "folder-project-detail").unwrap();
    let (folder_x, _, folder_width, _) = bounds(cx, window, "folder-project").unwrap();
    let (full_label, full_detail) = cx
        .update_window(window, |_, window, cx| {
            let family = cx.theme().font_family.clone();
            (
                crate::design::text_width(
                    "Project folder",
                    &family,
                    crate::theme::type_body(cx),
                    gpui::FontWeight::SEMIBOLD,
                    window,
                ),
                crate::design::text_width(
                    &format!("· {branch}"),
                    &family,
                    crate::theme::type_caption(cx),
                    gpui::FontWeight::NORMAL,
                    window,
                ),
            )
        })
        .unwrap();
    assert!(
        label_width >= full_label - 0.5,
        "the label is cut: {label_width} of {full_label}"
    );
    assert!(
        detail_width < full_detail - 0.5,
        "the branch did not shrink: {detail_width} of {full_detail}"
    );
    assert!(detail_x > label_x, "the branch follows the label");
    assert!(
        detail_x + detail_width <= folder_x + folder_width + 0.5,
        "the branch stays inside its half"
    );
    assert!(
        label(cx, window, "folder-project").ends_with(branch),
        "the whole branch is the segment's accessible name"
    );
}

// Every field and segmented control spans the form's column and is the form's one height.
#[gpui::test]
fn the_new_thread_controls_share_one_spine_and_one_height(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    let branch = "feature/a-rather-long-branch-name-that-will-not-fit-in-half-the-column";
    git(&repo, &["checkout", "-q", "-b", branch]);
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    open_fold(cx, window);
    set_program(cx, window, &kagan, "claude");
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "run-as-segments"));

    let (column_x, _, column_width, _) = bounds(cx, window, "start-fields").unwrap();
    // The name spans the column; the fold labels a control in an 80-point column. The search and
    // its card float over the page, so they are not part of the column's spine.
    let (title_x, _, title_width, _) = bounds(cx, window, "start-title").unwrap();
    assert!(
        (title_x - column_x).abs() < 0.5,
        "the name starts at {title_x}"
    );
    assert!(
        (title_x + title_width - (column_x + column_width)).abs() < 0.5,
        "the name ends at {}, not {}",
        title_x + title_width,
        column_x + column_width
    );
    let indent = crate::design::FORM_LABEL
        + cx.update(|cx| crate::theme::space(crate::theme::SpaceStep::Md, cx));
    for id in ["folder-segments", "run-as-segments", "branch-from"] {
        let (x, _, width, _) = bounds(cx, window, id).unwrap();
        assert!(
            (x - (column_x + indent)).abs() < 0.5,
            "{id} starts at {x}, not {}",
            column_x + indent
        );
        assert!(
            (x + width - (column_x + column_width)).abs() < 0.5,
            "{id} ends at {}, not {}",
            x + width,
            column_x + column_width
        );
    }
    // The column is centred in the centre panel.
    let (center_x, _, center_width, _) = bounds(cx, window, "center").unwrap();
    assert!(
        ((column_x + column_width / 2.) - (center_x + center_width / 2.)).abs() < 0.5,
        "column centre {} vs panel centre {}",
        column_x + column_width / 2.,
        center_x + center_width / 2.
    );
    for id in [
        "folder-segments",
        "run-as-segments",
        "branch-from",
        "start-cancel",
        "start",
    ] {
        let (_, _, _, height) = bounds(cx, window, id).unwrap();
        assert!((height - 32.).abs() < 0.5, "{id} is {height} high, not 32");
    }
    let (cancel_x, _, cancel_width, _) = bounds(cx, window, "start-cancel").unwrap();
    let (start_x, _, start_width, _) = bounds(cx, window, "start").unwrap();
    assert!(
        (start_x - (cancel_x + cancel_width) - 8.).abs() < 0.5,
        "{start_x} vs {}",
        cancel_x + cancel_width
    );
    assert!(
        (start_x + start_width - (column_x + column_width)).abs() < 0.5,
        "{} vs {}",
        start_x + start_width,
        column_x + column_width
    );
    // Each half of a choice is the same width, wide enough to read. This runs before the program
    // card opens: opening it ends the custom command, so `Run as` is drawn only while that is the
    // choice.
    for (left, right) in [
        ("folder-project-button", "folder-worktree-button"),
        ("run-as-terminal-button", "run-as-chat-button"),
    ] {
        let left_width = drawn_width(cx, window, left);
        let right_width = drawn_width(cx, window, right);
        assert!(
            (left_width - right_width).abs() < 0.5,
            "{left} is {left_width} wide, {right} is {right_width}"
        );
        assert!(
            left_width >= 96. - 0.5,
            "{left} is {left_width} wide, under 96"
        );
    }
    the_seals_and_custom_command_share_that_form(cx, window);
    long_branch_fits_in_its_half(cx, window, branch);
    assert_eq!(cx.update(|cx| cx.theme().radius), px(8.));
    the_ask_shares_the_column(cx, window, column_x, column_width);
}

// The seals are round 48-point seals, and Custom command ends the card under them.
fn the_seals_and_custom_command_share_that_form(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let (_, _, seal_width, seal_height) = bounds(cx, window, "program-claude").unwrap();
    assert!(
        (seal_height - 48.).abs() < 0.5 && (seal_width - 48.).abs() < 0.5,
        "a seal is {seal_width} by {seal_height}, not 48"
    );
    let (_, _, name_width, _) = bounds(cx, window, "program-name-claude").unwrap();
    assert!(
        name_width >= 80.,
        "a program cell was {name_width} wide, under 80"
    );
    crate::tests::app::picker::open_programs(cx, window);
    let (_, _, _, list_bottom) = bounds(cx, window, "program-list").unwrap();
    let (_, custom_y, _, custom_height) = bounds(cx, window, "custom-command-toggle").unwrap();
    assert!(
        custom_y >= list_bottom - 0.5,
        "Custom command follows the list: {custom_y} against {list_bottom}"
    );
    assert!(
        (custom_height - 28.).abs() < 0.5,
        "Custom command is {custom_height} high, not 28"
    );
}

// The plugin ask is a field of the same form: the column's width, the one-row height.
fn the_ask_shares_the_column(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    column_x: f32,
    column_width: f32,
) {
    start_plugin(cx);
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    let (ask_x, _, ask_width, ask_height) = bounds(cx, window, "plugin-ask").unwrap();
    assert!((ask_x - column_x).abs() < 0.5, "the ask starts at {ask_x}");
    assert!(
        (ask_width - column_width).abs() < 0.5,
        "the ask is {ask_width} wide, not {column_width}"
    );
    assert!(
        (ask_height - 32.).abs() < 0.5,
        "the ask is {ask_height} high, not 32"
    );
}

// The fold's door opens the controls, and each control it changes rewrites the sentence it stands
// for.
#[gpui::test]
fn the_fold_opens_and_its_controls_change_the_sentence(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_repo, project) = committed_repo(cx, data.path());
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    open_fold(cx, window);
    set_program(cx, window, &kagan, "claude");
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "run-as-segments"));
    assert_eq!(
        label(cx, window, "start-summary"),
        "Chat · new worktree from main"
    );
    assert_eq!(label(cx, window, "start-change"), "Done");
    click(cx, window, "folder-project");
    wait_until(cx, |cx| {
        label(cx, window, "start-summary").ends_with("project folder")
    });
    click(cx, window, "run-as-terminal");
    wait_until(cx, |cx| {
        label(cx, window, "start-summary").starts_with("Terminal")
    });
    // The door folds the controls away, and the sentence keeps saying where the run writes.
    scroll_form_to_start(cx, window);
    click(cx, window, "start-change");
    wait_until(cx, |cx| !shows(cx, window, "folder-segments"));
    assert_eq!(label(cx, window, "start-change"), "Change");
    assert_eq!(
        label(cx, window, "start-summary"),
        "Terminal · project folder"
    );
}

// Q1: a project with no commit has no worktree to start, so the sentence names the folder.
#[cfg(unix)]
#[gpui::test]
fn a_project_with_no_commit_says_the_run_stays_in_the_project_folder(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["aider"]);
    start_in_plain_folder(cx, window, data.path());
    let sentence = label(cx, window, "start-summary");
    assert!(sentence.ends_with("project folder"), "{sentence}");
    assert!(!sentence.contains("new worktree"), "{sentence}");
}

// B2: a folder that is not a choice still leaves the program's own choice reachable.
#[cfg(unix)]
#[gpui::test]
fn a_folder_without_a_choice_still_offers_run_as(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["claude"]);
    start_in_plain_folder(cx, window, data.path());
    assert_eq!(label(cx, window, "start-summary"), "Chat · project folder");
    assert!(shows(cx, window, "start-change"));
    open_change(cx, window);
    wait_until(cx, |cx| shows(cx, window, "run-as-terminal"));
    click(cx, window, "run-as-terminal");
    wait_until(cx, |cx| {
        label(cx, window, "start-summary") == "Terminal · project folder"
    });
}

// B2: a Personal folder has no folder choice, and still leaves `Run as` reachable.
#[cfg(unix)]
#[gpui::test]
fn a_personal_folder_still_offers_run_as(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["claude"]);
    click(cx, window, "setup-guide-dismiss");
    click(cx, window, "new-personal-thread");
    wait_until(cx, |cx| shows(cx, window, "program-claude"));
    assert_eq!(
        label(cx, window, "start-summary"),
        "Chat · your Personal folder"
    );
    assert!(shows(cx, window, "start-change"));
    open_change(cx, window);
    wait_until(cx, |cx| shows(cx, window, "run-as-terminal"));
    click(cx, window, "run-as-terminal");
    wait_until(cx, |cx| {
        label(cx, window, "start-summary") == "Terminal · your Personal folder"
    });
}

// B2: an ended thread's folder is fixed, and still leaves `Run as` reachable.
#[cfg(unix)]
#[gpui::test]
fn an_ended_threads_folder_still_offers_run_as(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(cx, data.path(), &["claude"]);
    let _ended = end_shell_thread(cx, window);
    click(cx, window, "new-thread-here");
    wait_until(cx, |cx| shows(cx, window, "program-claude"));
    let sentence = label(cx, window, "start-summary");
    assert!(sentence.starts_with("Chat · runs in "), "{sentence}");
    assert!(shows(cx, window, "start-change"));
    open_change(cx, window);
    wait_until(cx, |cx| shows(cx, window, "run-as-terminal"));
    click(cx, window, "run-as-terminal");
    wait_until(cx, |cx| {
        label(cx, window, "start-summary").starts_with("Terminal · runs in ")
    });
}

// A project whose name runs past the column: the heading keeps one line and cuts the project,
// and the whole heading stays inside the column.
#[gpui::test]
fn a_long_project_name_keeps_the_heading_in_its_column(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let folder = data
        .path()
        .join("a-project-whose-name-is-far-longer-than-the-form-column-can-hold-on-one-line");
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| shows(cx, window, "start-prompt"));
    cx.simulate_window_resize(window, size(px(528.), px(720.)));
    cx.run_until_parked();
    let (column_x, _, column_width, _) = bounds(cx, window, "start-fields").unwrap();
    let (x, _, width, _) = bounds(cx, window, "start-prompt").unwrap();
    assert!(
        x >= column_x - 0.5 && x + width <= column_x + column_width + 0.5,
        "the heading {x}..{} leaves the column {column_x}..{}",
        x + width,
        column_x + column_width
    );
    assert!(
        label(cx, window, "start-prompt").starts_with("New thread in "),
        "the heading keeps the whole project in its name"
    );
}

// The default window is the screen the person opens: the whole calm form, its seal row and Start,
// sits in view without scrolling.
#[cfg(unix)]
#[gpui::test]
fn the_calm_form_fits_the_default_window_with_no_scroll(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    fixture_programs(
        cx,
        data.path(),
        &[
            "codex", "agy", "aider", "opencode", "grok", "kimi", "amp", "copilot",
        ],
    );
    let (_repo, project) = committed_repo(cx, data.path());
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| shows(cx, window, "program-codex"));
    let (_, fields_y, _, fields_height) = bounds(cx, window, "start-fields").unwrap();
    let (_, _, mark_width, mark_height) = bounds(cx, window, "start-mark").unwrap();
    assert!((mark_width - 84.).abs() < 0.5 && (mark_height - 84.).abs() < 0.5);
    assert_eq!(
        crate::tests::kagan::role_of(cx, window, "start-mark"),
        None,
        "the mark is decoration and takes no role"
    );
    assert_eq!(
        crate::tests::kagan::focused_of(cx, window, "start-mark"),
        None,
        "the mark takes no focus"
    );
    for id in [
        "start-mark",
        "start-prompt",
        "start-title",
        "program-row",
        "start-summary",
        "start",
    ] {
        let (_, y, _, height) = bounds(cx, window, id).unwrap();
        assert!(
            y >= fields_y && y + height <= fields_y + fields_height,
            "{id} is cut by the screen: {y}..{} outside {fields_y}..{}",
            y + height,
            fields_y + fields_height
        );
    }
    // The fold's controls open where they are and scroll into view as one page.
    scroll_fold_into_view(cx, window);
}

// The ask adds its field to the form, so the folder it sends the thread to is still one door away
// at the default window, where the person picks the project the plugin runs in.
#[cfg(unix)]
#[gpui::test]
fn the_plugin_ask_keeps_the_folder_one_door_away(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_repo, project) = committed_repo(cx, data.path());
    // Run as is drawn only for a program that answers ACP, so this test installs one instead of
    // reading whatever agent the machine happens to have.
    fixture_programs(cx, data.path(), &["claude"]);
    cx.simulate_window_resize(window, size(px(1120.), px(720.)));
    cx.run_until_parked();
    start_plugin(cx);
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    click(cx, window, &format!("project-{}", project.id.0));
    wait_until(cx, |cx| {
        label(cx, window, "start-prompt") == format!("New plugin in {}", project.name)
    });
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    scroll_fold_into_view(cx, window);
}

/// The drawn width of a kit control, in points.
fn drawn_width(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> f32 {
    cx.update_window(window, |_, window, _| {
        let element = kg_kit::base::test_support::find(window, &[], &ElementId::Name(name.into()))
            .unwrap_or_else(|| panic!("{name} is not drawn"));
        f32::from(element.bounds().size.width)
    })
    .unwrap()
}

/// Whether the element named `name` has focus.
pub(in crate::tests) fn choice_focused(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> Option<bool> {
    cx.update_window(window, |_, window, _| {
        kg_kit::base::test_support::find(window, &[], &ElementId::Name(name.to_owned().into()))
            .and_then(|element| element.focused())
    })
    .unwrap()
}

/// Presses and releases a key the way the platform does: key down, then key up. A button
/// clicks from the key up, so a key down alone does nothing.
pub(in crate::tests) fn press_key(cx: &mut TestAppContext, window: AnyWindowHandle, key: &str) {
    cx.update_window(window, |_, window, cx| super::dispatch_key(window, cx, key))
        .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn the_folder_choices_are_named_and_show_which_one_a_start_uses(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_repo, project) = committed_repo(cx, data.path());
    click(cx, window, &format!("project-new-{}", project.id.0));
    open_fold(cx, window);
    scroll_form_to_end(cx, window);
    wait_until(cx, |cx| shows(cx, window, "folder-project"));
    assert!(
        label(cx, window, "folder-project").starts_with("Project folder · "),
        "the Project folder half names the branch"
    );
    assert_eq!(label(cx, window, "folder-worktree"), "New worktree");
    assert!(label(cx, window, "branch-from").starts_with("Branch from: "));
    assert_eq!(selected_of(cx, window, "folder-worktree"), Some(true));
    assert_eq!(selected_of(cx, window, "folder-project"), Some(false));
    assert!(shows(cx, window, "worktree-hint"));
    assert_eq!(selected_of(cx, window, "folder-worktree"), Some(true));
    click(cx, window, "folder-project");
    wait_until(cx, |cx| {
        selected_of(cx, window, "folder-project") == Some(true)
    });
    assert_eq!(selected_of(cx, window, "folder-worktree"), Some(false));
    assert_eq!(selected_of(cx, window, "folder-worktree"), Some(false));
    assert_eq!(selected_of(cx, window, "folder-project"), Some(true));
}

#[gpui::test]
fn the_folder_choice_takes_the_keyboard(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (repo, project) = committed_repo(cx, data.path());
    focus_folder_choice(cx, window, &project.id);
    assert_eq!(
        crate::tests::kagan::focused_of(cx, window, "folder-project"),
        Some(true),
        "tab reaches the Project folder choice"
    );
    press_key(cx, window, "enter");
    assert_eq!(selected_of(cx, window, "folder-project"), Some(true));
    set_program(cx, window, &kagan, shell());
    click(cx, window, "start");
    wait_until(cx, |cx| shown(cx, &kagan).is_some());
    let started = shown(cx, &kagan).unwrap();
    let environment = environment_of(cx, &started);
    assert_eq!(environment.provider, EnvironmentProvider::Project);
    assert_eq!(environment.path, dunce::canonicalize(&repo).unwrap());
}
