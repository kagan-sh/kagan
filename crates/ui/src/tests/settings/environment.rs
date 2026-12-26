#[cfg(unix)]
use gpui::Role;
use gpui::{AppContext as _, TestAppContext};
use kg_core::Workspace;
use kg_domain::{
    EnvOp, Op, OpError, OpResult, ProjectId, ProjectOp, SettingsOp, UI_PERSON_ONLY, UiOp,
};

use crate::kagan::screen_read;
#[cfg(unix)]
use crate::tests::kagan::role_of;
use crate::tests::kagan::{
    add_project, click, label, open, open_settings, present, selected_of, shows, ui, wait_until,
};

fn names(cx: &mut TestAppContext, project: Option<&str>) -> Vec<String> {
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Env(EnvOp::List {
                project_id: project.map(|id| ProjectId(id.into())),
            }),
            cx,
        )
    });
    match cx.foreground_executor().block_test(task).unwrap() {
        OpResult::Variables(names) => names,
        other => panic!("{other:?}"),
    }
}

fn snapshot(cx: &mut TestAppContext) -> String {
    let task =
        cx.update(|cx| Workspace::dispatch(Op::Ui(kg_domain::UiOp::Snapshot { window: 0 }), cx));
    cx.run_until_parked();
    serde_json::to_string(&cx.foreground_executor().block_test(task).unwrap()).unwrap()
}

#[gpui::test]
fn a_variable_set_in_general_is_listed_by_name_and_its_value_never_shown(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    cx.run_until_parked();
    open_settings(cx, window);
    cx.run_until_parked();
    click(cx, window, "env-name");
    cx.simulate_input(window, "TEST_TOKEN");
    click(cx, window, "env-value");
    cx.simulate_input(window, "sk-ui-5e2b");
    click(cx, window, "env-save");
    wait_until(cx, |cx| names(cx, None) == ["TEST_TOKEN"]);
    assert!(present(cx, window, "env-remove-TEST_TOKEN"));
    assert!(!snapshot(cx).contains("sk-ui-5e2b"));
    let kept = std::fs::read_to_string(data.path().join("environment.json")).unwrap();
    assert!(kept.contains("sk-ui-5e2b"));

    click(cx, window, "env-remove-TEST_TOKEN");
    wait_until(cx, |cx| names(cx, None).is_empty());
}

#[gpui::test]
fn kg_ui_cannot_save_or_remove_an_environment_variable(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    cx.run_until_parked();
    open_settings(cx, window);
    cx.run_until_parked();
    let click_op = |element_id: &str| UiOp::Click {
        element_id: element_id.into(),
        within: None,
        window: 0,
    };
    ui(cx, click_op("env-name")).unwrap();
    ui(
        cx,
        UiOp::Type {
            text: "PROBE_VAR".into(),
            window: 0,
        },
    )
    .unwrap();
    ui(cx, click_op("env-value")).unwrap();
    ui(
        cx,
        UiOp::Type {
            text: "from-agent".into(),
            window: 0,
        },
    )
    .unwrap();
    let saved = ui(cx, click_op("env-save"));
    assert!(
        matches!(saved, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY),
        "{saved:?}"
    );
    cx.run_until_parked();
    assert!(names(cx, None).is_empty());
    assert!(!data.path().join("environment.json").exists());

    // The same fields, saved by a person, still work.
    click(cx, window, "env-save");
    wait_until(cx, |cx| names(cx, None) == ["PROBE_VAR"]);

    let removed = ui(cx, click_op("env-remove-PROBE_VAR"));
    assert!(
        matches!(removed, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY),
        "{removed:?}"
    );
    cx.run_until_parked();
    assert_eq!(names(cx, None), ["PROBE_VAR"]);

    click(cx, window, "env-remove-PROBE_VAR");
    wait_until(cx, |cx| names(cx, None).is_empty());
}

#[gpui::test]
fn a_project_page_sets_its_own_variables_and_leaves_the_global_ones(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Settings(SettingsOp::Project {
                id: ProjectId("prj_kagan".into()),
            }),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    assert!(present(cx, window, "project-settings-close"));
    click(cx, window, "env-name");
    cx.simulate_input(window, "TEST_PROJECT");
    click(cx, window, "env-value");
    cx.simulate_input(window, "project-value");
    click(cx, window, "env-save");
    wait_until(cx, |cx| names(cx, Some("prj_kagan")) == ["TEST_PROJECT"]);
    assert!(names(cx, None).is_empty());

    click(cx, window, "project-settings-close");
    cx.run_until_parked();
    assert!(!present(cx, window, "project-settings-close"));
}

fn open_project_page(cx: &mut TestAppContext) {
    open_project_page_id(cx, &ProjectId("prj_kagan".into()));
}

fn open_project_page_id(cx: &mut TestAppContext, id: &ProjectId) {
    cx.update(|cx| Workspace::dispatch(Op::Settings(SettingsOp::Project { id: id.clone() }), cx))
        .detach();
    cx.run_until_parked();
}

#[gpui::test]
fn switching_project_pages_returns_to_settings_with_its_center_focus(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let folder = data.path().join("second-project");
    std::fs::create_dir_all(&folder).unwrap();
    let second = add_project(cx, &folder);
    cx.run_until_parked();
    open_settings(cx, window);
    cx.run_until_parked();
    let settings_focus = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &gpui::ElementId::Name("settings-sections".into()))
                .and_then(|element| element.focus)
        })
        .unwrap()
        .expect("the settings list carries a focus handle");
    open_project_page(cx);
    assert!(present(cx, window, "project-settings-close"));
    open_project_page_id(cx, &second.id);
    assert!(present(cx, window, "project-settings-close"));
    assert!(
        cx.update(|cx| screen_read::center_focus_is(kagan.read(cx), &settings_focus)),
        "switching project pages overwrote the Settings center focus"
    );
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(shows(cx, window, "settings-page"));
    assert!(
        !present(cx, window, "project-settings-close"),
        "closing the second project page left it drawn"
    );
}

#[gpui::test]
fn escape_leaves_the_project_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_project_page(cx);
    assert!(present(cx, window, "project-settings-close"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!present(cx, window, "project-settings-close"));
}

#[gpui::test]
fn a_stored_program_that_is_not_installed_is_named_on_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Project(ProjectOp::SetProgram {
                id: ProjectId("prj_kagan".into()),
                program: Some("gone-tool --fast".into()),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    open_project_page(cx);
    assert!(present(cx, window, "project-program-missing"));
    assert_eq!(
        label(cx, window, "project-program-choice"),
        "gone-tool --fast"
    );
    assert!(
        !present(cx, window, "project-program-menu-first"),
        "the choices stay in the menu until it opens"
    );
    click(cx, window, "project-program-choice");
    wait_until(cx, |cx| present(cx, window, "project-program-menu-first"));
    assert_eq!(
        selected_of(cx, window, "project-program-menu-first"),
        Some(false),
        "First installed clears the stored program, so it is not the current choice"
    );
    click(cx, window, "project-program-menu-first");
    wait_until(cx, |cx| !present(cx, window, "project-program-missing"));
    assert_eq!(
        label(cx, window, "project-program-choice"),
        "First installed"
    );
}

#[cfg(unix)]
#[gpui::test]
fn the_program_menu_shows_the_choice_and_first_installed_clears_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    crate::tests::app::picker::fixture_programs(cx, data.path(), &["codex", "agy"]);
    open_project_page(cx);
    assert_eq!(
        label(cx, window, "project-program-choice"),
        "First installed"
    );
    assert!(!present(cx, window, "project-program-menu-codex"));
    click(cx, window, "project-program-choice");
    wait_until(cx, |cx| shows(cx, window, "project-program-menu-codex"));
    assert!(shows(cx, window, "project-program-menu-agy"));
    assert_eq!(
        role_of(cx, window, "project-program-menu-codex"),
        Some(Role::MenuItem)
    );
    assert_eq!(
        selected_of(cx, window, "project-program-menu-first"),
        Some(true)
    );
    click(cx, window, "project-program-menu-codex");
    wait_until(cx, |cx| stored_program(cx).as_deref() == Some("codex"));
    assert_eq!(label(cx, window, "project-program-choice"), "Codex");
    assert!(!present(cx, window, "project-program-menu-codex"));
    click(cx, window, "project-program-choice");
    wait_until(cx, |cx| shows(cx, window, "project-program-menu-first"));
    assert_eq!(
        selected_of(cx, window, "project-program-menu-codex"),
        Some(true)
    );
    click(cx, window, "project-program-menu-first");
    wait_until(cx, |cx| stored_program(cx).is_none());
    assert_eq!(
        label(cx, window, "project-program-choice"),
        "First installed"
    );
}

#[cfg(unix)]
fn stored_program(cx: &mut TestAppContext) -> Option<String> {
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Project(ProjectOp::Get {
                id: ProjectId("prj_kagan".into()),
            }),
            cx,
        )
    });
    match cx.foreground_executor().block_test(task).unwrap() {
        OpResult::Project(project) => project.program,
        other => panic!("{other:?}"),
    }
}

#[gpui::test]
fn a_variable_set_elsewhere_is_listed_while_settings_is_open(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    cx.run_until_parked();
    let set = cx.update(|cx| {
        Workspace::dispatch(
            Op::Env(EnvOp::Set {
                name: "CLI_ONLY".into(),
                project_id: None,
                value: Some("1".into()),
                thread_id: None,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(set).unwrap();
    wait_until(cx, |cx| present(cx, window, "env-remove-CLI_ONLY"));
}

#[gpui::test]
fn a_hand_edited_variables_file_shows_when_settings_opens(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    std::fs::write(
        data.path().join("environment.json"),
        r#"{"global":{"HAND_EDITED":"x"}}"#,
    )
    .unwrap();
    open_settings(cx, window);
    click(cx, window, "settings-section-general");
    wait_until(cx, |cx| present(cx, window, "env-remove-HAND_EDITED"));
}
