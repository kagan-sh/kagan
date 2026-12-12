use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AppContext as _, TestAppContext};
use kg_core::Workspace;
#[cfg(unix)]
use kg_domain::KNOWN_PROGRAMS;
use kg_domain::{
    Automation, AutomationOp, AutomationTime, EnvironmentSpec, Link, Op, OpResult, OptionChoice,
    ProjectBranch, ProjectId, ProjectOp, program_label,
};

use crate::tests::kagan::{
    bounds_of, chord, click, focused_name, focused_of, hover_to, label, open, present, press,
    release, ringed_with, run_shell, shell, shows, thread_record, value_of, visible_of, wait_until,
};

fn program() -> &'static str {
    "test-shell"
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

// Draws a frame, so a control focused by Tab is painted before the next key reaches it (a
// person's Tab and Enter always land in different frames).
fn redraw(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

// Picks a daily time the way a person does: the hour menu, then the minute menu. A new automation
// starts on Every day at a time, so the repeat is only chosen when the time is not daily already.
fn pick_clock(
    cx: &mut TestAppContext,
    window: gpui_kit::AnyWindowHandle,
    hour: &str,
    minute: &str,
) {
    click(cx, window, "automation-hour");
    click(cx, window, &format!("automation-hour-{hour}"));
    click(cx, window, "automation-minute");
    click(cx, window, &format!("automation-minute-{minute}"));
    cx.run_until_parked();
}

fn type_into(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle, id: &str, text: &str) {
    click(cx, window, id);
    cx.simulate_input(window, text);
    cx.run_until_parked();
}

// The first page: every automation as one sentence, its seal, its constellation and its switch.
#[gpui_kit::test]
fn the_page_lists_three_automations_as_one_sentence_each(cx: &mut TestAppContext) {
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
        let said = value_of(
            cx,
            window,
            &format!("automation-sentence-{}", automation.id),
        )
        .unwrap_or_default();
        assert!(
            said.starts_with("Every "),
            "the sentence names the time: {said}"
        );
        assert!(said.contains(&program_label(&automation.program)), "{said}");
        assert!(
            present(cx, window, &format!("automation-last-{}", automation.id)),
            "the constellation reports the last run"
        );
        assert_eq!(
            value_of(cx, window, &format!("automation-last-{}", automation.id)).as_deref(),
            Some("No run yet")
        );
    }
    assert!(present(cx, window, "automation-new"));
}

// The sentence: its time bracket, its program and its folder are all quiet controls.
#[gpui_kit::test]
fn one_automation_opens_its_sentence_and_saves_from_it(cx: &mut TestAppContext) {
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
    open_page(cx, None);
    click(cx, window, "automation-new");
    assert!(present(cx, window, "automation-hour"), "the time opens");
    type_into(cx, window, "automation-name", "Morning");
    assert_eq!(
        value_of(cx, window, "automation-summary").as_deref(),
        Some("Pick a time · test-shell · Kagan project"),
        "the new automation waits for its time"
    );
    pick_clock(cx, window, "09", "00");
    type_into(cx, window, "automation-text", "ping");
    assert_eq!(
        value_of(cx, window, "automation-program").as_deref(),
        Some(program()),
        "the project's program fills the bracket"
    );
    click(cx, window, "automation-save");
    wait_until(cx, |cx| rows(cx).len() == 1);
    let row = rows(cx).remove(0);
    assert_eq!(row.name, "Morning");
    assert_eq!(row.body, "ping");
    assert_eq!(row.program, program());
    assert_eq!(row.time, AutomationTime::Daily { hour: 9, minute: 0 });
    assert_eq!(row.environment, EnvironmentSpec::ProjectDefault);
    assert_eq!(
        value_of(cx, window, "automation-name").as_deref(),
        Some("Morning"),
        "the page stays on the automation it saved"
    );
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, &format!("automation-{}", row.id)),
        "Morning"
    );
}

#[gpui_kit::test]
fn an_empty_sentence_says_what_it_is_missing_and_hides_save(cx: &mut TestAppContext) {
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
    assert!(
        !present(cx, window, "automation-save"),
        "Save waits for the sentence"
    );
    let missing = value_of(cx, window, "automation-missing").unwrap_or_default();
    assert!(missing.contains("Name it."), "{missing}");
    type_into(cx, window, "automation-name", "Morning");
    let missing = value_of(cx, window, "automation-missing").unwrap_or_default();
    assert!(missing.contains("Pick a time."), "{missing}");
    pick_clock(cx, window, "09", "00");
    let missing = value_of(cx, window, "automation-missing").unwrap_or_default();
    assert!(missing.contains("Say what to send."), "{missing}");
    assert!(!present(cx, window, "automation-save"));
    type_into(cx, window, "automation-text", "ping");
    assert!(
        present(cx, window, "automation-save"),
        "the complete sentence offers Save"
    );
    assert!(rows(cx).is_empty());
}

#[gpui_kit::test]
fn escape_unwinds_one_automation_then_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    assert!(present(cx, window, "automation-name"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        !present(cx, window, "automation-name"),
        "Escape leaves the automation for the list"
    );
    assert_eq!(
        focused_of(cx, window, "automations-close"),
        Some(true),
        "the list keeps the keyboard on Close"
    );
    assert!(present(cx, window, "automations-close"), "the page stays");
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!present(cx, window, "automations-close"), "the page closes");
}

#[gpui_kit::test]
fn run_now_records_a_run_and_its_timeline_opens_that_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| {
        Workspace::dispatch(
            add_program(&ProjectId("prj_kagan".into()), "Morning", shell(), 60),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-menu-{id}"));
    click(cx, window, "automation-run");
    wait_until(cx, |cx| !rows(cx)[0].runs.is_empty());
    let run = rows(cx)[0].runs[0].clone();
    assert!(run.manual);
    click(cx, window, &format!("automation-{id}"));
    cx.run_until_parked();
    click(cx, window, "automation-all-runs");
    cx.run_until_parked();
    click(cx, window, &format!("automation-open-{}", run.thread_id));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).shown_thread(cx)) == Some(run.thread_id.clone())
    });
}

// The drawn Open of a listed run is a stop of the page's ring too, so Tab never skips it.
#[gpui_kit::test]
fn tab_on_a_listed_run_reaches_its_open(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| {
        Workspace::dispatch(
            add_program(&ProjectId("prj_kagan".into()), "Morning", shell(), 60),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-menu-{id}"));
    click(cx, window, "automation-run");
    wait_until(cx, |cx| !rows(cx)[0].runs.is_empty());
    let run = rows(cx)[0].runs[0].clone();
    click(cx, window, &format!("automation-{id}"));
    cx.run_until_parked();
    click(cx, window, "automation-all-runs");
    cx.run_until_parked();
    let open = format!("automation-open-{}", run.thread_id);
    let mut reached = false;
    for _ in 0..40 {
        if focused_name(cx, window).as_deref() == Some(open.as_str()) {
            reached = true;
            break;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert!(reached, "Tab never reached the listed run's Open");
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
        value_of(cx, window, "automation-folder").as_deref(),
        Some("this thread's folder")
    );
}

#[gpui_kit::test]
fn the_page_and_its_sentence_fit_the_narrowest_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(528.), gpui_kit::px(720.)),
    );
    cx.run_until_parked();
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    for id in [
        "automation-name",
        "automation-when-kind",
        "automation-when",
        "automation-text",
        "automation-folder",
        "automation-project",
        "automation-back",
    ] {
        if !present(cx, window, id) {
            continue;
        }
        let bounds = bounds_of(cx, window, id);
        assert!(
            bounds.right() <= gpui_kit::px(528.5),
            "{id} leaves the window at 528: {bounds:?}"
        );
    }
    click(cx, window, "automation-back");
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 90), cx))
        .detach();
    cx.run_until_parked();
    let id = rows(cx)[0].id.clone();
    let bounds = bounds_of(cx, window, &format!("automation-{id}"));
    assert!(
        bounds.right() <= gpui_kit::px(528.5),
        "the row leaves the window at 528: {bounds:?}"
    );
}

#[gpui_kit::test]
fn the_shortcut_opens_the_page_and_the_sidebar_door_does_too(cx: &mut TestAppContext) {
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
    click(cx, window, "automations-door");
    cx.run_until_parked();
    assert!(
        present(cx, window, "automations-close"),
        "the sidebar door opened the page"
    );
}

#[gpui_kit::test]
fn the_page_starts_on_close_and_a_new_sentence_on_its_first_bracket(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_page(cx, None);
    assert_eq!(
        focused_of(cx, window, "automations-close"),
        Some(true),
        "the page opens on its Close control"
    );
    click(cx, window, "automation-new");
    assert_eq!(
        focused_of(cx, window, "automation-when-kind"),
        Some(true),
        "a new sentence puts the keyboard in its first bracket"
    );
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        !present(cx, window, "automation-when"),
        "Escape discards the draft"
    );
    assert_eq!(focused_of(cx, window, "automations-close"), Some(true));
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
    click(cx, window, &format!("automation-{}", before.id));
    assert_eq!(
        value_of(cx, window, "automation-minutes").as_deref(),
        Some("40 minutes"),
        "the time shows how long is left"
    );
    replace_into(cx, window, "automation-name", "One shot, renamed");
    click(cx, window, "automation-save");
    wait_until(cx, |cx| rows(cx)[0].name == "One shot, renamed");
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
    click(cx, window, &format!("automation-{id}"));
    assert!(
        !present(cx, window, "automation-project"),
        "an edit keeps the project, so the crumb does not offer it"
    );
    assert_eq!(
        value_of(cx, window, "automation-folder").as_deref(),
        Some("Project folder on a branch")
    );
    type_into(cx, window, "automation-name", "Morning again");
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
    click(cx, window, &format!("automation-{}", saved.id));
    click(cx, window, "automation-program");
    click(cx, window, "automation-program-custom");
    replace_into(cx, window, "automation-program", program());
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "automation-link").as_deref(),
        None,
        "a terminal program draws no link bracket"
    );
    click(cx, window, "automation-save");
    wait_until(cx, |cx| rows(cx)[0].link == Link::Terminal);
    let saved = rows(cx).remove(0);
    assert!(
        saved.options.is_empty(),
        "a terminal program keeps no agent options"
    );
}

#[gpui_kit::test]
fn a_start_that_failed_says_why_in_the_rows_last_run(cx: &mut TestAppContext) {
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

#[cfg(unix)]
#[gpui_kit::test]
fn three_failed_runs_say_so_in_the_rows_last_run(cx: &mut TestAppContext) {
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
    let mark = format!("automation-mark-{}", rows(cx)[0].runs[0].thread_id);
    assert!(
        present(cx, window, &mark),
        "each failed run draws its diamond"
    );
}

#[gpui_kit::test]
fn the_project_bracket_names_each_folder_when_projects_share_a_name(cx: &mut TestAppContext) {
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
    pick_clock(cx, window, "09", "00");
    type_into(cx, window, "automation-text", "ping");
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Project(ProjectOp::SetProgram {
                id: second.clone(),
                program: Some(program().into()),
            }),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    click(cx, window, "automation-save");
    wait_until(cx, |cx| rows(cx).len() == 1);
    assert_eq!(
        rows(cx)[0].project_id,
        second,
        "the second folder was saved"
    );
}

// The window cannot be resized offscreen without OS input, so this holds the review's 1120×720
// state in the test context: every part of the sentence a Tab reaches is in view.
#[gpui_kit::test]
fn tabbing_through_the_sentence_keeps_each_bracket_in_view(cx: &mut TestAppContext) {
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
        "automation-when-kind",
        "automation-hour",
        "automation-program",
        "automation-folder",
        "automation-project",
    ];
    let mut seen: Vec<String> = Vec::new();
    for _ in 0..20 {
        if let Some(name) = focused_name(cx, window)
            && fields.contains(&name.as_str())
        {
            assert_eq!(
                visible_of(cx, window, &name),
                Some(true),
                "{name} is in view when the keyboard reaches it"
            );
            if !seen.contains(&name) {
                seen.push(name);
            }
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    for field in fields {
        assert!(seen.iter().any(|seen| seen == field), "{field} was reached");
    }
}

#[gpui_kit::test]
fn a_time_not_picked_yet_keeps_save_away(cx: &mut TestAppContext) {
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
    type_into(cx, window, "automation-name", "Morning");
    type_into(cx, window, "automation-text", "ping");
    assert!(
        !present(cx, window, "automation-save"),
        "a time no clock reads keeps Save away"
    );
    let missing = value_of(cx, window, "automation-missing").unwrap_or_default();
    assert!(missing.contains("Pick a time."), "{missing}");
    assert!(rows(cx).is_empty());
}

#[gpui_kit::test]
fn an_empty_page_offers_one_door_to_a_new_automation(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_page(cx, None);
    assert!(
        present(cx, window, "automations-empty"),
        "the empty page says so"
    );
    assert!(present(cx, window, "automations-empty-new"));
    click(cx, window, "automations-empty-new");
    assert!(
        present(cx, window, "automation-when-kind"),
        "the empty page's one action opens a new sentence"
    );
}

#[gpui_kit::test]
fn twelve_automations_scroll_under_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    for index in 0..12 {
        cx.update(|cx| {
            Workspace::dispatch(
                add(&ProjectId("prj_kagan".into()), &format!("Run {index}"), 60),
                cx,
            )
        })
        .detach();
    }
    cx.run_until_parked();
    open_page(cx, None);
    assert!(present(cx, window, "automations-scrollbar"));
    let last = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-{last}"));
    assert!(
        present(cx, window, "automation-when-kind"),
        "a row below the fold still opens its automation"
    );
}

#[gpui_kit::test]
fn a_long_name_keeps_the_constellation_at_the_rows_end(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(1120.), gpui_kit::px(720.)),
    );
    cx.run_until_parked();
    let long = "A weekly report that reads every message the agent has not yet learned from, and says what changed";
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), long, 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    let row = bounds_of(cx, window, &format!("automation-{id}"));
    let marks = bounds_of(cx, window, &format!("automation-last-{id}"));
    assert!(
        marks.origin.x > row.origin.x && marks.right() <= row.right() + gpui_kit::px(0.5),
        "the constellation stays inside the row's end: {row:?} {marks:?}"
    );
    assert_eq!(label(cx, window, &format!("automation-{id}")), long);
}

#[gpui_kit::test]
fn a_row_is_one_tab_stop_and_enter_opens_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    let row = format!("automation-{id}");
    let toggle = format!("automation-pause-{id}");
    let menu = format!("automation-menu-{id}");
    let mut reached: Vec<String> = Vec::new();
    for _ in 0..4 {
        if let Some(name) = focused_name(cx, window)
            && [&row, &toggle, &menu].contains(&&name)
        {
            reached.push(name);
            break;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert_eq!(
        reached.first().map(String::as_str),
        Some(row.as_str()),
        "Tab from the page's Close enters the list: {reached:?}"
    );
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        present(cx, window, "automation-when-kind"),
        "Enter on a focused row opens its automation"
    );
}

#[gpui_kit::test]
fn a_saved_automation_keeps_the_keyboard_and_escape_goes_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-{id}"));
    assert_eq!(
        focused_of(cx, window, "automation-name"),
        Some(true),
        "one automation opens on its name"
    );
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        present(cx, window, &format!("automation-{id}")),
        "Escape returns to the list"
    );
    assert_eq!(focused_of(cx, window, "automations-close"), Some(true));
}

// B1: the page has one left spine: the crumb, the title and the sentence start at one x.
#[gpui_kit::test]
fn the_title_starts_on_the_pages_spine(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-{id}"));
    let back = bounds_of(cx, window, "automation-back");
    let title = bounds_of(cx, window, "automation-name");
    let bracket = bounds_of(cx, window, "automation-when-kind");
    let pad = cx.update(|cx| gpui_kit::px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)));
    assert_eq!(
        title.origin.x, back.origin.x,
        "the title starts on the crumb's x"
    );
    assert_eq!(
        title.origin.x + pad,
        bracket.origin.x,
        "the first bracket sits inset inside the field's rounded border"
    );
}

// B2: a missing word is the sentence's calm hint, not a failure; the options field says its own.
#[gpui_kit::test]
fn an_unfinished_sentence_whispers_and_an_op_failure_is_the_only_red_line(cx: &mut TestAppContext) {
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
    let missing = bounds_of(cx, window, "automation-missing");
    assert!(missing.size.height > gpui_kit::px(0.));
    assert!(
        !present(cx, window, "automation-note"),
        "no op has failed, so no red line is drawn"
    );
    pick_clock(cx, window, "09", "00");
    type_into(cx, window, "automation-text", "ping");
    // A name over the cap is something the op refuses, so the page's one red line says so.
    type_into(cx, window, "automation-name", &"n".repeat(121));
    assert!(present(cx, window, "automation-save"));
    click(cx, window, "automation-save");
    cx.run_until_parked();
    assert!(
        present(cx, window, "automation-note"),
        "a refused save says so in the page's one red line"
    );
}

// B3: the engraved text starts under its label, on the page's spine.
#[gpui_kit::test]
fn the_engraved_text_starts_under_its_label(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-{id}"));
    let name = bounds_of(cx, window, "automation-name");
    let label = bounds_of(cx, window, "automation-prompt-field-label");
    let editor = bounds_of(cx, window, "automation-text-editor");
    let inset = gpui_kit::component::Size::Small.input_px();
    let pad = cx.update(|cx| gpui_kit::px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)));
    assert_eq!(
        label.origin.x, name.origin.x,
        "the block's label sits on the page's spine"
    );
    assert_eq!(
        editor.origin.x + inset,
        label.origin.x + pad,
        "the text's first ink sits inset inside the field's rounded border"
    );
    assert!(
        bounds_of(cx, window, "automation-text").size.height > gpui_kit::px(0.),
        "the block is drawn"
    );
}

// B3: a focus ring is a colour on the line the page already draws, never a box that moves it.
#[gpui_kit::test]
fn focus_moves_nothing(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-{id}"));
    let name = bounds_of(cx, window, "automation-name");
    let text = bounds_of(cx, window, "automation-text");
    click(cx, window, "automation-text");
    redraw(cx, window);
    assert_eq!(
        bounds_of(cx, window, "automation-name"),
        name,
        "the title keeps its box while the block is focused"
    );
    assert_eq!(
        bounds_of(cx, window, "automation-text"),
        text,
        "the block keeps its box when it takes the focus"
    );
    click(cx, window, "automation-name");
    redraw(cx, window);
    assert_eq!(
        bounds_of(cx, window, "automation-name"),
        name,
        "the title keeps its box when it takes the focus"
    );
    assert_eq!(
        bounds_of(cx, window, "automation-text"),
        text,
        "the block keeps its box when the title takes the focus"
    );
}

// B4: All runs reads as a door, is a Tab stop, and Enter opens the list.
#[gpui_kit::test]
fn all_runs_is_a_door_the_keyboard_opens(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-{id}"));
    assert!(present(cx, window, "automation-all-runs"));
    // The name is where the page opens; Tab walks to All runs and Enter opens it.
    for _ in 0..16 {
        if focused_name(cx, window).as_deref() == Some("automation-all-runs") {
            break;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("automation-all-runs"),
        "Tab reaches the door"
    );
    redraw(cx, window);
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        present(cx, window, &format!("automation-runs-{id}")),
        "Enter opens the runs"
    );
    assert_eq!(label(cx, window, "automation-all-runs"), "Hide runs");
}

// B5: a new automation is saved from the keyboard alone: Tab to Save, Enter.
#[gpui_kit::test]
fn a_new_automation_saves_with_no_pointer(cx: &mut TestAppContext) {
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
    type_into(cx, window, "automation-name", "Morning");
    pick_clock(cx, window, "09", "00");
    type_into(cx, window, "automation-text", "ping");
    assert!(present(cx, window, "automation-save"));
    let mut reached_save = false;
    for _ in 0..20 {
        if focused_name(cx, window).as_deref() == Some("automation-save") {
            reached_save = true;
            break;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert!(
        reached_save,
        "Save is on the forward Tab path: {:?}",
        focused_name(cx, window)
    );
    redraw(cx, window);
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| rows(cx).len() == 1);
    assert_eq!(rows(cx)[0].name, "Morning");
}

// B6: the row's controls stay drawn while the keyboard is anywhere in the row.
#[gpui_kit::test]
fn a_rows_switch_stays_shown_and_space_pauses_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    redraw(cx, window);
    assert_eq!(
        focused_of(cx, window, "automation-new"),
        Some(true),
        "Tab from Close reaches the page's own action"
    );
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, &format!("automation-{id}")),
        Some(true),
        "Tab then reaches the row"
    );
    redraw(cx, window);
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, &format!("automation-pause-{id}")),
        Some(true),
        "Tab then reaches the row's switch, still drawn"
    );
    cx.simulate_keystrokes(window, "space");
    wait_until(cx, |cx| rows(cx)[0].paused);
}

// B7: a click on the switch is the switch's click, not the row's.
#[gpui_kit::test]
fn a_click_on_the_switch_does_not_open_the_automation(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    // Hover the row first, as a person would, so its switch is drawn under the pointer.
    let row = bounds_of(cx, window, &format!("automation-{id}"));
    hover_to(cx, window, row.center());

    let switch = bounds_of(cx, window, &format!("automation-pause-{id}"));
    press(
        cx,
        window,
        switch.center(),
        1,
        gpui_kit::Modifiers::default(),
    );
    release(
        cx,
        window,
        switch.center(),
        1,
        gpui_kit::Modifiers::default(),
    );
    cx.run_until_parked();
    assert!(
        !present(cx, window, "automation-when-kind"),
        "the switch's click did not open the automation"
    );
    wait_until(cx, |cx| rows(cx)[0].paused);
}

// B8: an edit put back the way it was takes Save away.
#[gpui_kit::test]
fn an_edit_that_is_undone_keeps_save_away(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-{id}"));
    type_into(cx, window, "automation-name", "q");
    assert!(
        present(cx, window, "automation-save"),
        "a typed letter is a change"
    );
    cx.simulate_keystrokes(window, "backspace");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "automation-name").as_deref(),
        Some("Morning"),
        "the name is back as stored"
    );
    assert!(
        !present(cx, window, "automation-save"),
        "putting the edit back takes Save away"
    );
}

// B9: picking the kind or link a draft already has changes nothing.
#[gpui_kit::test]
fn picking_the_current_kind_or_link_keeps_the_value(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 30), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-{id}"));
    click(cx, window, "automation-when-kind");
    click(cx, window, "automation-when-Every N minutes");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "automation-minutes").as_deref(),
        Some("30 minutes"),
        "the selected kind kept its minutes"
    );
    assert!(!present(cx, window, "automation-save"), "nothing changed");
}

// B10: the row is the decision's 44 points, and a long sentence is cut with its whole in the tip.
#[gpui_kit::test]
fn the_row_is_forty_four_points_and_its_long_sentence_keeps_a_tooltip(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(1120.), gpui_kit::px(720.)),
    );
    cx.run_until_parked();
    let long = "Reads every message the agent has not yet learned from, finds the lessons, and says what changed";
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), long, 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    let row = bounds_of(cx, window, &format!("automation-{id}"));
    assert_eq!(row.size.height, gpui_kit::px(44.), "the row is 44 points");
    let said = value_of(cx, window, &format!("automation-sentence-{id}")).unwrap_or_default();
    assert!(said.len() > 20, "the row still reports the whole sentence");
}

// F3: a new sentence opened before the program list loads takes the first installed program once
// it does, instead of reading `Pick a program` on a machine that has one.
#[cfg(unix)]
#[gpui_kit::test]
fn a_new_sentence_takes_the_first_installed_program_when_the_list_lands(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let (_kagan, window, data) = open(cx);
    cx.run_until_parked();
    let bin = data.path().join("programs");
    std::fs::create_dir_all(&bin).unwrap();
    for name in ["claude", "fixture-shell"] {
        let path = bin.join(name);
        std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let shell = bin.join("fixture-shell");
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(&bin, &shell);
        });
    });
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    wait_until(cx, |cx| {
        value_of(cx, window, "automation-program").as_deref() == Some("claude")
    });
    assert_eq!(
        value_of(cx, window, "automation-program").as_deref(),
        Some("claude"),
        "the sentence names the program the machine has"
    );
}

// B2: the `…` back to the installed programs is on the page's Tab path, and Enter opens it.
#[cfg(unix)]
#[gpui_kit::test]
fn the_program_pick_is_a_tab_stop_that_enter_opens(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;
    let (_kagan, window, data) = open(cx);
    cx.run_until_parked();
    let bin = data.path().join("programs");
    std::fs::create_dir_all(&bin).unwrap();
    for name in ["claude", "fixture-shell"] {
        let path = bin.join(name);
        std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let shell = bin.join("fixture-shell");
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |workspace, _| {
            workspace.use_program_environment(&bin, &shell);
        });
    });
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    wait_until(cx, |cx| {
        value_of(cx, window, "automation-program").as_deref() == Some("claude")
    });
    click(cx, window, "automation-program");
    click(cx, window, "automation-program-custom");
    redraw(cx, window);
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("automation-program"),
        "the custom line opens with the keyboard in it"
    );
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    assert_eq!(
        focused_name(cx, window).as_deref(),
        Some("automation-program-pick"),
        "Tab reaches the `…` after the program line"
    );
    redraw(cx, window);
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        present(cx, window, "automation-program-claude"),
        "Enter opens the installed list"
    );
}

// C79: the program menu keeps Custom command… above the fold, even when the installed programs
// alone fill it.
#[cfg(unix)]
#[gpui_kit::test]
fn the_program_menu_keeps_custom_command_above_the_fold(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    cx.run_until_parked();
    crate::tests::app::picker::fixture_programs(
        cx,
        data.path(),
        &KNOWN_PROGRAMS
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>(),
    );
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    wait_until(cx, |cx| {
        value_of(cx, window, "automation-program").as_deref() == Some("claude")
    });
    click(cx, window, "automation-program");
    cx.run_until_parked();
    assert!(present(cx, window, "automation-program-custom"));
    assert_eq!(
        visible_of(cx, window, "automation-program-custom"),
        Some(true),
        "Custom command… sits below the fold"
    );
}

// C79: the menu opens scrolled to its checked row, so a program in force that is not first must
// lead too, or Custom command…, last under the old order, opens off the view.
#[cfg(unix)]
#[gpui_kit::test]
fn the_program_menu_keeps_custom_command_above_the_fold_under_a_checked_program_not_first(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, data) = open(cx);
    cx.run_until_parked();
    crate::tests::app::picker::fixture_programs(
        cx,
        data.path(),
        &KNOWN_PROGRAMS
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>(),
    );
    let project = ProjectId("prj_kagan".into());
    cx.update(|cx| Workspace::dispatch(add_once(&project, "Antigravity", "agy", 60), cx))
        .detach();
    cx.run_until_parked();
    let saved = rows(cx).remove(0);
    open_page(cx, None);
    click(cx, window, &format!("automation-{}", saved.id));
    wait_until(cx, |cx| shows(cx, window, "automation-program"));
    assert_eq!(
        value_of(cx, window, "automation-program").as_deref(),
        Some("agy"),
        "the page shows another program"
    );
    click(cx, window, "automation-program");
    cx.run_until_parked();
    assert_eq!(
        visible_of(cx, window, "automation-program-custom"),
        Some(true),
        "Custom command… opens off the view under a checked program that is not first"
    );
}

// C80: a saved automation with no run yet still writes the next run in words under its line.
#[gpui_kit::test]
fn a_new_automation_writes_the_next_run_under_its_timeline(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "First", 60), cx))
        .detach();
    cx.run_until_parked();
    let saved = rows(cx).remove(0);
    assert!(saved.runs.is_empty(), "a new automation has no run yet");
    open_page(cx, None);
    click(cx, window, &format!("automation-{}", saved.id));
    wait_until(cx, |cx| shows(cx, window, "automation-timeline-labels"));
    // The hollow diamond ends the line, as docs/look.md says, not two thirds of the way along.
    let line = bounds_of(cx, window, "automation-timeline");
    let next = bounds_of(cx, window, &format!("automation-next-{}", saved.id));
    let (line_end, next_end) = (
        line.origin.x + line.size.width,
        next.origin.x + next.size.width,
    );
    assert!(
        (next_end - line_end).abs().as_f32() < 1.,
        "the next run ends at {next_end} but the line ends at {line_end}"
    );
}

// F5: the value field is the brackets' one control height.
#[gpui_kit::test]
fn the_sentence_controls_share_one_height(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_page(cx, Some(ProjectId("prj_kagan".into())));
    let value = bounds_of(cx, window, "automation-hour");
    let bracket = bounds_of(cx, window, "automation-when-kind");
    assert_eq!(
        value.size.height, bracket.size.height,
        "the value field and the bracket share one height"
    );
}

// F1: a chat's options field and its link sit on the one 24-point control height.
#[gpui_kit::test]
fn the_chat_options_and_link_share_one_height(cx: &mut TestAppContext) {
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
    let id = rows(cx)[0].id.clone();
    open_page(cx, None);
    click(cx, window, &format!("automation-{id}"));
    let options = bounds_of(cx, window, "automation-options");
    let link = bounds_of(cx, window, "automation-link");
    let control = cx.update(|cx| gpui_kit::px(crate::theme::control_height(cx)));
    assert_eq!(
        options.size.height, link.size.height,
        "the two share a height"
    );
    assert_eq!(
        options.size.height, control,
        "the row is the control height"
    );
    assert_eq!(link.size.height, control, "the link is the control height");
}

// B2: the options field says its own parse word under itself; the sentence keeps to its own.
#[gpui_kit::test]
fn the_options_field_says_its_own_word_under_itself(cx: &mut TestAppContext) {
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
    let id = rows(cx)[0].id.clone();
    open_page(cx, None);
    click(cx, window, &format!("automation-{id}"));
    replace_into(cx, window, "automation-options", "not-a-pair");
    cx.run_until_parked();
    let note = value_of(cx, window, "automation-options-field-note").unwrap_or_default();
    assert!(note.contains("id=value"), "{note}");
    let sentence = value_of(cx, window, "automation-missing").unwrap_or_default();
    assert!(
        !sentence.contains("id=value"),
        "the sentence does not carry the field's word: {sentence}"
    );
    assert!(
        !present(cx, window, "automation-save"),
        "a bad option has no Save"
    );
}

// F6: a long sentence takes one line and keeps the whole of itself as its value and tooltip.
#[gpui_kit::test]
fn a_long_sentence_keeps_one_line_and_the_whole_sentence(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(1120.), gpui_kit::px(720.)),
    );
    cx.run_until_parked();
    let mut op = add(&ProjectId("prj_kagan".into()), "Long", 60);
    if let Op::Automation(AutomationOp::Add { program, .. }) = &mut op {
        *program = "claude --model opus --effort high --permission-mode acceptEdits".into();
    }
    cx.update(|cx| Workspace::dispatch(op, cx)).detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    let said = value_of(cx, window, &format!("automation-sentence-{id}")).unwrap_or_default();
    assert!(
        said.contains("claude --model opus") || said.contains("Claude"),
        "{said}"
    );
    let line = bounds_of(cx, window, &format!("automation-sentence-{id}"));
    assert!(
        line.size.height <= gpui_kit::px(18.),
        "the sentence takes one line: {line:?}"
    );
}

// C21: the page's Close and its own action sit on the title's line, not on the title and subtitle
// together, as every page built from PageHeader does.
#[gpui_kit::test]
fn the_header_action_and_close_sit_on_the_title_line(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_page(cx, None);
    let title = bounds_of(cx, window, "automations-title");
    let centre = f32::from(title.origin.y) + f32::from(title.size.height) / 2.;
    for control in ["automation-new", "automations-close"] {
        let line = bounds_of(cx, window, control);
        let at = f32::from(line.origin.y) + f32::from(line.size.height) / 2.;
        assert!(
            (at - centre).abs() <= 1.,
            "{control} sits at {at}, not on the title's line at {centre}"
        );
    }
}

// C31: the empty page keeps Tab too: Close, the header's action and the empty state's own action
// ring, and nothing behind the page takes the keyboard.
#[gpui_kit::test]
fn tab_on_an_empty_page_reaches_its_action_and_close(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    open_page(cx, None);
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    redraw(cx, window);
    assert_eq!(
        focused_of(cx, window, "automation-new"),
        Some(true),
        "Tab from Close reaches the header's own action"
    );
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    redraw(cx, window);
    assert_eq!(
        focused_of(cx, window, "automations-empty-new"),
        Some(true),
        "Tab from the header's action reaches the empty page's own action"
    );
    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    redraw(cx, window);
    assert_eq!(
        focused_of(cx, window, "automations-close"),
        Some(true),
        "Tab from that action comes back to the page's Close"
    );
}

// C31: Tab rings inside the page and wraps through Close; the list behind it never takes the
// keyboard, so Enter can never switch a thread under the page. The header's action is a stop, so
// a control the page draws is never skipped.
#[gpui_kit::test]
fn tab_wraps_inside_the_page_and_reaches_close(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    let stops = [
        "automations-close".to_owned(),
        "automation-new".to_owned(),
        format!("automation-{id}"),
        format!("automation-pause-{id}"),
        format!("automation-menu-{id}"),
    ];
    let mut walked: Vec<String> = Vec::new();
    let mut wrapped = false;
    for _ in 0..stops.len() {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        redraw(cx, window);
        let Some(reached) = stops
            .iter()
            .find(|id| focused_of(cx, window, id) == Some(true))
        else {
            panic!(
                "Tab left the page for {:?} after {walked:?}",
                focused_name(cx, window)
            );
        };
        if reached == &stops[0] {
            wrapped = true;
            break;
        }
        walked.push(reached.clone());
    }
    assert!(
        walked.iter().any(|stop| stop == "automation-new"),
        "Tab never visited the page's own New automation: {walked:?}"
    );
    assert!(
        wrapped,
        "Tab never wrapped back to the page's Close: {walked:?}"
    );
}

// C31: one automation's page draws its switch and menu on the title line, so its ring holds them
// too; a control the page draws is never skipped by Tab.
#[gpui_kit::test]
fn tab_on_an_open_automation_reaches_its_switch_and_menu(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-{id}"));
    let stops = [
        format!("automation-menu-{id}"),
        format!("automation-pause-{id}"),
        "automation-back".to_owned(),
    ];
    let mut walked: Vec<String> = Vec::new();
    for _ in 0..stops.len() {
        cx.simulate_keystrokes(window, "shift-tab");
        cx.run_until_parked();
        redraw(cx, window);
        let Some(reached) = stops
            .iter()
            .find(|id| focused_of(cx, window, id) == Some(true))
        else {
            panic!(
                "Shift+Tab left the open page for {:?} after {walked:?}",
                focused_name(cx, window)
            );
        };
        walked.push(reached.clone());
    }
    assert_eq!(
        walked, stops,
        "Shift+Tab walks the open page's header controls from its title back to the crumb"
    );
}

// The person's rule: focus is visible. The switch is a stop of the page's ring, so the frame that
// holds the keyboard draws the ring, the way the row's `…` beside it does.
#[gpui_kit::test]
fn a_focused_switch_draws_the_ring(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    let switch = format!("automation-pause-{id}");
    let ring = cx.update(|cx| cx.theme().ring);
    redraw(cx, window);
    assert!(
        !ringed_with(cx, window, &switch, ring),
        "the switch draws no box before the keyboard reaches it"
    );
    // Close, New automation and the row come first, so the switch is the fourth Tab.
    for _ in 0..3 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    redraw(cx, window);
    assert_eq!(
        focused_of(cx, window, &switch),
        Some(true),
        "the keyboard is on the switch"
    );
    assert!(
        ringed_with(cx, window, &switch, ring),
        "the focused switch draws the ring"
    );
}

// C31: one Shift+Tab from Close lands on the last row's `…` below the fold, and the page scrolls
// the control the keyboard reached fully into view.
#[gpui_kit::test]
fn shift_tab_from_close_brings_the_last_row_into_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(1120.), gpui_kit::px(720.)),
    );
    cx.run_until_parked();
    for index in 0..12 {
        cx.update(|cx| {
            Workspace::dispatch(
                add(&ProjectId("prj_kagan".into()), &format!("Run {index}"), 60),
                cx,
            )
        })
        .detach();
    }
    cx.run_until_parked();
    open_page(cx, None);
    let last = rows(cx).last().expect("twelve rows").id.clone();
    cx.simulate_keystrokes(window, "shift-tab");
    cx.run_until_parked();
    redraw(cx, window);
    let menu = format!("automation-menu-{last}");
    assert_eq!(
        focused_of(cx, window, &menu),
        Some(true),
        "Shift+Tab from Close reaches the last automation's menu"
    );
    let field = bounds_of(cx, window, &menu);
    let viewport = bounds_of(cx, window, "automations-scroll");
    assert!(
        field.top() >= viewport.top() && field.bottom() <= viewport.bottom(),
        "the control the keyboard landed on is fully in view: {field:?} in {viewport:?}"
    );
}

// A: the form is one 640-point column, centred in the page at every width.
#[gpui_kit::test]
fn the_form_is_a_640_point_column_centred_at_every_width(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-{id}"));
    for (width, height) in [(1120., 720.), (1440., 900.), (2560., 1440.)] {
        cx.simulate_window_resize(
            window,
            gpui_kit::size(gpui_kit::px(width), gpui_kit::px(height)),
        );
        cx.run_until_parked();
        redraw(cx, window);
        let column = bounds_of(cx, window, "automation-page");
        let page = bounds_of(cx, window, "automations-scroll");
        assert_eq!(
            f32::from(column.size.width),
            640.,
            "the form is 640 points wide at {width}"
        );
        let left = f32::from(column.left() - page.left());
        let right = f32::from(page.right() - column.right());
        assert!(
            (left - right).abs() < 0.5,
            "the form is centred at {width}: {left} left, {right} right"
        );
    }
}

// The form's keyboard ring, from its name to its commit: When, Agent, Folder, Options, Prompt,
// then Cancel and Save. Each stop is a control's own tab stop, so the list names what it may be.
#[gpui_kit::test]
fn the_form_ring_walks_when_agent_folder_options_prompt_then_the_foot(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| {
        Workspace::dispatch(
            add_chat(&ProjectId("prj_kagan".into()), "Morning", Vec::new()),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();
    click(cx, window, &format!("automation-{id}"));
    replace_into(cx, window, "automation-name", "Morning, renamed");
    assert_eq!(
        focused_of(cx, window, "automation-name"),
        Some(true),
        "the walk starts on the name"
    );
    let stops: [(&str, &[&str]); 10] = [
        ("name", &["automation-name"]),
        ("when", &["automation-when-kind"]),
        ("minutes", &["automation-minutes"]),
        ("agent", &["automation-program"]),
        ("run as", &["automation-link"]),
        ("folder", &["automation-folder"]),
        (
            "options",
            &["automation-options", "automation-options-input"],
        ),
        ("prompt", &["automation-text", "automation-text-editor"]),
        ("cancel", &["automation-cancel"]),
        ("save", &["automation-save"]),
    ];
    let mut walked: Vec<&str> = Vec::new();
    for _ in 0..12 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        redraw(cx, window);
        let reached = stops.iter().find(|(_, ids)| {
            ids.iter()
                .any(|id| focused_of(cx, window, id) == Some(true))
        });
        if let Some((name, _)) = reached
            && walked.last() != Some(name)
        {
            walked.push(name);
        }
    }
    let ring: Vec<&str> = stops.iter().skip(1).map(|(name, _)| *name).collect();
    assert_eq!(
        walked, ring,
        "Tab walks When, Agent, Folder, Options, Prompt, then Cancel and Save"
    );
}

// The time takes no free text: a day is an hour menu and a minute menu, and an interval is a
// menu of spans. Only a cron expression keeps a text field, because an expression is text.
#[gpui_kit::test]
fn the_time_is_picked_from_menus_and_takes_no_free_text(cx: &mut TestAppContext) {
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
    open_page(cx, None);
    click(cx, window, "automation-new");
    assert!(
        present(cx, window, "automation-hour") && present(cx, window, "automation-minute"),
        "a new day picks its hour and minute from menus"
    );
    assert!(
        !present(cx, window, "automation-when-input"),
        "a day's time has no text field"
    );
    pick_clock(cx, window, "09", "05");
    assert_eq!(
        value_of(cx, window, "automation-summary").as_deref(),
        Some("Every day at 09:05 · test-shell · Kagan project"),
        "the picked time reads in the summary"
    );
    click(cx, window, "automation-when-kind");
    click(cx, window, "automation-when-Every N minutes");
    cx.run_until_parked();
    assert!(
        present(cx, window, "automation-minutes") && !present(cx, window, "automation-when-input"),
        "an interval picks its span from a menu"
    );
}

// The list's controls are drawn at rest: a row's switch and its menu show without a hover.
#[gpui_kit::test]
fn a_rows_switch_and_menu_are_drawn_at_rest(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Morning", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    redraw(cx, window);
    let id = rows(cx)[0].id.clone();
    assert_eq!(
        visible_of(cx, window, &format!("automation-switch-{id}")),
        Some(true),
        "the switch is drawn before the pointer reaches the row"
    );
    assert_eq!(
        visible_of(cx, window, &format!("automation-menu-{id}")),
        Some(true),
        "the menu is drawn before the pointer reaches the row"
    );
}

// The cron reader says a clock every day or every weekday, and keeps any other cron as written.
#[gpui_kit::test]
fn the_cron_reader_says_weekday_clocks_and_keeps_other_cron_as_written(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    for (name, expression) in [("Standup", "30 9 * * 1-5"), ("Odd", "0 9 * * 1,3")] {
        let op = Op::Automation(AutomationOp::Add {
            name: name.into(),
            body: "ping".into(),
            project_id: ProjectId("prj_kagan".into()),
            program: program().into(),
            link: Link::Terminal,
            every: None,
            daily: None,
            weekdays: None,
            cron: Some(expression.into()),
            in_minutes: None,
            environment: EnvironmentSpec::ProjectDefault,
            options: Vec::new(),
        });
        cx.update(|cx| Workspace::dispatch(op, cx)).detach();
        cx.run_until_parked();
    }
    open_page(cx, None);
    let stored = rows(cx);
    let standup = stored
        .iter()
        .find(|row| row.name == "Standup")
        .expect("a row");
    let odd = stored.iter().find(|row| row.name == "Odd").expect("a row");
    assert!(
        value_of(cx, window, &format!("automation-{}", standup.id))
            .is_some_and(|said| said.contains("Every weekday at 09:30")),
        "a weekday clock reads in words"
    );
    assert!(
        value_of(cx, window, &format!("automation-{}", odd.id))
            .is_some_and(|said| said.contains("Cron 0 9 * * 1,3")),
        "any other cron stays as written"
    );
}

// The empty page's one message sits in the centre of the page, not on its left edge.
#[gpui_kit::test]
fn the_empty_page_is_centred_at_a_wide_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(1440.), gpui_kit::px(900.)),
    );
    cx.run_until_parked();
    open_page(cx, None);
    redraw(cx, window);
    let empty = bounds_of(cx, window, "automations-empty");
    let page = bounds_of(cx, window, "automations-scroll");
    let centre_of_empty = f32::from(empty.left() + empty.size.width / 2.);
    let centre_of_page = f32::from(page.left() + page.size.width / 2.);
    assert!(
        (centre_of_empty - centre_of_page).abs() < 1.,
        "the empty message is centred: {centre_of_empty} against the page's {centre_of_page}"
    );
}

// The foot's actions stay at the column's right edge whether or not a word is missing, so Create
// does not jump to the left once the sentence is complete.
#[gpui_kit::test]
fn create_stays_at_the_column_edge_once_the_sentence_is_complete(cx: &mut TestAppContext) {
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
    type_into(cx, window, "automation-name", "Morning");
    type_into(cx, window, "automation-text", "ping");
    pick_clock(cx, window, "09", "00");
    redraw(cx, window);
    let column = bounds_of(cx, window, "automation-page");
    let save = bounds_of(cx, window, "automation-save");
    let gap = f32::from(column.right() - save.right());
    assert!(
        gap.abs() < 1.,
        "Create sits at the column's right edge: {gap} points short"
    );
}

// An hour picked alone leaves the minute unpicked and Create away until the minute is picked too,
// so the default minute is never shown as a value the person chose.
#[gpui_kit::test]
fn picking_only_the_hour_leaves_the_minute_unpicked(cx: &mut TestAppContext) {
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
    type_into(cx, window, "automation-name", "Morning");
    type_into(cx, window, "automation-text", "ping");
    click(cx, window, "automation-hour");
    click(cx, window, "automation-hour-09");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "automation-minute").as_deref(),
        Some("--"),
        "an unpicked minute reads --"
    );
    assert!(
        !present(cx, window, "automation-save"),
        "Create waits for the minute"
    );
    let missing = value_of(cx, window, "automation-missing").unwrap_or_default();
    assert!(missing.contains("Pick a time."), "{missing}");
    click(cx, window, "automation-minute");
    click(cx, window, "automation-minute-05");
    cx.run_until_parked();
    assert_eq!(
        value_of(cx, window, "automation-minute").as_deref(),
        Some("05"),
        "the picked minute reads 05"
    );
    assert!(
        present(cx, window, "automation-save"),
        "Create appears once both parts are picked"
    );
}

// The clock's two triggers name themselves in plain words, not by their element ids.
#[gpui_kit::test]
fn the_hour_and_minute_triggers_read_as_hour_and_minute(cx: &mut TestAppContext) {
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
    assert_eq!(label(cx, window, "automation-hour"), "Hour");
    assert_eq!(label(cx, window, "automation-minute"), "Minute");
}

#[gpui_kit::test]
fn delete_cancel_keeps_automation_without_questions_drawer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Nightly", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();

    click(cx, window, &format!("automation-menu-{id}"));
    click(cx, window, "automation-delete");
    wait_until(cx, |cx| shows(cx, window, "automation-delete-confirm"));
    assert!(shows(cx, window, "automation-delete-cancel"));
    assert!(!shows(cx, window, "right-sidebar"));
    assert!(!shows(cx, window, "right-overlay-panel"));

    click(cx, window, "automation-delete-cancel");
    cx.run_until_parked();
    assert_eq!(rows(cx).len(), 1, "Cancel kept the automation");
    assert!(!shows(cx, window, "right-sidebar"));
    assert!(!shows(cx, window, "right-overlay-panel"));
}

#[gpui_kit::test]
fn delete_confirm_removes_automation_without_questions_drawer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.run_until_parked();
    cx.update(|cx| Workspace::dispatch(add(&ProjectId("prj_kagan".into()), "Nightly", 60), cx))
        .detach();
    cx.run_until_parked();
    open_page(cx, None);
    let id = rows(cx)[0].id.clone();

    click(cx, window, &format!("automation-menu-{id}"));
    click(cx, window, "automation-delete");
    wait_until(cx, |cx| shows(cx, window, "automation-delete-confirm"));
    click(cx, window, "automation-delete-confirm");
    wait_until(cx, |cx| rows(cx).is_empty());
    assert!(!shows(cx, window, "right-sidebar"));
    assert!(!shows(cx, window, "right-overlay-panel"));
}
