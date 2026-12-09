use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext, px, size};
use kg_core::{Target, Updater, Workspace, WorkspaceEvent};
use kg_domain::{
    Event, EventKind, InteractionOption, Op, Plugin, PluginId, PluginOp, ProjectId, ThreadId,
    ThreadOp, Timestamp, TurnOutcome, UpdateState,
};
#[cfg(unix)]
use kg_domain::{OpResult, WindowOp};

use crate::kagan::ActivityPart;
use crate::kagan::screen_read;
use crate::tests::kagan::{
    click, focused_of, label, open, open_with_plugins_then, role_of, run_shell, shown, shows,
    value_of, wait_until,
};
#[cfg(unix)]
use crate::tests::kagan::{thread_record, wait_for_output};

#[cfg(unix)]
use crate::tests::kagan::run_program;

fn bounds_of(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> (f32, f32, f32, f32) {
    cx.update_window(window, |_, window, _| {
        let Some(bounds) =
            crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
                .map(|element| element.bounds)
        else {
            return (0., 0., 0., 0.);
        };
        (
            bounds.origin.x.as_f32(),
            bounds.origin.y.as_f32(),
            bounds.size.width.as_f32(),
            bounds.size.height.as_f32(),
        )
    })
    .unwrap()
}

fn mark_read(cx: &mut TestAppContext, id: &ThreadId) {
    let task =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::MarkRead { id: id.clone() }), cx));
    cx.foreground_executor().block_test(task).unwrap();
    cx.run_until_parked();
}

fn raise(cx: &mut TestAppContext, id: &ThreadId, title: &str) -> gpui_kit::Task<TestAnswer> {
    let options = vec![InteractionOption {
        id: "yes".into(),
        label: "Yes".into(),
        description: None,
        role: None,
    }];
    let asked = cx.update(|cx| Workspace::ask(id, title.into(), options, cx));
    cx.run_until_parked();
    asked
}

type TestAnswer = std::result::Result<String, kg_domain::OpError>;

const STATUS: &str = "dev.test.status";
const STATUS_ITEM: &str = "activity-plugin-dev.test.status";

fn install_status(data: &std::path::Path) {
    install_status_plugin(data, STATUS, "Usage", "42%");
}

fn install_status_plugin(data: &std::path::Path, id: &str, title: &str, text: &str) {
    install_status_plugin_with(data, id, title, None, text);
}

// `command` is one of the plugin's own commands, run when the strip line is clicked.
fn install_status_plugin_with(
    data: &std::path::Path,
    id: &str,
    title: &str,
    command: Option<&str>,
    text: &str,
) {
    let root = data.join(id.rsplit('.').next().unwrap_or(id));
    std::fs::create_dir(&root).unwrap();
    let mut status = serde_json::json!({ "title": title });
    let mut commands = serde_json::json!([]);
    if let Some(command) = command {
        status["command"] = command.into();
        commands = serde_json::json!([{ "id": command, "title": "Refresh usage" }]);
    }
    let manifest = serde_json::json!({
        "id": id,
        "name": "Status",
        "version": "1.0.0",
        "kagan": ">=0.1.0",
        "entry": "main.js",
        "instructions": "Show a line in the activity strip.",
        "powers": {},
        "commands": commands,
        "ui": { "status": status },
        "tools": [{
            "name": "status",
            "description": "Change the status line",
            "input": "schemas/any.json",
            "scope": "all"
        }]
    });
    std::fs::write(root.join("kagan.json"), manifest.to_string()).unwrap();
    std::fs::write(
        root.join("main.js"),
        format!(
            r#"import {{ View }} from "gpui-kit";
import {{ next, reply }} from "kagan/jobs";
import {{ setStatus }} from "kagan/host";
export default class Plugin extends View {{
  init(_props, cx) {{
    setStatus({text}, {{ tone: "busy" }});
    cx.spawn(async () => {{
      for (;;) {{
        const job = await next();
        if (job.kind === "tool" && job.name === "status") {{
          setStatus(job.input.text);
          reply(job.id, {{ text: "ok" }});
        }} else {{
          reply(job.id, {{ text: "ok" }});
        }}
      }}
    }});
  }}
}}
"#,
            text = serde_json::to_string(text).unwrap(),
        ),
    )
    .unwrap();
    std::fs::create_dir(root.join("schemas")).unwrap();
    std::fs::write(root.join("schemas/any.json"), r#"{"type":"object"}"#).unwrap();
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .insert_plugin(&Plugin {
            id: PluginId(id.into()),
            source: root.display().to_string(),
            root,
            commit: None,
            enabled: true,
            approved: serde_json::json!({
                "powers": {},
                "folders": {},
                "status": title,
                "status_command": command.map(|id| serde_json::json!({ "id": id, "title": "Refresh usage" })),
            }),
            skills: Vec::new(),
            error: None,
        })
        .unwrap();
}

const TIMER: &str = "dev.test.push";
pub(super) const TIMER_ITEM: &str = "activity-plugin-dev.test.push";

pub(super) fn install_timer_status(data: &std::path::Path) {
    let root = data.join("timer");
    std::fs::create_dir(&root).unwrap();
    let manifest = serde_json::json!({
        "id": TIMER,
        "name": "Push",
        "version": "1.0.0",
        "kagan": ">=0.1.0",
        "entry": "main.js",
        "instructions": "Push a line in the activity strip.",
        "powers": {},
        "ui": { "status": { "title": "Push" } }
    });
    std::fs::write(root.join("kagan.json"), manifest.to_string()).unwrap();
    std::fs::write(
        root.join("main.js"),
        r#"import { View } from "gpui-kit";
import { setStatus } from "kagan/host";
export default class Plugin extends View {
  init(_props, cx) {
    setStatus("42%", { tone: "busy" });
    cx.timer.after(100, () => setStatus("77%"));
  }
}
"#,
    )
    .unwrap();
    let store = kg_store::Store::open(data.join("kagan.sqlite3")).unwrap();
    store
        .insert_plugin(&Plugin {
            id: PluginId(TIMER.into()),
            source: root.display().to_string(),
            root,
            commit: None,
            enabled: true,
            approved: serde_json::json!({"powers": {}, "folders": {}, "status": "Push"}),
            skills: Vec::new(),
            error: None,
        })
        .unwrap();
}

#[cfg(unix)]
fn busy_program() -> String {
    "/bin/sh -c \"printf '\\033]0;\\342\\240\\213 working\\007'; sleep 30\"".into()
}

// The quiet line is the log's door at rest, so a test opens the log without a busy program.
#[cfg(unix)]
fn open_log(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.dispatch_action(window, crate::kagan::ToggleActivityLog);
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "activity-log"));
}

fn offer_update(cx: &mut TestAppContext, dir: &std::path::Path) {
    cx.update(|cx| {
        Updater::global(cx).update(cx, |updater, cx| {
            updater.use_state(
                UpdateState::Available {
                    version: "99.0.0".into(),
                    notes: String::new(),
                },
                Target::find("macos", &dir.join("kagan"), None, None, &[]),
                cx,
            );
        });
    });
    cx.run_until_parked();
}

// The strip never takes the keyboard on its own: no control of it holds focus.
fn assert_strip_holds_no_keyboard(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &gpui_kit::Entity<crate::kagan::Kagan>,
) {
    for (id, part) in [
        ("activity-update", ActivityPart::Update),
        ("activity-install", ActivityPart::Install),
        ("activity-toggle", ActivityPart::Log),
    ] {
        let focus = cx.update(|cx| kagan.read(cx).activity_focus(part));
        let held = cx
            .update_window(window, |_, window, _| focus.is_focused(window))
            .unwrap();
        assert!(!held, "{id} holds the keyboard");
        assert_ne!(focused_of(cx, window, id), Some(true), "{id} shows focus");
    }
}

fn terminal_focused(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &gpui_kit::Entity<crate::kagan::Kagan>,
) -> bool {
    cx.update_window(window, |_, window, cx| {
        screen_read::terminal_focused(kagan.read(cx), window, cx)
    })
    .unwrap()
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_foot_keeps_one_quiet_line_until_an_agent_works(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    // Decision 412: with nothing running the foot keeps its one line, so the log has an anchor.
    assert!(shows(cx, window, "activity-strip"));
    assert!(shows(cx, window, "activity-toggle"));
    let (_, _, _, height) = bounds_of(cx, window, "activity-toggle");
    assert!(height > 0., "the quiet line takes no height");
    assert!(shows(cx, window, "activity-summary"));
    assert_eq!(
        value_of(cx, window, "activity-summary").as_deref(),
        Some("Quiet"),
        "the line at rest does not say Quiet"
    );
    assert!(!shows(cx, window, "activity-log"));
    assert!(!shows(cx, window, "activity-needs"));
    assert!(!shows(cx, window, "activity-update"));

    // The reported control is the door itself, not a wider box around its word.
    click(cx, window, "activity-toggle");
    wait_until(cx, |cx| shows(cx, window, "activity-log"));
    crate::tests::kagan::press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "activity-log"));

    let id = run_program(cx, &busy_program());
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        value_of(cx, window, "activity-summary").as_deref() == Some("1 working")
    });
    assert!(shows(cx, window, "activity-toggle"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_open_strip_sits_under_the_center_and_inside_the_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_log(cx, window);
    assert_open_strip_clears_center(cx, window);
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_open_strip_clears_the_center_at_the_minimum_height(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(1120.), px(360.)));
    cx.run_until_parked();
    open_log(cx, window);
    assert_open_strip_clears_center(cx, window);
}

#[cfg(unix)]
fn assert_open_strip_clears_center(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let (strip_x, _, strip_width, _) = bounds_of(cx, window, "activity-strip");
    let (page_x, _, _, _) = bounds_of(cx, window, "page");
    assert!(
        strip_x + strip_width <= page_x + 0.5,
        "the foot ends at {} but the page starts at {page_x}",
        strip_x + strip_width
    );
    assert!(shows(cx, window, "activity-log"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_working_line_is_status_and_its_only_door(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_program(cx, &busy_program());
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        value_of(cx, window, "activity-summary").as_deref() == Some("1 working")
    });
    assert_eq!(
        role_of(cx, window, "activity-summary"),
        Some(gpui_kit::Role::Status)
    );
    assert_eq!(
        role_of(cx, window, "activity-toggle"),
        Some(gpui_kit::Role::Button)
    );
    assert!(!shows(cx, window, "activity-log"));
}

// One ended turn, as the workspace announces the ends the log keeps.
fn ended(cx: &mut TestAppContext, id: &ThreadId, seq: u64) {
    cx.update(|cx| {
        let now = Workspace::global(cx).read(cx).clock_now(cx);
        let at = Timestamp(now.0 + i64::try_from(seq).unwrap_or(i64::MAX));
        Workspace::global(cx).update(cx, |_, cx| {
            cx.emit(WorkspaceEvent::Event {
                event: Box::new(Event {
                    thread_id: id.clone(),
                    seq,
                    at,
                    kind: EventKind::TurnEnded {
                        outcome: TurnOutcome::Completed,
                        error: None,
                    },
                }),
                project_id: ProjectId("prj_kagan".into()),
            });
        });
    });
}

// Twenty finished turns keep eight whole 28 pt rows and scroll the rest, instead of shrinking
// them. The rows come from the workspace's own end events, so the test reads layout and starts
// no program: real program time is not layout.
#[gpui_kit::test]
fn the_log_keeps_eight_rows_and_scrolls_the_rest(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.dispatch_action(window, crate::kagan::ToggleActivityLog);
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "activity-log"));
    let id = ThreadId("thr_log".into());
    for seq in 0..20 {
        ended(cx, &id, seq);
    }
    wait_until(cx, |cx| shows(cx, window, "activity-row-19"));
    for n in 0..20 {
        let (_, _, _, height) = bounds_of(cx, window, &format!("activity-row-{n}"));
        assert!((height - 28.).abs() < 0.5, "row {n} is {height} high");
    }
    let (_, _, _, list) = bounds_of(cx, window, "activity-scroll");
    assert!((list - 8. * 28.).abs() < 0.5, "the list is {list} high");
    let (_, _, _, card) = bounds_of(cx, window, "activity-log");
    assert!(
        card < list + 60.,
        "the card grew to {card} for a {list} list"
    );
}

// One stop is one end, so the log writes one row for it.
#[cfg(unix)]
#[gpui_kit::test]
fn a_stop_writes_one_row(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let busy = run_program(cx, &busy_program());
    click(cx, window, &format!("thread-{}", busy.0));
    open_log(cx, window);
    let stopped =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Stop { id: busy.clone() }), cx));
    cx.foreground_executor().block_test(stopped).unwrap();
    wait_for_output(cx, &kagan, |cx| {
        label(cx, window, "activity-row-0-event") == "Stopped"
    });
    assert!(
        !shows(cx, window, "activity-row-1"),
        "the stop wrote a second row"
    );
}

// One real run writes one row saying it finished. Enter on that row opens its thread, reached by
// the keyboard alone.
#[cfg(unix)]
#[gpui_kit::test]
fn a_real_run_writes_one_row_and_enter_opens_that_thread(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let busy = run_program(cx, &busy_program());
    click(cx, window, &format!("thread-{}", busy.0));
    open_log(cx, window);
    let done = run_program(cx, "sh -c 'exit 0'");
    let title = thread_record(cx, &done).title;
    wait_for_output(cx, &kagan, |cx| {
        shows(cx, window, "activity-row-0") && label(cx, window, "activity-row-0") == title
    });
    assert_eq!(label(cx, window, "activity-row-0-event"), "Finished");
    let mut reached = false;
    for _ in 0..6 {
        if focused_of(cx, window, "activity-row-0") == Some(true) {
            reached = true;
            break;
        }
        crate::tests::kagan::press_key(cx, window, "tab");
    }
    assert!(reached, "Tab never reached the log's first row");
    crate::tests::kagan::press_key(cx, window, "enter");
    wait_until(cx, |cx| shown(cx, &kagan) == Some(done.clone()));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_open_log_says_nothing_has_happened_yet(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_log(cx, window);
    assert!(shows(cx, window, "activity-empty"));
    assert_eq!(
        label(cx, window, "activity-empty"),
        "Nothing has happened yet."
    );
    assert!(!shows(cx, window, "activity-row-0"));
    assert_eq!(
        label(cx, window, "activity-clear"),
        "Clear",
        "the Clear control has no name"
    );
}

// A long event is cut inside the row, with the whole of it in its tooltip, and it never takes
// the title's width or the row's height.
#[cfg(unix)]
#[gpui_kit::test]
fn a_long_event_is_cut_inside_its_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let reason = "a reason that is far too long for one 360 point row ".repeat(8);
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |_, cx| {
            cx.emit(kg_core::WorkspaceEvent::AutomationPaused(
                "Morning".into(),
                reason.clone(),
            ));
        });
    });
    open_log(cx, window);
    wait_until(cx, |cx| shows(cx, window, "activity-row-0"));
    let row = bounds_of(cx, window, "activity-row-0");
    let event = bounds_of(cx, window, "activity-row-0-event");
    let title = bounds_of(cx, window, "activity-row-0-title");
    assert!((row.3 - 28.).abs() < 0.5, "the row is {} high", row.3);
    assert!(
        event.0 + event.2 <= row.0 + row.2 + 0.5,
        "the event runs past its row"
    );
    assert!(
        title.2 > 0.,
        "the title lost its width: title {title:?} event {event:?} row {row:?}"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_busy_agent_shows_in_the_summary_and_the_log_has_nothing_yet(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let id = run_program(cx, &busy_program());
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        value_of(cx, window, "activity-summary").as_deref() == Some("1 working")
    });
    assert!(
        terminal_focused(cx, window, &kagan),
        "a turn moved the keyboard"
    );
    assert_strip_holds_no_keyboard(cx, window, &kagan);

    assert!(!shows(cx, window, "activity-update"));
    offer_update(cx, data.path());
    assert!(shows(cx, window, "activity-update"));
    assert!(
        terminal_focused(cx, window, &kagan),
        "an update moved the keyboard"
    );
    click(cx, window, "activity-update");
    click(cx, window, "update-hide");
    assert!(
        !shows(cx, window, "activity-update"),
        "Not now silenced the center notice but not the strip"
    );

    open_log(cx, window);
    assert!(
        shows(cx, window, "activity-empty"),
        "a turn starting is not something the log says happened"
    );
}

#[gpui_kit::test]
fn a_question_on_the_shown_thread_is_not_counted(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    mark_read(cx, &id);
    click(cx, window, &format!("thread-{}", id.0));

    let asked = raise(cx, &id, "Shown?");
    assert!(
        !shows(cx, window, "activity-needs"),
        "the strip counted the thread on screen, which NextThreadNeedingYou skips"
    );
    drop(asked);
}

#[gpui_kit::test]
fn a_waiting_question_shows_and_its_click_opens_the_next_thread_needing_you(
    cx: &mut TestAppContext,
) {
    let (kagan, window, _data) = open(cx);
    let oldest = run_shell(cx);
    let newest = run_shell(cx);
    let current = run_shell(cx);
    for id in [&oldest, &newest, &current] {
        mark_read(cx, id);
    }
    click(cx, window, &format!("thread-{}", current.0));
    let asked = raise(cx, &oldest, "First?");
    let second = raise(cx, &newest, "Second?");
    wait_until(cx, |cx| {
        value_of(cx, window, "activity-needs").as_deref() == Some("2")
    });
    click(cx, window, "activity-needs");
    let opened = shown(cx, &kagan);
    assert!(
        opened == Some(oldest.clone()) || opened == Some(newest.clone()),
        "the click opened {opened:?}, not a thread needing you"
    );
    assert!(
        !shows(cx, window, "activity-log"),
        "the needs-you click only navigates"
    );
    drop((asked, second));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_log_button_opens_the_log_and_escape_closes_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_program(cx, &busy_program());
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        value_of(cx, window, "activity-summary").as_deref() == Some("1 working")
    });

    open_log(cx, window);
    assert!(shows(cx, window, "activity-log"));
    assert_eq!(
        value_of(cx, window, "activity-toggle").as_deref(),
        Some("shown")
    );
    assert_strip_holds_no_keyboard(cx, window, &kagan);
    let (x, _, width, _) = bounds_of(cx, window, "activity-log");
    assert!((width - 360.).abs() < 0.5, "the log is {width} wide");
    assert!(x >= 0., "the log starts left of the window at {x}");
    let (_, _, _, height) = bounds_of(cx, window, "activity-strip");
    assert!(
        height <= 32.,
        "the log floats over the page rather than growing the strip: {height}"
    );

    // A person's click focuses the toggle; the test click does not, so focus it the same way.
    let focus = cx.update(|cx| kagan.read(cx).activity_focus(ActivityPart::Log));
    cx.update_window(window, |_, window, cx| window.focus(&focus, cx))
        .unwrap();
    crate::tests::kagan::press_key(cx, window, "escape");
    assert!(!shows(cx, window, "activity-log"));
    assert_eq!(
        value_of(cx, window, "activity-toggle").as_deref(),
        Some("hidden")
    );
}

// Starts an install of a new plugin folder. The install waits for the person's OK.
#[cfg(unix)]
fn start_install(
    cx: &mut TestAppContext,
    folder: &std::path::Path,
) -> gpui_kit::Task<Result<OpResult, kg_domain::OpError>> {
    let created = cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::New {
                name: "widget".into(),
                dir: Some(folder.to_path_buf()),
            }),
            cx,
        )
    });
    assert!(matches!(
        cx.foreground_executor().block_test(created),
        Ok(OpResult::Files(_))
    ));
    let source = folder.display().to_string();
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::Install {
                source,
                plugin: None,
                thread_id: None,
            }),
            cx,
        )
    })
}

#[cfg(unix)]
fn assert_log_toggle_inside(cx: &mut TestAppContext, window: AnyWindowHandle) {
    assert!(
        shows(cx, window, "activity-toggle"),
        "the log toggle is not drawn"
    );
    let (x, _, width, _) = bounds_of(cx, window, "activity-toggle");
    let viewport_width = cx
        .update_window(window, |_, window, _| {
            f32::from(window.viewport_size().width)
        })
        .unwrap();
    assert!(
        x >= 0. && x + width <= viewport_width + 0.5,
        "the log toggle spans {x}..{} of {viewport_width}",
        x + width
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_plugin_install_names_a_plugin_and_keeps_the_path_off_the_line(cx: &mut TestAppContext) {
    let (kagan, window, data) = open_with_plugins_then(cx, |_| {});
    cx.run_until_parked();
    let folder = data.path().join("widget");
    let install = start_install(cx, &folder);
    let source = folder.display().to_string();
    wait_until(cx, |cx| {
        cx.update(|cx| Workspace::global(cx).read(cx).approvals().count()) == 1
    });
    assert!(shows(cx, window, "activity-install"));
    assert_eq!(
        label(cx, window, "activity-install"),
        "Waiting to install widget",
        "the strip names the plugin, never the raw path {source}"
    );
    assert!(
        !label(cx, window, "activity-install").contains(&source),
        "the install line shows a source path"
    );
    open_log(cx, window);

    click(cx, window, "activity-install");
    assert!(
        cx.update(|cx| screen_read::in_settings(kagan.read(cx))),
        "the Installing button opens Settings"
    );
    crate::tests::kagan::press_key(cx, window, "escape");
    cx.run_until_parked();

    let approval = cx
        .update(|cx| {
            Workspace::global(cx)
                .read(cx)
                .approvals()
                .next()
                .map(|approval| approval.id.clone())
        })
        .expect("the install question waits");
    let answered = cx.update(|cx| Workspace::answer_standalone(approval, "approve".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    cx.foreground_executor().block_test(install).unwrap();
    cx.run_until_parked();
    assert!(!shows(cx, window, "activity-install"));
    open_log(cx, window);
    wait_until(cx, |cx| shows(cx, window, "activity-row-0"));
    assert_eq!(label(cx, window, "activity-row-0"), "widget");
    assert_eq!(label(cx, window, "activity-row-0-event"), "Installed");
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_open_strip_keeps_its_log_across_a_thread_switch(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let first = run_program(cx, &busy_program());
    click(cx, window, &format!("thread-{}", first.0));
    open_log(cx, window);
    wait_until(cx, |cx| shows(cx, window, "activity-empty"));

    let (kagan, second) = {
        let second = run_shell(cx);
        wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", second.0)));
        (kagan, second)
    };
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.select(second.clone(), window, cx));
    })
    .unwrap();
    wait_until(cx, |cx| shown(cx, &kagan) == Some(second.clone()));
    wait_until(cx, |cx| {
        shows(cx, window, "activity-strip") && shows(cx, window, "activity-log")
    });
    assert!(shows(cx, window, "activity-empty"));
}

#[gpui_kit::test]
fn a_plugin_status_item_is_one_text_line_in_the_strip(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open_with_plugins_then(cx, install_status);
    wait_until(cx, |cx| shows(cx, window, STATUS_ITEM));
    assert_eq!(
        role_of(cx, window, STATUS_ITEM),
        Some(gpui_kit::Role::Status)
    );
    assert_eq!(label(cx, window, STATUS_ITEM), "Usage");
    assert_eq!(value_of(cx, window, STATUS_ITEM).as_deref(), Some("42%"));
    assert_eq!(focused_of(cx, window, STATUS_ITEM), None);
    assert_strip_holds_no_keyboard(cx, window, &kagan);
}

#[gpui_kit::test]
fn the_plugin_status_preference_hides_and_shows_every_item(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_status);
    wait_until(cx, |cx| shows(cx, window, STATUS_ITEM));

    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-installed");
    click(cx, window, "plugin-status");
    wait_until(cx, |cx| {
        crate::tests::settings::page::saved(cx, "plugin-status") == serde_json::json!(false)
    });
    crate::tests::kagan::press_key(cx, window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, STATUS_ITEM));

    click(cx, window, "settings-gear");
    click(cx, window, "settings-section-installed");
    click(cx, window, "plugin-status");
    wait_until(cx, |cx| {
        crate::tests::settings::page::saved(cx, "plugin-status") == serde_json::json!(true)
    });
    crate::tests::kagan::press_key(cx, window, "escape");
    cx.run_until_parked();
    assert!(shows(cx, window, STATUS_ITEM));
}

#[gpui_kit::test]
fn the_strip_shows_plugin_items_at_every_width(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_status);
    cx.simulate_window_resize(window, size(px(696.), px(720.)));
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, STATUS_ITEM));
}

#[gpui_kit::test]
fn disabling_the_plugin_removes_its_item(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_status);
    wait_until(cx, |cx| shows(cx, window, STATUS_ITEM));

    let disabled = cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::Disable {
                id: PluginId(STATUS.into()),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(disabled).unwrap();
    wait_until(cx, |cx| !shows(cx, window, STATUS_ITEM));
}

#[gpui_kit::test]
fn a_timer_push_redraws_the_strip_without_a_workspace_event(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, install_timer_status);
    wait_until(cx, |cx| shows(cx, window, TIMER_ITEM));
    assert_eq!(value_of(cx, window, TIMER_ITEM).as_deref(), Some("42%"));
    wait_until(cx, |cx| {
        value_of(cx, window, TIMER_ITEM).as_deref() == Some("77%")
    });
}

#[gpui_kit::test]
fn four_long_items_fit_beside_the_summary_at_720(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| {
        for number in 1..=4 {
            install_status_plugin(
                data,
                &format!("dev.test.status{number}"),
                &format!("Usage {number}"),
                &"x".repeat(120),
            );
        }
    });
    cx.simulate_window_resize(window, size(px(720.), px(720.)));
    cx.run_until_parked();
    let names: Vec<String> = (1..=4)
        .map(|number| format!("activity-plugin-dev.test.status{number}"))
        .collect();
    wait_until(cx, |cx| names.iter().all(|name| shows(cx, window, name)));

    let (strip_x, _, strip_width, _) = bounds_of(cx, window, "activity-strip");
    for name in &names {
        let (x, _, width, height) = bounds_of(cx, window, name);
        assert!(width > 0. && height > 0., "{name} has no bounds");
        assert!(
            x + width <= strip_x + strip_width + 0.5,
            "{name} ends at {} past the strip's right edge {}",
            x + width,
            strip_x + strip_width
        );
    }
}

#[gpui_kit::test]
fn the_strip_draws_four_of_five_items(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| {
        for number in 1..=5 {
            install_status_plugin(
                data,
                &format!("dev.test.status{number}"),
                &format!("Usage {number}"),
                "42%",
            );
        }
    });
    cx.simulate_window_resize(window, size(px(1400.), px(720.)));
    cx.run_until_parked();
    let names: Vec<String> = (1..=5)
        .map(|number| format!("activity-plugin-dev.test.status{number}"))
        .collect();
    wait_until(cx, |cx| {
        names[..4].iter().all(|name| shows(cx, window, name))
    });
    assert!(!shows(cx, window, &names[4]), "the fifth item was drawn");
    let kept = cx.read(|cx| {
        kg_plugins::PluginStrip::global(cx).map_or_default(|strip| strip.read(cx).items().count())
    });
    assert_eq!(kept, 5, "the host dropped an item instead of the strip");
}

#[gpui_kit::test]
fn a_question_does_not_take_the_keyboard_or_open_the_strip(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let asking = run_shell(cx);
    let shown_thread = run_shell(cx);
    for id in [&asking, &shown_thread] {
        mark_read(cx, id);
    }
    click(cx, window, &format!("thread-{}", shown_thread.0));
    assert!(terminal_focused(cx, window, &kagan));

    let asked = raise(cx, &asking, "Second?");
    assert!(
        terminal_focused(cx, window, &kagan),
        "the question moved the keyboard"
    );
    assert_strip_holds_no_keyboard(cx, window, &kagan);
    assert!(!shows(cx, window, "activity-log"));
    drop(asked);
}

#[gpui_kit::test]
fn the_update_button_is_a_button_and_does_not_open_the_log(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    offer_update(cx, data.path());
    assert_eq!(
        role_of(cx, window, "activity-update"),
        Some(gpui_kit::Role::Button)
    );
    click(cx, window, "activity-update");
    assert!(!shows(cx, window, "activity-log"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn clicking_a_status_line_with_a_command_runs_that_command(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| {
        install_status_plugin_with(data, STATUS, "Usage", Some("usage.refresh"), "42%");
    });
    wait_until(cx, |cx| shows(cx, window, STATUS_ITEM));
    assert_eq!(
        role_of(cx, window, STATUS_ITEM),
        Some(gpui_kit::Role::Button)
    );
    assert_eq!(label(cx, window, STATUS_ITEM), "Usage");
    assert_eq!(value_of(cx, window, STATUS_ITEM).as_deref(), Some("42%"));
    let hint = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name(STATUS_ITEM.to_owned().into()))
                .and_then(|element| element.hint.map(|hint| hint.to_string()))
        })
        .unwrap()
        .unwrap_or_default();
    assert!(
        hint.contains("Refresh usage"),
        "the button says what it runs: {hint:?}"
    );

    click(cx, window, STATUS_ITEM);
    open_log(cx, window);
    assert_eq!(label(cx, window, "activity-row-0"), STATUS);
    assert_eq!(label(cx, window, "activity-row-0-event"), "Ran a command");
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_activity_log_op_shows_and_hides_the_log(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_program(cx, &busy_program());
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        value_of(cx, window, "activity-summary").as_deref() == Some("1 working")
    });
    let toggle = |cx: &mut TestAppContext| {
        let task = cx.update(|cx| Workspace::dispatch(Op::Window(WindowOp::ToggleActivityLog), cx));
        cx.foreground_executor().block_test(task).unwrap();
        cx.run_until_parked();
    };
    toggle(cx);
    wait_until(cx, |cx| shows(cx, window, "activity-log"));
    toggle(cx);
    wait_until(cx, |cx| !shows(cx, window, "activity-log"));
}

#[gpui_kit::test]
fn the_key_opens_the_log_with_nothing_running(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    assert!(shows(cx, window, "activity-strip"));
    let before = crate::tests::kagan::focused_name(cx, window);

    crate::tests::kagan::press_key(cx, window, "secondary-shift-y");
    wait_until(cx, |cx| shows(cx, window, "activity-log"));
    assert_eq!(
        label(cx, window, "activity-empty"),
        "Nothing has happened yet."
    );
    let (_, _, width, _) = bounds_of(cx, window, "activity-log");
    assert!((width - 360.).abs() < 0.5, "the log is {width} wide");

    // Opening takes the keyboard into the log, so Escape closes it from there.
    crate::tests::kagan::press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "activity-log"));
    assert!(
        shows(cx, window, "activity-strip"),
        "the quiet line outlived its log"
    );
    assert_eq!(crate::tests::kagan::focused_name(cx, window), before);

    crate::tests::kagan::press_key(cx, window, "secondary-shift-y");
    wait_until(cx, |cx| shows(cx, window, "activity-log"));
    crate::tests::kagan::press_key(cx, window, "secondary-shift-y");
    wait_until(cx, |cx| !shows(cx, window, "activity-log"));
}

#[cfg(unix)]
#[gpui_kit::test]
fn the_log_stays_open_when_the_count_falls_to_zero(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let busy = run_program(cx, &busy_program());
    click(cx, window, &format!("thread-{}", busy.0));
    wait_until(cx, |cx| {
        value_of(cx, window, "activity-summary").as_deref() == Some("1 working")
    });
    cx.dispatch_action(window, crate::kagan::ToggleActivityLog);
    cx.run_until_parked();
    wait_until(cx, |cx| shows(cx, window, "activity-log"));

    let stopped =
        cx.update(|cx| Workspace::dispatch(Op::Thread(ThreadOp::Stop { id: busy.clone() }), cx));
    cx.foreground_executor().block_test(stopped).unwrap();
    wait_until(cx, |cx| {
        value_of(cx, window, "activity-summary").as_deref() == Some("Quiet")
    });
    assert!(
        shows(cx, window, "activity-log"),
        "the log closed under the person when the count fell to 0"
    );
}

#[cfg(unix)]
#[gpui_kit::test]
fn long_plugin_command_items_keep_the_log_toggle_inside_the_window(cx: &mut TestAppContext) {
    let long = "word ".repeat(24);
    let long = long.trim_end();
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| {
        for n in 1..=4 {
            let command = format!("usage.refresh{n}");
            install_status_plugin_with(
                data,
                &format!("dev.test.long{n}"),
                "Usage",
                Some(&command),
                long,
            );
        }
    });
    cx.simulate_window_resize(window, size(px(720.), px(800.)));
    cx.run_until_parked();
    let id = run_program(cx, &busy_program());
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        value_of(cx, window, "activity-summary").as_deref() == Some("1 working")
    });
    open_log(cx, window);
    wait_until(cx, |cx| shows(cx, window, "activity-plugin-dev.test.long1"));
    assert_log_toggle_inside(cx, window);
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_long_install_source_keeps_the_log_toggle_inside_the_window(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_with_plugins_then(cx, |_| {});
    cx.run_until_parked();
    let folder = data.path().join("w".repeat(150));
    let _install = start_install(cx, &folder);
    wait_until(cx, |cx| {
        cx.update(|cx| Workspace::global(cx).read(cx).approvals().count()) == 1
    });
    cx.simulate_window_resize(window, size(px(696.), px(720.)));
    cx.run_until_parked();
    assert!(shows(cx, window, "activity-install"));
    let id = run_program(cx, &busy_program());
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| {
        value_of(cx, window, "activity-summary").as_deref() == Some("1 working")
    });
    assert_log_toggle_inside(cx, window);
}

#[gpui_kit::test]
fn plugin_items_past_the_four_show_as_a_count(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| {
        for number in 1..=5 {
            install_status_plugin(
                data,
                &format!("dev.test.count{number}"),
                &format!("Usage {number}"),
                "x",
            );
        }
    });
    cx.simulate_window_resize(window, size(px(720.), px(800.)));
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, "activity-plugin-dev.test.count4")
    });
    assert_eq!(
        value_of(cx, window, "activity-plugins-more").as_deref(),
        Some("1")
    );
}

#[gpui_kit::test]
fn the_log_lists_every_plugin_item(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, |data| {
        install_status_plugin(data, "dev.test.narrow1", "Usage 1", "x");
        install_status_plugin(data, "dev.test.narrow2", "Usage 2", "x");
    });
    cx.simulate_window_resize(window, size(px(696.), px(800.)));
    cx.run_until_parked();
    wait_until(cx, |cx| {
        shows(cx, window, "activity-plugin-dev.test.narrow1")
    });
    assert!(shows(cx, window, "activity-plugin-dev.test.narrow2"));
}
