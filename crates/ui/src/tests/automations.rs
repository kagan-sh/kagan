use std::time::Duration;

use gpui_kit::TestAppContext;
use kg_core::Workspace;
use kg_domain::{
    Automation, AutomationOp, AutomationTime, EnvironmentSpec, Link, Op, OpResult, OptionChoice,
    ProjectBranch, ProjectId, ProjectOp,
};

use crate::tests::kagan::{
    bounds_of, chord, click, focused_name, focused_of, label, open, present, run_shell,
    selected_of, thread_record, value_of, visible_of, wait_until,
};

fn program() -> &'static str {
    if cfg!(windows) { "cmd.exe" } else { "/bin/sh" }
}

fn add_project(cx: &mut TestAppContext, path: &std::path::Path) -> ProjectId {
    std::fs::create_dir_all(path).unwrap();
    let task = cx.update(|cx| {
        Workspace::dispatch(
            Op::Project(ProjectOp::Add {
                path: path.to_path_buf(),
            }),
            cx,
        )
    });
    match cx.foreground_executor().block_test(task).unwrap() {
        OpResult::Project(project) => project.id,
        other => panic!("{other:?}"),
    }
}

fn add(project: &ProjectId, name: &str, every: u16) -> Op {
    Op::Automation(AutomationOp::Add {
        name: name.into(),
        body: "ping".into(),
        project_id: project.clone(),
        program: program().into(),
        link: Link::Terminal,
        every: Some(every),
        daily: None,
        weekdays: None,
        cron: None,
        in_minutes: None,
        environment: EnvironmentSpec::ProjectDefault,
        options: Vec::new(),
    })
}

fn add_once(project: &ProjectId, name: &str, program: &str, in_minutes: u16) -> Op {
    Op::Automation(AutomationOp::Add {
        name: name.into(),
        body: "ping".into(),
        project_id: project.clone(),
        program: program.into(),
        link: Link::Terminal,
        every: None,
        daily: None,
        weekdays: None,
        cron: None,
        in_minutes: Some(in_minutes),
        environment: EnvironmentSpec::ProjectDefault,
        options: Vec::new(),
    })
}

fn add_in(project: &ProjectId, name: &str, environment: EnvironmentSpec) -> Op {
    let mut op = add(project, name, 60);
    if let Op::Automation(AutomationOp::Add {
        environment: chosen,
        ..
    }) = &mut op
    {
        *chosen = environment;
    }
    op
}

fn add_chat(project: &ProjectId, name: &str, options: Vec<OptionChoice>) -> Op {
    let mut op = add(project, name, 60);
    if let Op::Automation(AutomationOp::Add {
        program,
        link,
        options: chosen,
        ..
    }) = &mut op
    {
        *program = "claude".into();
        *link = Link::Acp;
        *chosen = options;
    }
    op
}

fn replace_into(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle, id: &str, text: &str) {
    click(cx, window, id);
    cx.simulate_keystrokes(window, "secondary-a");
    cx.simulate_input(window, text);
    cx.run_until_parked();
}

fn rows(cx: &mut TestAppContext) -> Vec<Automation> {
    let task = cx.update(|cx| {
        Workspace::dispatch(Op::Automation(AutomationOp::List { project_id: None }), cx)
    });
    match cx.foreground_executor().block_test(task).unwrap() {
        OpResult::Automations(rows) => rows,
        other => panic!("{other:?}"),
    }
}

fn open_page(cx: &mut TestAppContext, project: Option<ProjectId>) {
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Automation(AutomationOp::Open {
                project_id: project,
            }),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    cx.run_until_parked();
}

fn type_into(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle, id: &str, text: &str) {
    click(cx, window, id);
    cx.simulate_input(window, text);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_page_lists_three_automations_with_their_next_run_and_last_result(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    let project = ProjectId("prj_kagan".into());
    for (name, every) in [("Morning", 15), ("Lunch", 30), ("Evening", 60)] {
        cx.update(|cx| Workspace::dispatch(add(&project, name, every), cx))
            .detach();
    }
    cx.run_until_parked();
    open_page(cx, None);
    assert!(
        present(cx, window, "automations-scrollbar"),
        "kg ui cannot see the page's scrollbar"
    );
    let saved = rows(cx);
    assert_eq!(saved.len(), 3);
    for automation in &saved {
        let id = format!("automation-{}", automation.id);
        assert_eq!(label(cx, window, &id), automation.name);
        assert!(
            value_of(cx, window, &format!("automation-next-{}", automation.id))
                .unwrap_or_default()
                .starts_with("Next"),
            "the next run is named"
        );
        assert_eq!(
            value_of(cx, window, &format!("automation-last-{}", automation.id)).as_deref(),
            Some("No run yet")
        );
    }
    assert!(present(cx, window, "automation-new"));
}

#[gpui_kit::test]
fn the_form_saves_a_daily_automation_in_the_chosen_folder(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    assert!(present(cx, window, "automation-name"), "the form opens");
    type_into(cx, window, "automation-name", "Morning");
    type_into(cx, window, "automation-text", "ping");
    type_into(cx, window, "automation-program", program());
    click(cx, window, "automation-save");
    wait_until(cx, |cx| rows(cx).len() == 1);
    let row = rows(cx).remove(0);
    assert_eq!(row.name, "Morning");
    assert_eq!(row.body, "ping");
    assert_eq!(row.program, program());
    assert_eq!(row.time, AutomationTime::Daily { hour: 9, minute: 0 });
    assert_eq!(row.environment, EnvironmentSpec::ProjectDefault);
    assert!(!present(cx, window, "automation-name"), "the form closes");
    assert_eq!(
        label(cx, window, &format!("automation-{}", row.id)),
        "Morning"
    );
}

#[gpui_kit::test]
fn a_save_without_a_name_says_so_and_keeps_the_form(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    click(cx, window, "automation-save");
    cx.run_until_parked();
    let note = value_of(cx, window, "automation-note").unwrap_or_default();
    assert!(note.contains("needs a name"), "{note}");
    assert!(present(cx, window, "automation-name"));
    assert!(rows(cx).is_empty());
}

#[gpui_kit::test]
fn escape_closes_the_form_and_then_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    assert!(present(cx, window, "automation-name"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!present(cx, window, "automation-name"), "the form closes");
    assert!(present(cx, window, "automations-close"), "the page stays");
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!present(cx, window, "automations-close"), "the page closes");
}

#[gpui_kit::test]
fn run_now_records_a_run_and_open_reaches_its_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-run-{id}"));
    wait_until(cx, |cx| !rows(cx)[0].runs.is_empty());
    let run = rows(cx)[0].runs[0].clone();
    assert!(run.manual);
    click(cx, window, &format!("automation-history-{id}"));
    cx.run_until_parked();
    click(cx, window, &format!("automation-open-{}", run.thread_id));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(run.thread_id.clone())
    });
}

#[gpui_kit::test]
fn the_thread_menu_starts_a_new_automation_from_that_threads_setup(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let thread = thread_record(cx, &id);
    cx.simulate_keystrokes(window, &chord("ThreadActions"));
    cx.run_until_parked();
    click(cx, window, "thread-new-automation");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "automation-name").as_deref(),
        Some(thread.title.as_str())
    );
    assert_eq!(
        value_of(cx, window, "automation-program").as_deref(),
        Some(thread.provider.as_str())
    );
    assert_eq!(
        value_of(cx, window, "automation-folder").as_deref(),
        Some("This thread's folder")
    );
}

#[gpui_kit::test]
fn the_project_default_program_fills_the_program_field(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Project(ProjectOp::SetProgram {
                id: ProjectId("prj_kagan".into()),
                program: Some(program().into()),
            }),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    assert_eq!(
        value_of(cx, window, "automation-program").as_deref(),
        Some(program())
    );
}

// The window cannot be resized offscreen without OS input, so narrow is a test: every control the
// page and its form draw stays inside the narrowest window the app allows.
#[gpui_kit::test]
fn the_page_and_its_form_fit_the_narrowest_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(528.), gpui_kit::px(720.)),
    );
    cx.run_until_parked();
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    for id in [
        "automation-name",
        "automation-text",
        "automation-program",
        "automation-when",
        "automation-folder",
        "automation-project",
        "automation-save",
        "automation-cancel",
    ] {
        let bounds = crate::tests::kagan::bounds_of(cx, window, id);
        assert!(
            bounds.right() <= gpui_kit::px(528.5),
            "{id} leaves the window at 528: {bounds:?}"
        );
    }
    // The fields scroll, so only the pinned commit pair must stay inside the window.
    for id in ["automation-save", "automation-cancel"] {
        let bounds = crate::tests::kagan::bounds_of(cx, window, id);
        assert!(
            bounds.origin.y >= gpui_kit::px(0.) && bounds.bottom() <= gpui_kit::px(720.5),
            "{id} is outside the 720-point window: {bounds:?}"
        );
    }
    click(cx, window, "automation-cancel");
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 90), cx))
        .detach();
    cx.run_until_parked();
    let id = rows(cx)[0].id.clone();
    for control in ["run", "pause", "history", "edit", "delete"] {
        let bounds =
            crate::tests::kagan::bounds_of(cx, window, &format!("automation-{control}-{id}"));
        assert!(
            bounds.right() <= gpui_kit::px(528.5),
            "{control} leaves the window at 528: {bounds:?}"
        );
    }
}

#[gpui_kit::test]
fn the_shortcut_opens_the_page_and_its_rail_icon_does_too(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("OpenAutomations"));
    cx.run_until_parked();
    assert!(
        present(cx, window, "automations-close"),
        "the shortcut opened the page"
    );
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        !present(cx, window, "automations-close"),
        "Escape closed the page"
    );
    click(cx, window, "automations-rail");
    cx.run_until_parked();
    assert!(
        present(cx, window, "automations-close"),
        "the rail icon opened the page"
    );
    assert_eq!(selected_of(cx, window, "automations-rail"), Some(true));
    assert_eq!(
        selected_of(cx, window, "threads-home"),
        Some(false),
        "only one rail icon is selected"
    );
}

#[cfg(unix)]
fn add_program(project: &ProjectId, name: &str, program: &str, every: u16) -> Op {
    let mut op = add(project, name, every);
    if let Op::Automation(AutomationOp::Add {
        program: chosen, ..
    }) = &mut op
    {
        *chosen = program.into();
    }
    op
}

#[gpui_kit::test]
fn the_page_starts_on_close_and_returns_to_it_after_a_save_or_escape(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_page(cx, None);
    assert_eq!(
        focused_of(cx, window, "automations-close"),
        Some(true),
        "the page opens on its Close control"
    );
    click(cx, window, "automation-new");
    assert_eq!(focused_of(cx, window, "automation-name"), Some(true));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        !present(cx, window, "automation-name"),
        "Escape closes the form"
    );
    assert_eq!(
        focused_of(cx, window, "automations-close"),
        Some(true),
        "Escape gives the keyboard back to Close"
    );
    click(cx, window, "automation-new");
    type_into(cx, window, "automation-name", "Morning");
    type_into(cx, window, "automation-text", "ping");
    click(cx, window, "automation-save");
    wait_until(cx, |cx| rows(cx).len() == 1);
    assert_eq!(
        focused_of(cx, window, "automations-close"),
        Some(true),
        "a successful Save gives the keyboard back to Close"
    );
}

#[gpui_kit::test]
fn an_edit_that_leaves_the_time_alone_keeps_a_one_time_instant(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| {
        Workspace::dispatch(
            add_once(&ProjectId("prj_kagan".into()), "One shot", program(), 45),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    // Opened later, so only the stored instant keeps the run at the saved minute.
    cx.executor()
        .advance_clock(Duration::from_mins(5) + Duration::from_secs(31));
    let before = rows(cx).remove(0);
    open_page(cx, None);
    click(cx, window, &format!("automation-edit-{}", before.id));
    assert_eq!(
        value_of(cx, window, "automation-when").as_deref(),
        Some("40"),
        "the form shows how long is left"
    );
    click(cx, window, "automation-save");
    wait_until(cx, |cx| {
        rows(cx).len() == 1 && rows(cx)[0].time == before.time
    });
    let after = rows(cx).remove(0);
    assert_eq!(after.time, before.time, "the stored instant is kept");
    assert_eq!(after.next_at, before.next_at, "the next run does not move");
}

#[gpui_kit::test]
fn an_edit_hides_the_project_and_keeps_the_stored_folder(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    let kept = EnvironmentSpec::ProjectOn {
        branch: ProjectBranch::Checkout {
            name: "work".into(),
        },
    };
    cx.update(|cx| {
        Workspace::dispatch(
            add_in(&ProjectId("prj_kagan".into()), "Morning", kept.clone()),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    let id = rows(cx)[0].id.clone();
    open_page(cx, None);
    click(cx, window, &format!("automation-edit-{id}"));
    assert!(
        !present(cx, window, "automation-project"),
        "an edit keeps the project, so the menu is not drawn"
    );
    assert_eq!(
        value_of(cx, window, "automation-folder").as_deref(),
        Some("Project folder on a branch")
    );
    click(cx, window, "automation-save");
    wait_until(cx, |cx| rows(cx)[0].environment == kept);
    assert_eq!(rows(cx)[0].environment, kept);
}

#[gpui_kit::test]
fn switching_a_chat_automation_to_a_shell_drops_its_options(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    let options = vec![OptionChoice {
        id: "model".into(),
        value: "opus".into(),
    }];
    cx.update(|cx| {
        Workspace::dispatch(
            add_chat(&ProjectId("prj_kagan".into()), "Morning", options),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    let saved = rows(cx).remove(0);
    assert_eq!(saved.options.len(), 1, "the chat automation took options");
    open_page(cx, None);
    click(cx, window, &format!("automation-edit-{}", saved.id));
    replace_into(cx, window, "automation-program", program());
    click(cx, window, "automation-save");
    wait_until(cx, |cx| rows(cx)[0].link == Link::Terminal);
    let saved = rows(cx).remove(0);
    assert!(
        saved.options.is_empty(),
        "a terminal program keeps no agent options"
    );
}

#[gpui_kit::test]
fn a_start_that_failed_says_why_on_its_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| {
        Workspace::dispatch(
            add_once(
                &ProjectId("prj_kagan".into()),
                "Missing",
                "kg-no-such-program",
                1,
            ),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    cx.executor()
        .advance_clock(Duration::from_mins(1) + Duration::from_secs(2));
    wait_until(cx, |cx| rows(cx)[0].last_error.is_some());
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    let shown = value_of(cx, window, &format!("automation-last-{id}")).unwrap_or_default();
    assert!(shown.starts_with("Last start failed:"), "{shown}");
}

#[cfg(unix)]
#[gpui_kit::test]
fn three_failed_runs_say_so_on_the_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| {
        Workspace::dispatch(
            add_program(
                &ProjectId("prj_kagan".into()),
                "Failing",
                "/bin/sh -c 'exit 3'",
                1,
            ),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    for run in 1..=3 {
        cx.executor().advance_clock(Duration::from_secs(61));
        wait_until(cx, |cx| rows(cx)[0].runs.len() == run);
    }
    wait_until(cx, |cx| rows(cx)[0].failing);
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    let shown = value_of(cx, window, &format!("automation-last-{id}")).unwrap_or_default();
    assert!(shown.contains("3 runs failed in a row"), "{shown}");
}

#[gpui_kit::test]
fn the_project_menu_names_each_folder_when_projects_share_a_name(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    cx.run_until_parked();
    let first = add_project(cx, &data.path().join("a").join("proj"));
    let second = add_project(cx, &data.path().join("b").join("proj"));
    cx.run_until_parked();
    open_page(cx, None);
    click(cx, window, "automation-new");
    click(cx, window, "automation-project");
    assert_eq!(
        label(cx, window, &format!("automation-project-{first}")),
        "proj · a"
    );
    assert_eq!(
        label(cx, window, &format!("automation-project-{second}")),
        "proj · b"
    );
    click(cx, window, &format!("automation-project-{second}"));
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "automation-project").as_deref(),
        Some("proj · b")
    );
    type_into(cx, window, "automation-name", "Same name");
    type_into(cx, window, "automation-text", "ping");
    type_into(cx, window, "automation-program", program());
    click(cx, window, "automation-save");
    wait_until(cx, |cx| rows(cx).len() == 1);
    assert_eq!(
        rows(cx)[0].project_id,
        second,
        "the second folder was saved"
    );
}

// The window cannot be resized offscreen without OS input, so this holds the review's 1120×720
// state in the test context: every field a Tab reaches is in view, and the Folder menu fits.
#[gpui_kit::test]
fn tabbing_through_the_form_keeps_each_field_and_the_folder_menu_in_view(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(1120.), gpui_kit::px(720.)),
    );
    cx.run_until_parked();
    let project = add_project(cx, &data.path().join("site"));
    cx.run_until_parked();
    open_page(cx, Some(project));
    let fields = [
        "automation-name",
        "automation-text",
        "automation-program",
        "automation-when-kind",
        "automation-when",
        "automation-folder",
        "automation-project",
    ];
    let mut seen: Vec<String> = Vec::new();
    let mut saw_menu = false;
    for _ in 0..10 {
        let focused = focused_name(cx, window);
        if let Some(name) = &focused
            && fields.contains(&name.as_str())
        {
            assert_eq!(
                visible_of(cx, window, name),
                Some(true),
                "{name} is in view when the keyboard reaches it"
            );
            if !seen.contains(name) {
                seen.push(name.clone());
            }
        }
        if focused.as_deref() == Some("automation-folder") {
            cx.simulate_keystrokes(window, "enter");
            cx.run_until_parked();
            let last = bounds_of(cx, window, "automation-folder-New worktree");
            assert!(
                last.origin.y >= gpui_kit::px(0.) && last.bottom() <= gpui_kit::px(720.5),
                "the Folder menu's last choice is inside the window: {last:?}"
            );
            cx.simulate_keystrokes(window, "escape");
            cx.run_until_parked();
            saw_menu = true;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    for field in fields {
        assert!(seen.iter().any(|seen| seen == field), "{field} was reached");
    }
    assert!(saw_menu, "the Folder menu opened from the keyboard");
}

#[gpui_kit::test]
fn a_bad_time_says_so_and_gives_the_time_field_the_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    type_into(cx, window, "automation-name", "Morning");
    type_into(cx, window, "automation-text", "ping");
    replace_into(cx, window, "automation-when", "99:99");
    // A button press keeps the keyboard where it was, so move it away from the time field first.
    type_into(cx, window, "automation-name", "Mornings");
    assert_eq!(focused_of(cx, window, "automation-name"), Some(true));
    click(cx, window, "automation-save");
    cx.run_until_parked();
    let note = value_of(cx, window, "automation-note").unwrap_or_default();
    assert!(note.contains("00:00 to 23:59"), "{note}");
    assert_eq!(
        focused_of(cx, window, "automation-when"),
        Some(true),
        "the field the sentence names has the keyboard"
    );
    assert!(present(cx, window, "automation-name"), "the form stays");
    assert!(rows(cx).is_empty());
}
