use crate::kagan::screen_read;
use gpui::{
    AnyWindowHandle, AppContext as _, ElementId, Modifiers, TestAppContext, point, px, size,
};
use kg_core::{Workspace, WorkspaceEvent};
use kg_domain::{
    DropSide, Op, OpError, OpResult, PreferenceOp, ProjectId, ThreadOp, UI_PERSON_ONLY, UiOp,
};
use serde_json::{Value, json};

use crate::kagan::changes::POLL;
use crate::tests::app::picker::start_in_plain_folder;
use crate::tests::kagan::{
    add_project, ask_yes_no, bounds_of, chord, click, drag_to, filled_with, focused_name,
    focused_of, hover_to, label, open, open_panel_menu, open_settings, open_with_plugins_then,
    painted, present, press, press_key, release, repo_thread, ringed_with, run_child, run_program,
    run_shell, selected_of, set_preference, show_panels, shown, shows, shows_within, thread_record,
    value_of, visible_of, wait_until,
};
use crate::tests::plugin::{insert_plugin, plugin};

fn saved(cx: &mut TestAppContext, key: &str) -> Value {
    let get = cx.update(|cx| {
        Workspace::dispatch(Op::Preference(PreferenceOp::Get { key: key.into() }), cx)
    });
    let OpResult::Setting(value) = cx.foreground_executor().block_test(get).unwrap() else {
        panic!("setting");
    };
    value
}

fn left_shown(cx: &mut TestAppContext, window: AnyWindowHandle) -> bool {
    shows(cx, window, "project-prj_kagan")
}

// The list's resize handle has no line at rest, so the list and the sky drawer mirror.
#[gpui::test]
fn the_list_handle_draws_no_line_at_rest(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let (x, width) = span(cx, window, "sidebar-pane").expect("the list");
    let scale = cx
        .update_window(window, |_, window, _| window.scale_factor())
        .unwrap();
    let seam = (x + width) * scale;
    let quads = painted(cx, window);
    assert!(
        !quads.iter().any(|quad| {
            let left = quad.bounds.origin.x.as_f32();
            let right = left + quad.bounds.size.width.as_f32();
            quad.bounds.size.width.as_f32() <= 2. * scale
                && left <= seam + scale
                && right >= seam - scale
        }),
        "the handle paints a line at rest"
    );
}

#[gpui::test]
fn empty_panels_do_not_open_from_the_button_or_shortcut(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    for width in [800., 1492.] {
        cx.simulate_window_resize(window, size(px(width), px(720.)));
        cx.run_until_parked();
        let center = span(cx, window, "center").expect("center");
        assert!(shows(cx, window, "right-sidebar-toggle"));
        assert_eq!(
            crate::tests::plugin::panels::disabled_of(cx, window, "right-sidebar-toggle"),
            Some(true)
        );
        assert!(
            hint_of(cx, window, "right-sidebar-toggle")
                .is_some_and(|hint| hint.contains("belong to a thread")),
            "the disabled door does not say why"
        );
        click(cx, window, "right-sidebar-toggle");
        assert!(!shows(cx, window, "right-overlay-panel"));
        assert_eq!(span(cx, window, "center"), Some(center));
        cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
        cx.run_until_parked();
        assert!(!shows(cx, window, "right-overlay-panel"));
        assert_eq!(span(cx, window, "center"), Some(center));
        assert_eq!(
            value_of(cx, window, "right-sidebar-toggle").as_deref(),
            Some("hidden")
        );
    }
}

// While the drawer is open the door is one control, at the window's top-right above the panel;
// the page header keeps its end clear and no second door lives in the sidebar.
#[gpui::test]
fn one_panels_door_closes_an_open_drawer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    assert!(
        shows(cx, window, "right-sidebar"),
        "the drawer did not open"
    );
    assert!(
        shows(cx, window, "right-sidebar-toggle"),
        "the door is not at the window's top-right"
    );
    assert!(
        !shows_within(cx, window, "right-sidebar-toggle", "right-sidebar"),
        "a second door is in the right sidebar"
    );
    assert!(
        shows(cx, window, "left-sidebar-toggle"),
        "the left toggle is not at the window's top-left"
    );
    assert!(
        !shows_within(cx, window, "left-sidebar-toggle", "sidebar-pane"),
        "a second left toggle is in the sidebar pane"
    );
    let door = bounds_of(cx, window, "right-sidebar-toggle");
    let toggle = bounds_of(cx, window, "left-sidebar-toggle");
    assert!(
        (f32::from(door.size.height) - f32::from(toggle.size.height)).abs() < 1.,
        "the door is not the list toggle's size: {door:?} against {toggle:?}"
    );
    let (door_middle, toggle_middle) = (
        f32::from(door.origin.y) + f32::from(door.size.height) / 2.,
        f32::from(toggle.origin.y) + f32::from(toggle.size.height) / 2.,
    );
    assert!(
        (door_middle - toggle_middle).abs() < 1.5,
        "the door is off the header's line: {door_middle} against {toggle_middle}"
    );
    click(cx, window, "right-sidebar-toggle");
    assert!(
        !shows(cx, window, "right-sidebar"),
        "the door did not close"
    );
    assert!(
        shows(cx, window, "right-sidebar-toggle"),
        "the closed drawer left no door"
    );
}

// The door is a Tab stop at the window's top-right whether the drawer is closed or open, where
// Escape still closes it.
#[gpui::test]
fn the_keyboard_reaches_the_door_in_both_of_its_places(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert!(
        tab_to(cx, window, "right-sidebar-toggle"),
        "Tab never reached the closed drawer's door"
    );
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(shows(cx, window, "right-sidebar"), "Enter opened no drawer");
    assert!(
        shows(cx, window, "right-sidebar-toggle"),
        "the door left the window"
    );
    cx.simulate_keystrokes(window, "shift-tab");
    cx.run_until_parked();
    assert!(
        tab_to(cx, window, "right-sidebar-toggle"),
        "Tab never came back to the open drawer's door"
    );
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "right-sidebar"),
        "Enter kept the drawer open"
    );
    assert!(
        shows(cx, window, "right-sidebar-toggle"),
        "the closed drawer left no door"
    );
}

// The Panels door stays at the window's right edge whether the drawer is closed, open beside the
// page, over a narrow page, or filling the window.
#[gpui::test]
fn the_panels_door_stays_at_the_windows_right_edge(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_window_resize(window, size(px(1200.), px(800.)));
    cx.run_until_parked();
    let inset = cx.update(|cx| {
        crate::design::fixed::PAGE_INSET + crate::theme::space(crate::theme::SpaceStep::Md, cx)
    });
    let viewport = |cx: &mut TestAppContext, window: AnyWindowHandle| {
        cx.update_window(window, |_, window, _| {
            f32::from(window.viewport_size().width)
        })
        .unwrap()
    };
    let right_edge = |cx: &mut TestAppContext, window: AnyWindowHandle| {
        let bounds = bounds_of(cx, window, "right-sidebar-toggle");
        f32::from(bounds.origin.x + bounds.size.width)
    };
    let closed = right_edge(cx, window);
    assert!(
        (closed - (viewport(cx, window) - inset)).abs() < 1.,
        "closed door ends {closed}, window ends {}",
        viewport(cx, window)
    );
    show_panels(cx, window);
    let open = right_edge(cx, window);
    assert!(
        (open - closed).abs() < 1.,
        "open door ends {open}, closed ends {closed}"
    );
    let toggle = bounds_of(cx, window, "right-sidebar-toggle");
    assert!(!toggle.intersects(&bounds_of(cx, window, "right-full")));
    assert!(!toggle.intersects(&bounds_of(cx, window, "right-tab-add")));

    cx.simulate_window_resize(window, size(px(1000.), px(800.)));
    cx.run_until_parked();
    if !shows(cx, window, "right-overlay-panel") {
        click(cx, window, "right-sidebar-toggle");
    }
    assert!(shows(cx, window, "right-overlay-panel"));
    let narrow = right_edge(cx, window);
    assert!(
        (narrow - (viewport(cx, window) - inset)).abs() < 1.,
        "narrow door ends {narrow}, window ends {}",
        viewport(cx, window)
    );
    let toggle = bounds_of(cx, window, "right-sidebar-toggle");
    assert!(!toggle.intersects(&bounds_of(cx, window, "right-overlay-panel")));

    cx.simulate_window_resize(window, size(px(1200.), px(800.)));
    cx.run_until_parked();
    click(cx, window, "right-full");
    wait_until(cx, |cx| !shows(cx, window, "center"));
    let full = right_edge(cx, window);
    assert!(
        (full - (viewport(cx, window) - inset)).abs() < 1.,
        "full-screen door ends {full}, window ends {}",
        viewport(cx, window)
    );
    let toggle = bounds_of(cx, window, "right-sidebar-toggle");
    assert!(!toggle.intersects(&bounds_of(cx, window, "right-full")));
    assert!(!toggle.intersects(&bounds_of(cx, window, "right-tab-add")));
}

// The list's door stays at the window's left edge when the list opens and when it hides, clear of
// the window's buttons on macOS.
#[gpui::test]
fn the_list_door_stays_at_the_windows_left_edge(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_window_resize(window, size(px(1200.), px(800.)));
    cx.run_until_parked();
    let shown = f32::from(bounds_of(cx, window, "left-sidebar-toggle").origin.x);
    if cfg!(target_os = "macos") {
        assert!(shown >= crate::design::fixed::TRAFFIC_LIGHT_INSET);
    }
    click(cx, window, "left-sidebar-toggle");
    let hidden = f32::from(bounds_of(cx, window, "left-sidebar-toggle").origin.x);
    assert!(
        (hidden - shown).abs() < 1.,
        "hidden list door starts {hidden}, shown list door starts {shown}"
    );
}

#[gpui::test]
fn tab_reaches_the_add_panel_control_and_opens_its_menu(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert!(
        tab_to(cx, window, "right-tab-add"),
        "Tab never reached the Add panel control"
    );
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        present(cx, window, "right-tab-add-menu"),
        "Enter on Add panel did not open its menu"
    );
}

// Tab forward until the named control holds the keyboard, or give up after a screen's worth.
pub(in crate::tests) fn tab_to(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> bool {
    for _ in 0..16 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        if focused_of(cx, window, name) == Some(true) {
            return true;
        }
    }
    false
}

// Settings hides the panels itself, so its disabled door says that and not that they belong to a
// thread.
#[gpui::test]
fn settings_says_it_hides_the_panels(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("OpenSettings"));
    cx.run_until_parked();
    assert_eq!(
        crate::tests::plugin::panels::disabled_of(cx, window, "right-sidebar-toggle"),
        Some(true),
        "Settings' door opens nothing"
    );
    let hint = hint_of(cx, window, "right-sidebar-toggle").unwrap_or_default();
    assert!(
        hint.contains("Settings hides the panels"),
        "Settings' door says {hint:?}"
    );
    assert!(
        !hint.contains("belong to a thread"),
        "Settings' door says {hint:?}"
    );
}

// The Panels door is on every page, in the header row's last place, and says why a page with no
// thread cannot open it.
#[gpui::test]
fn the_panels_door_is_drawn_on_every_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let door = "right-sidebar-toggle";
    assert!(
        shows(cx, window, door),
        "the welcome page has no Panels door"
    );
    assert_eq!(
        crate::tests::plugin::panels::disabled_of(cx, window, door),
        Some(true),
        "the welcome's door opens nothing"
    );

    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    assert!(shows(cx, window, door), "the new-thread form has no door");
    assert_eq!(
        crate::tests::plugin::panels::disabled_of(cx, window, door),
        Some(true),
        "the new-thread form's door opens nothing"
    );
    press_key(cx, window, "escape");
    cx.run_until_parked();

    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    assert!(
        shows(cx, window, door),
        "the thread page has no Panels door"
    );
    assert_eq!(
        crate::tests::plugin::panels::disabled_of(cx, window, door),
        Some(false)
    );
    click(cx, window, door);
    cx.run_until_parked();
    assert!(
        shows(cx, window, "right-sidebar"),
        "the door opened no drawer"
    );
    assert!(shows(cx, window, door), "the open drawer took the door");
    click(cx, window, door);
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    assert!(shows(cx, window, door), "the hidden list took the door");

    cx.simulate_keystrokes(window, &chord("OpenSettings"));
    cx.run_until_parked();
    assert!(shows(cx, window, door), "Settings has no Panels door");
    assert_eq!(
        crate::tests::plugin::panels::disabled_of(cx, window, door),
        Some(true),
        "Settings' door opens nothing"
    );
}

#[gpui::test]
fn questions_appear_before_changes_and_empty_windows_have_no_column(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    assert!(!shows(cx, window, "right-sidebar"));
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    click(cx, window, "changes-header");
    wait_until(cx, |cx| shows(cx, window, "changes-not-git"));
    assert!(!shows(cx, window, "needs-you"));
    assert!(!shows(cx, window, "changes-scope-uncommitted"));
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    wait_until(cx, |cx| shows(cx, window, "needs-you"));
    assert!(
        col_x(cx, window, "needs-you-header") < col_x(cx, window, "changes-header"),
        "Questions tab sits left of Changes"
    );
}

#[gpui::test]
fn the_waiting_toggle_opens_questions(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    let _asked = cx.update(|cx| {
        Workspace::ask_for_person(None, None, "Install the plugin?".into(), vec![], cx)
    });
    cx.run_until_parked();
    click(cx, window, "right-sidebar-toggle");
    click(cx, window, "right-sidebar-toggle");
    assert!(
        shows(cx, window, "needs-you-body"),
        "the toggle that shows the waiting count opens Questions"
    );
}

#[gpui::test]
fn the_banner_waits_until_the_waiting_row_is_out_of_view_or_two_wait(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let shown = run_shell(cx);
    let one = run_shell(cx);
    let two = run_shell(cx);
    click(cx, window, &format!("thread-{}", shown.0));
    let _one = ask(cx, &one, "Still there?");
    cx.run_until_parked();
    assert!(
        !shows(cx, window, "activity-needs"),
        "one waiting row already in view is its own banner"
    );
    let _two = ask(cx, &two, "And here?");
    wait_until(cx, |cx| shows(cx, window, "activity-needs"));
    assert_eq!(label(cx, window, "needs-banner-line"), "2 need you");
    assert_eq!(value_of(cx, window, "activity-needs").as_deref(), Some("2"));
}

// One waiting row the list does not draw (its project is folded) brings the banner back.
#[gpui::test]
fn the_banner_returns_when_the_one_waiting_row_is_out_of_view(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let waited = run_shell(cx);
    let shown = run_shell(cx);
    click(cx, window, &format!("thread-{}", shown.0));
    let _asked = ask(cx, &waited, "Still there?");
    cx.run_until_parked();
    assert!(!shows(cx, window, "activity-needs"));
    focus_row(cx, window, "project-prj_kagan");
    press_key(cx, window, "left");
    wait_until(cx, |cx| !shows(cx, window, &format!("thread-{}", waited.0)));
    wait_until(cx, |cx| shows(cx, window, "activity-needs"));
}

fn ask(
    cx: &mut TestAppContext,
    thread: &kg_domain::ThreadId,
    title: &str,
) -> kg_core::RuntimeTask<Result<OpResult, OpError>> {
    ask_yes_no(cx, thread, title)
}

#[gpui::test]
fn hidden_panels_say_the_shown_thread_has_changes(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (_thread, _repo) = repo_thread(cx, window, data.path());
    cx.simulate_window_resize(window, size(px(480.), px(720.)));
    cx.run_until_parked();
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        value_of(cx, window, "right-sidebar-toggle").as_deref() == Some("hidden, 1 changed")
    });
    assert!(shows(cx, window, "right-sidebar-changes"));
    assert_eq!(
        value_of(cx, window, "right-sidebar-changes").as_deref(),
        Some("1 changed"),
        "a count names its meaning"
    );
    click(cx, window, "right-sidebar-changes");
    assert!(
        shows(cx, window, "right-overlay-panel"),
        "the chip is the door"
    );
    assert_eq!(
        value_of(cx, window, "right-sidebar-toggle").as_deref(),
        Some("shown")
    );
    assert!(!shows(cx, window, "right-sidebar-changes"));
}

#[gpui::test]
fn hidden_panels_refresh_the_changed_count_from_a_screen_event(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (id, repo) = repo_thread(cx, window, data.path());
    if shows(cx, window, "right-sidebar") {
        click(cx, window, "right-sidebar-toggle");
    }
    wait_until(cx, |cx| {
        value_of(cx, window, "right-sidebar-toggle").as_deref() == Some("hidden, 1 changed")
    });
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    std::fs::write(repo.join("notes.txt"), "one\ntwo\nthree\n").unwrap();
    std::fs::write(repo.join("added.txt"), "new\n").unwrap();
    cx.update(|cx| {
        Workspace::global(cx).update(cx, |_, cx| {
            cx.emit(WorkspaceEvent::Screen(id.clone(), None));
        });
    });
    cx.run_until_parked();
    wait_until(cx, |cx| {
        value_of(cx, window, "right-sidebar-toggle").as_deref() == Some("hidden, 2 changed")
    });
}

#[gpui::test]
fn a_throttled_screen_event_still_refreshes_the_changed_count(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (id, repo) = repo_thread(cx, window, data.path());
    if shows(cx, window, "right-sidebar") {
        click(cx, window, "right-sidebar-toggle");
    }
    wait_until(cx, |cx| {
        value_of(cx, window, "right-sidebar-toggle").as_deref() == Some("hidden, 1 changed")
    });
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    let emit = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            Workspace::global(cx).update(cx, |_, cx| {
                cx.emit(WorkspaceEvent::Screen(id.clone(), None));
            });
        });
        cx.run_until_parked();
    };
    emit(cx);
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).changes_idle_for_test())
    });
    std::fs::write(repo.join("added.txt"), "new\n").unwrap();
    emit(cx);
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        value_of(cx, window, "right-sidebar-toggle").as_deref() == Some("hidden, 2 changed")
    });
}

#[gpui::test]
fn the_panels_door_count_clears_the_page_header(cx: &mut TestAppContext) {
    let overlaps = |cx: &mut TestAppContext, window, label_id: &str| -> Vec<String> {
        cx.update_window(window, |_, window, _| {
            let label = crate::ui_registry::find(window, &ElementId::Name(label_id.into()))
                .expect("the door count");
            crate::ui_registry::snapshots(window)
                .into_iter()
                .filter(|element| element.visible && element.role.is_some())
                .filter_map(|element| {
                    let id = element.path.last()?.clone();
                    if id == ElementId::Name(label_id.into())
                        || id == ElementId::Name("right-sidebar-toggle".into())
                    {
                        return None;
                    }
                    element
                        .bounds
                        .intersects(&label.bounds)
                        .then(|| format!("{id:?}"))
                })
                .collect()
        })
        .unwrap()
    };
    let (_kagan, window, data) = open(cx);
    let (id, repo) = repo_thread(cx, window, data.path());
    for index in 2..=4 {
        std::fs::write(repo.join(format!("notes-{index}.txt")), "one\n").unwrap();
    }
    cx.simulate_window_resize(window, size(px(1200.), px(800.)));
    cx.run_until_parked();
    if shows(cx, window, "right-sidebar") {
        click(cx, window, "right-sidebar-toggle");
    }
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        value_of(cx, window, "right-sidebar-toggle").as_deref() == Some("hidden, 4 changed")
    });
    let changed = overlaps(cx, window, "right-sidebar-changes");
    assert!(
        changed.is_empty(),
        "the changed count overlaps header elements: {changed:?}"
    );
    let _asked = ask(cx, &id, "Still there?");
    cx.run_until_parked();
    if shows(cx, window, "right-overlay-panel") {
        click(cx, window, "right-sidebar-toggle");
    }
    if shows(cx, window, "right-sidebar") {
        click(cx, window, "right-sidebar-toggle");
    }
    wait_until(cx, |cx| shows(cx, window, "right-sidebar-waiting"));
    let waiting = overlaps(cx, window, "right-sidebar-waiting");
    assert!(
        waiting.is_empty(),
        "the waiting count overlaps header elements: {waiting:?}"
    );
}

#[gpui::test]
fn the_left_sidebar_hides_and_shows_from_its_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    assert!(left_shown(cx, window));
    click(cx, window, "left-sidebar-toggle");
    assert!(!left_shown(cx, window));
    assert_eq!(saved(cx, "main.left-sidebar"), json!(false));
    click(cx, window, "left-sidebar-toggle");
    assert!(left_shown(cx, window));
}

#[gpui::test]
fn the_left_sidebar_hides_and_shows_from_its_shortcut(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    assert!(!left_shown(cx, window));
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    assert!(left_shown(cx, window));
}

#[gpui::test]
fn the_right_sidebar_hides_and_shows_from_its_button(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    assert!(shows(cx, window, "needs-you"));
    // The question drew the panels over the center; the toggle turns that into the column.
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-sidebar"));
    click(cx, window, "right-sidebar-toggle");
    assert!(!shows(cx, window, "needs-you"));
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "needs-you"));
}

#[gpui::test]
fn a_preference_set_by_kg_moves_the_sidebar(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "main.left-sidebar", json!(false));
    assert!(!left_shown(cx, window));
    set_preference(cx, "main.left-sidebar", json!(true));
    assert!(left_shown(cx, window));
}

#[gpui::test]
fn a_dragged_sidebar_width_is_saved(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.resize_left(px(300.), window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert!((saved(cx, "main.left-width").as_f64().unwrap() - 300.).abs() < 1.);
}

fn width_of(cx: &mut TestAppContext, window: AnyWindowHandle, id: &str) -> f32 {
    span(cx, window, id).map_or(0., |(_, width)| width)
}

// The drawer has one width and takes no width from the list.
#[gpui::test]
fn the_drawer_draws_at_its_one_width(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_window_resize(window, size(px(1920.), px(1000.)));
    cx.run_until_parked();
    let right = cx.update(|cx| kagan.read(cx).right_width_now(cx));
    assert!((right - 280.).abs() < 1., "right {right}");
    assert!(width_of(cx, window, "center") >= 480.);
    assert!((width_of(cx, window, "sidebar-pane") - 256.).abs() < 1.);
    assert_eq!(saved(cx, "main.left-width"), Value::Null);
    assert_eq!(saved(cx, "main.right-width"), Value::Null);
}

// The drawer is a column on the sky: 8 points from the page, 8 from the window, tops level.
#[gpui::test]
fn the_drawer_sits_on_the_sky_eight_points_from_the_page(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let page = bounds_of(cx, window, "page-surface");
    let drawer = bounds_of(cx, window, "right-sidebar");
    let viewport = cx
        .update_window(window, |_, window, _| {
            f32::from(window.viewport_size().width)
        })
        .unwrap();
    assert!(
        (f32::from(drawer.origin.x) - f32::from(page.origin.x + page.size.width) - 8.).abs() < 1.
    );
    assert!((f32::from(drawer.origin.y) - f32::from(page.origin.y)).abs() < 1.);
    assert!((f32::from(drawer.size.height) - f32::from(page.size.height)).abs() < 1.);
    assert!(
        (f32::from(drawer.origin.x + drawer.size.width) - (viewport - 8.)).abs() < 1.,
        "drawer right {} window {viewport}",
        f32::from(drawer.origin.x + drawer.size.width)
    );
    assert!((f32::from(drawer.size.width) - 280.).abs() < 1.);
}

// Closed, the page takes the drawer's room back to 8 points from the window's edge.
#[gpui::test]
fn a_closed_drawer_gives_the_page_the_width_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let open = bounds_of(cx, window, "page-surface");
    click(cx, window, "right-sidebar-toggle");
    let shut = bounds_of(cx, window, "page-surface");
    let viewport = cx
        .update_window(window, |_, window, _| {
            f32::from(window.viewport_size().width)
        })
        .unwrap();
    assert!(
        f32::from(shut.size.width) > f32::from(open.size.width),
        "closed page {} open {}",
        f32::from(shut.size.width),
        f32::from(open.size.width)
    );
    assert!((f32::from(shut.origin.x + shut.size.width) - (viewport - 8.)).abs() < 1.);
}

// The `N changed` chip is the closed drawer's door, never a second count beside the open one.
#[gpui::test]
fn the_changed_chip_shows_only_while_the_drawer_is_closed(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (id, _repo) = repo_thread(cx, window, data.path());
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    show_panels(cx, window);
    assert!(shows(cx, window, "right-sidebar"));
    assert!(!shows(cx, window, "right-sidebar-changes"));
    click(cx, window, "right-sidebar-toggle");
    assert!(!shows(cx, window, "right-sidebar"));
    assert!(shows(cx, window, "right-sidebar-changes"));
}

// The row ends with the add-panel `+` and then Full screen; its overflow count is separate and
// appears only when a tab hides.
#[gpui::test]
fn the_tab_row_ends_with_the_add_panel_control_and_full_screen(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    assert!(shows(cx, window, "right-tab-add"));
    assert!(!present(cx, window, "right-tab-more"));
    assert!(shows(cx, window, "right-sidebar-toggle"));
    assert!(!present(cx, window, "right-tab-close"));
    assert!(
        col_x(cx, window, "right-tab-add") < col_x(cx, window, "right-full"),
        "full screen is the tab row's last control"
    );
    click(cx, window, "right-tab-add");
    assert!(present(cx, window, "right-tab-add-menu"));
}

// The chosen tab is raised ink, and the waiting count alone keeps the needs colour.
#[gpui::test]
fn a_chosen_tab_is_raised_and_the_waiting_count_keeps_the_needs_colour(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let shown = run_shell(cx);
    let other = run_shell(cx);
    click(cx, window, &format!("thread-{}", shown.0));
    let _asked = ask(cx, &other, "Waiting?");
    cx.run_until_parked();
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "needs-you-header-face"));
    let raised = cx.update(|cx| {
        use kg_kit::component::ActiveTheme as _;
        cx.theme().secondary
    });
    assert!(filled_with(cx, window, "needs-you-header-face", raised));
    assert_eq!(
        value_of(cx, window, "needs-you-header-count").as_deref(),
        Some("1")
    );
    click(cx, window, "changes-header");
    assert!(filled_with(cx, window, "changes-header-face", raised));
    assert!(!filled_with(cx, window, "needs-you-header-face", raised));
}

// A page too narrow for the drawer draws it over the page, and the page never squeezes.
#[gpui::test]
fn a_narrow_page_draws_the_drawer_over_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_window_resize(window, size(px(1000.), px(1000.)));
    cx.run_until_parked();
    assert!(!shows(cx, window, "page-drawer"));
    assert!(width_of(cx, window, "center") >= 480.);
    assert!(cx.update(|cx| kagan.read(cx).right_open()));
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-overlay-panel"));
    cx.simulate_window_resize(window, size(px(1492.), px(1000.)));
    cx.run_until_parked();
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert!(shows(cx, window, "page-drawer"));
    assert!(cx.update(|cx| kagan.read(cx).right_open()));
}

// The drawer's left edge is a seam the person drags, as the left list's edge is: a drag left
// widens the drawer by what the pointer moved, and a drag right narrows it again.
#[gpui::test]
fn a_dragged_drawer_seam_widens_and_narrows_the_drawer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    assert!((width_of(cx, window, "right-sidebar") - 280.).abs() < 1.);

    let seam = right_seam(cx, window);

    drag_seam(cx, window, seam, -120.);
    assert!((width_of(cx, window, "right-sidebar") - 400.).abs() < 1.);
    assert!((saved(cx, "main.right-width").as_f64().unwrap() - 400.).abs() < 1.);

    let seam = right_seam(cx, window);

    drag_seam(cx, window, seam, 120.);
    assert!((width_of(cx, window, "right-sidebar") - 280.).abs() < 1.);
    assert!((saved(cx, "main.right-width").as_f64().unwrap() - 280.).abs() < 1.);
}

// A drag wider than the page allows stops where the page keeps its 480-point minimum.
#[gpui::test]
fn a_dragged_drawer_stops_where_the_page_reaches_its_minimum(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();

    let seam = right_seam(cx, window);

    drag_seam(cx, window, seam, -2000.);
    // 1400 less the list's 256, the centre panel's 498 (the 480 work column and its 18 points of
    // page edge) and the drawer's 8-point sky leaves the drawer 638.
    assert!((width_of(cx, window, "right-sidebar") - 638.).abs() < 1.);
    assert!(width_of(cx, window, "center") >= 480. - 0.5);
}

// A window too narrow for the dragged width draws the drawer narrower, and the width the person
// chose comes back when the window grows again.
#[gpui::test]
fn a_drawer_the_window_narrows_keeps_its_dragged_width(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let seam = right_seam(cx, window);
    drag_seam(cx, window, seam, -120.);

    // 1100 less the list's 256 and the page's 506 leaves the drawer 338.
    cx.simulate_window_resize(window, size(px(1100.), px(900.)));
    cx.run_until_parked();
    assert!((width_of(cx, window, "right-sidebar") - 338.).abs() < 1.);
    assert!((saved(cx, "main.right-width").as_f64().unwrap() - 400.).abs() < 1.);

    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    assert!((width_of(cx, window, "right-sidebar") - 400.).abs() < 1.);
}

// A press on the seam that does not move keeps the width the person chose, though the room draws
// the drawer narrower.
#[gpui::test]
fn a_press_on_the_seam_keeps_the_saved_width(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let seam = right_seam(cx, window);
    drag_seam(cx, window, seam, -120.);
    cx.simulate_window_resize(window, size(px(1100.), px(900.)));
    cx.run_until_parked();
    assert!((width_of(cx, window, "right-sidebar") - 338.).abs() < 1.);

    let seam = right_seam(cx, window);
    drag_seam(cx, window, seam, -40.);
    assert!((width_of(cx, window, "right-sidebar") - 338.).abs() < 1.);
    assert!((saved(cx, "main.right-width").as_f64().unwrap() - 400.).abs() < 1.);
}

// Full screen is a view state: turning it on and off keeps the drawer's saved width.
#[gpui::test]
fn full_screen_keeps_the_saved_drawer_width(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let seam = right_seam(cx, window);
    drag_seam(cx, window, seam, -120.);
    let saved_before = saved(cx, "main.right-width");

    click(cx, window, "right-full");
    click(cx, window, "right-full");
    cx.run_until_parked();
    assert_eq!(saved(cx, "main.right-width"), saved_before);
    assert!((width_of(cx, window, "right-sidebar") - 400.).abs() < 1.);
}

// The drawer's width is the person's: a saved width is shown when the drawer is first drawn.
#[gpui::test]
fn a_saved_drawer_width_is_shown_at_once(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "main.right-width", json!(392.));
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "right-sidebar"));
    assert!((width_of(cx, window, "right-sidebar") - 392.).abs() < 1.);
}

fn right_seam(cx: &mut TestAppContext, window: AnyWindowHandle) -> f32 {
    let (x, _) = span(cx, window, "right-sidebar").expect("right-sidebar");
    x
}

fn sidebar_left_width(cx: &mut TestAppContext, window: AnyWindowHandle) -> f32 {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &gpui::ElementId::Name("sidebar-pane".into()))
            .map_or(0., |element| f32::from(element.bounds.size.width))
    })
    .unwrap()
}

#[gpui::test]
fn a_saved_left_width_is_shown_at_once(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "main.left-width", json!(330.));
    let width = sidebar_left_width(cx, window);
    assert!((width - 330.).abs() < 1., "shown {width}");
}

#[gpui::test]
fn a_saved_left_width_is_shown_after_settings(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    set_preference(cx, "main.left-width", json!(330.));
    let width = sidebar_left_width(cx, window);
    assert!((width - 330.).abs() < 1., "shown {width}");
}

/// The x, width and right edge of an element in the window, in points.
pub(crate) fn span(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &str,
) -> Option<(f32, f32)> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(id.into())).map(|element| {
            let bounds = element.bounds;
            (f32::from(bounds.origin.x), f32::from(bounds.size.width))
        })
    })
    .unwrap()
}

#[gpui::test]
fn widening_the_window_gives_the_center_the_extra_room(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(1100.), px(720.)));
    cx.run_until_parked();
    let left = span(cx, window, "sidebar-pane").unwrap().1;
    let center = span(cx, window, "center").unwrap().1;
    cx.simulate_window_resize(window, size(px(1500.), px(720.)));
    cx.run_until_parked();
    let wider_left = span(cx, window, "sidebar-pane").unwrap().1;
    let wider_center = span(cx, window, "center").unwrap().1;
    assert!(
        (wider_left - left).abs() < 2.,
        "left {left} became {wider_left}"
    );
    assert!(
        wider_center - center > 395.,
        "center {center} became {wider_center}"
    );
}

#[gpui::test]
fn the_center_keeps_its_room_at_every_window_size(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "thread-title"));
    // The narrowest the window may be, a width with only the left sidebar, a normal width, and a
    // wide one. Each row says which sidebars show at that width.
    for (width, left, right) in [
        (528., false, false),
        (800., true, false),
        (1120., true, true),
        (1492., true, true),
    ] {
        cx.simulate_window_resize(window, size(px(width), px(720.)));
        cx.run_until_parked();
        let right_shown = shows(cx, window, "right-sidebar");
        assert_eq!(
            (shows(cx, window, "project-prj_kagan"), right_shown),
            (left, right),
            "sidebars at {width}"
        );
        let (center_x, center_width) = span(cx, window, "center").unwrap();
        assert!(
            center_width >= 480. - 0.5,
            "center {center_width} at {width}"
        );
        assert!(
            center_x + center_width <= width + 0.5,
            "center leaves the window at {width}"
        );
        let (actions_x, actions_width) = span(cx, window, "thread-actions-trigger").unwrap();
        assert!(
            actions_x + actions_width <= width + 0.5,
            "actions leave the window at {width}"
        );
    }
}

#[gpui::test]
fn a_width_beyond_its_range_is_refused_when_saved(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    let save = cx.update(|cx| {
        Workspace::dispatch(
            Op::Preference(PreferenceOp::Set {
                key: "main.left-width".into(),
                value: json!(9999.),
            }),
            cx,
        )
    });
    assert!(cx.foreground_executor().block_test(save).is_err());
}

/// Paints the window again, so the bounds read afterwards are the ones on screen.
fn redraw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
}

#[gpui::test]
fn the_center_keeps_its_room_while_a_sidebar_is_dragged(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "thread-title"));
    cx.simulate_window_resize(window, size(px(1100.), px(720.)));
    cx.run_until_parked();
    let (left_x, left_width) = span(cx, window, "sidebar-pane").unwrap();
    let edge = left_x + left_width;
    // The same steps kg-kit's own drag test takes. The pointer is still down when the center
    // is measured, so the limit has to hold during the drag, not only at release.
    press(
        cx,
        window,
        point(px(edge - 2.), px(300.)),
        1,
        Modifiers::default(),
    );
    redraw(cx, window);
    drag_to(cx, window, point(px(edge + 10.), px(300.)));
    redraw(cx, window);
    drag_to(cx, window, point(px(420.), px(300.)));
    redraw(cx, window);
    let (_, left) = span(cx, window, "sidebar-pane").unwrap();
    let (_, center) = span(cx, window, "center").unwrap();
    release(
        cx,
        window,
        point(px(420.), px(300.)),
        1,
        Modifiers::default(),
    );
    assert!(
        left > 280.,
        "the drag did not move the left sidebar: {left}"
    );
    assert!(center >= 480. - 0.5, "center {center} during the drag");
}

/// Presses `seam`, drags it `dx` points with a frame at each step, and lets go there. A drag
/// reads the seam where the panel's edge is now, so the caller names it each time.
fn drag_seam(cx: &mut TestAppContext, window: AnyWindowHandle, seam: f32, dx: f32) {
    let at = |shift: f32| point(px(seam + shift), px(300.));
    press(cx, window, at(0.), 1, Modifiers::default());
    redraw(cx, window);
    drag_to(cx, window, at(dx * 0.5));
    redraw(cx, window);
    drag_to(cx, window, at(dx));
    redraw(cx, window);
    release(cx, window, at(dx), 1, Modifiers::default());
    cx.run_until_parked();
}

fn left_seam(cx: &mut TestAppContext, window: AnyWindowHandle) -> f32 {
    let (x, width) = span(cx, window, "sidebar-pane").expect("sidebar-pane");
    x + width - 2.
}

// The left sidebar's divider moves both ways too: narrowing it is not undone by the width it
// had saved.
#[gpui::test]
fn the_left_sidebar_narrows_after_it_widens(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    let start = width_of(cx, window, "sidebar-pane");
    assert!((start - 256.).abs() < 1., "start {start}");

    let seam = left_seam(cx, window);
    drag_seam(cx, window, seam, 100.);
    let wide = width_of(cx, window, "sidebar-pane");
    assert!(wide > start + 90., "wide {wide} from {start}");

    let seam = left_seam(cx, window);
    drag_seam(cx, window, seam, -100.);
    let narrow = width_of(cx, window, "sidebar-pane");
    assert!(narrow < wide - 90., "narrow {narrow} after wide {wide}");
}

#[gpui::test]
fn a_hidden_sidebar_keeps_its_saved_width(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "thread-title"));
    set_preference(cx, "main.left-width", json!(280.));
    set_preference(cx, "main.right-width", json!(300.));
    cx.simulate_window_resize(window, size(px(1492.), px(720.)));
    cx.run_until_parked();
    cx.simulate_window_resize(window, size(px(480.), px(720.)));
    cx.run_until_parked();
    assert!(!left_shown(cx, window), "the left sidebar stayed at 480");
    assert!(
        !shows(cx, window, "changes"),
        "the right sidebar stayed at 480"
    );
    assert_eq!(saved(cx, "main.left-width"), json!(280.));
    assert_eq!(saved(cx, "main.right-width"), json!(300.));
}

fn viewport_width(cx: &mut TestAppContext, window: AnyWindowHandle) -> f32 {
    cx.update_window(window, |_, window, _| {
        f32::from(window.viewport_size().width)
    })
    .unwrap()
}

fn row_y(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> f32 {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .expect(name)
            .bounds
            .origin
            .y
            .as_f32()
    })
    .unwrap()
}

fn col_x(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> f32 {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .expect(name)
            .bounds
            .origin
            .x
            .as_f32()
    })
    .unwrap()
}

#[gpui::test]
fn a_closed_right_sidebar_reopens_its_column_when_the_window_is_wide(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    let width = viewport_width(cx, window);
    assert!((width - 1120.).abs() < 1., "viewport {width}");
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "needs-you"));
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert_eq!(
        value_of(cx, window, "right-sidebar-toggle").as_deref(),
        Some("shown")
    );
    click(cx, window, "right-sidebar-toggle");
    assert!(!shows(cx, window, "needs-you"));
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert_eq!(
        value_of(cx, window, "right-sidebar-toggle").as_deref(),
        Some("hidden, 1 waiting")
    );
}

#[gpui::test]
fn a_narrow_question_takes_the_column_when_the_window_widens(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    let narrow = viewport_width(cx, window);
    assert!((narrow - 800.).abs() < 1., "viewport {narrow}");
    assert!(shows(cx, window, "right-overlay-panel"));

    // A page with room gives the question the drawer's column instead of covering it.
    cx.simulate_window_resize(window, size(px(1492.), px(720.)));
    cx.run_until_parked();
    let wide = viewport_width(cx, window);
    assert!((wide - 1492.).abs() < 1., "viewport {wide}");
    assert!(shows(cx, window, "page-drawer"));
    assert!(!shows(cx, window, "right-overlay-panel"));
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "needs-you"));
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert_eq!(
        value_of(cx, window, "right-sidebar-toggle").as_deref(),
        Some("shown")
    );
}

#[gpui::test]
fn a_narrow_window_draws_the_panels_without_changing_the_saved_sidebar(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    // The question drew the panels over the center; the toggle turns that into the column.
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-sidebar"));
    assert!(present(cx, window, "right-corners"));
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    let width = viewport_width(cx, window);
    assert!((width - 800.).abs() < 1., "viewport {width}");
    assert!(!shows(cx, window, "needs-you"));
    assert!(cx.update(|cx| kagan.read(cx).right_open()));
    assert_eq!(
        value_of(cx, window, "right-sidebar-toggle").as_deref(),
        Some("hidden, 1 waiting")
    );
    let (center_x, center_width) = span(cx, window, "center").unwrap();

    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "needs-you"));
    assert!(shows(cx, window, "right-overlay-panel"));
    assert!(!present(cx, window, "right-corners"));
    assert!(!shows(cx, window, "right-sidebar-waiting"));
    assert_eq!(
        focused_of(cx, window, "needs-you-header"),
        Some(true),
        "focus starts on Needs you"
    );
    assert!(cx.update(|cx| kagan.read(cx).right_open()));
    assert_eq!(
        value_of(cx, window, "right-sidebar-toggle").as_deref(),
        Some("shown")
    );
    let (panel_x, panel_width) = span(cx, window, "right-overlay-panel").unwrap();
    assert!((panel_width - 280.).abs() < 1., "drawn width {panel_width}");
    assert!(
        (panel_x + panel_width + 8. - width).abs() < 2.,
        "panel {panel_x}+{panel_width} window {width}"
    );
    let (after_x, after_width) = span(cx, window, "center").unwrap();
    assert!((after_x - center_x).abs() < 1.);
    assert!((after_width - center_width).abs() < 1.);
}

// Only macOS draws the window's buttons at the left. Elsewhere the door starts at the page inset,
// which the strip test below pins.
#[cfg(target_os = "macos")]
#[gpui::test]
fn hiding_the_list_starts_the_header_clear_of_the_traffic_lights(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    let clear = crate::design::fixed::TRAFFIC_LIGHT_INSET;
    for name in ["left-sidebar-toggle", "thread-heading", "thread-title"] {
        let bounds = bounds_of(cx, window, name);
        assert!(
            bounds.origin.x.as_f32() >= clear,
            "{name} starts at {} under the window's own buttons, which take {clear}",
            bounds.origin.x.as_f32()
        );
    }
}

#[gpui::test]
fn listing_a_thread_again_keeps_the_header_at_its_inset(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    let bounds = bounds_of(cx, window, "thread-title");
    assert!(
        bounds.origin.x.as_f32() > 0.,
        "the title starts at {}",
        bounds.origin.x.as_f32()
    );
}

// A window with no title bar drags from its top band, which is as tall as the header it covers.
#[gpui::test]
fn the_window_drags_from_a_band_as_tall_as_the_header(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let drag = bounds_of(cx, window, "window-drag");
    assert_eq!(
        drag.size.height.as_f32(),
        crate::design::fixed::HEADER_HEIGHT,
        "the drag band is {} points tall",
        drag.size.height.as_f32()
    );
    assert_eq!(drag.origin.y.as_f32(), 0.);
}

fn gap_beside_the_title(cx: &mut TestAppContext, window: AnyWindowHandle) -> f32 {
    let title = bounds_of(cx, window, "thread-title");
    let project = bounds_of(cx, window, "thread-place");
    f32::from(project.origin.x) - f32::from(title.origin.x + title.size.width)
}

// The title is as wide as its own name, so a longer name moves the project right with it: the header
// leaves no empty column between a short title and its project.
#[gpui::test]
fn a_longer_thread_title_moves_its_project_right(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.run_until_parked();
    let short = f32::from(bounds_of(cx, window, "thread-place").origin.x);
    let rename = |cx: &mut TestAppContext, title: &str| {
        let op = Op::Thread(ThreadOp::Rename {
            id: id.clone(),
            title: title.into(),
        });
        let renamed = cx.update(|cx| Workspace::dispatch(op, cx));
        cx.foreground_executor().block_test(renamed).unwrap();
        cx.run_until_parked();
    };
    let want = cx.update(|cx| crate::theme::space(crate::theme::SpaceStep::Sm, cx));
    rename(cx, "Hi");
    let title = f32::from(bounds_of(cx, window, "thread-title").size.width);
    assert!(
        title < 30.,
        "a two-letter title takes {title} points, so a gap follows it"
    );
    rename(cx, "Panels door");
    let gap = gap_beside_the_title(cx, window);
    assert!(
        (gap - want).abs() < 1.,
        "the project starts {gap} after the title, not the {want}-point gap beside it"
    );
    let long = f32::from(bounds_of(cx, window, "thread-place").origin.x);
    assert!(
        long > short + 20.,
        "the longer title moved its project from {short} to {long}, so the header keeps an empty \
         column beside a short one"
    );
}

fn move_to_long_project(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    data: &std::path::Path,
    id: &kg_domain::ThreadId,
) -> kg_domain::Project {
    let folder = data.join("a".repeat(120));
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    let moved = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Move {
                id: id.clone(),
                project_id: project.id.clone(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(moved).unwrap();
    click(cx, window, &format!("thread-{}", id.0));
    cx.run_until_parked();
    project
}

fn assert_title_inside_heading(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let title = bounds_of(cx, window, "thread-title");
    let heading = bounds_of(cx, window, "thread-heading");
    let title_right = f32::from(title.origin.x + title.size.width);
    let heading_right = f32::from(heading.origin.x + heading.size.width);
    assert!(
        title_right <= heading_right + 1.,
        "the title paints to {title_right}, past its row's edge at {heading_right}"
    );
    let min = crate::design::geometry::shell::HEADER_TITLE_MIN_W;
    assert!(
        title.size.width.as_f32() >= min - 0.5,
        "the long title paints {} points, below its {min}-point minimum",
        title.size.width.as_f32()
    );
}

fn assert_project_cap(cx: &mut TestAppContext, window: AnyWindowHandle) {
    let project = bounds_of(cx, window, "thread-place");
    assert!(
        project.size.width.as_f32() <= crate::design::fixed::HEADER_PROJECT + 1.,
        "the project paints {} points, past its {} cap",
        project.size.width.as_f32(),
        crate::design::fixed::HEADER_PROJECT
    );
}

#[gpui::test]
fn a_long_project_name_leaves_the_thread_title_its_room(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.run_until_parked();
    let natural = bounds_of(cx, window, "thread-title").size.width.as_f32();

    let _project = move_to_long_project(cx, window, data.path(), &id);

    let title = bounds_of(cx, window, "thread-title");
    assert!(
        (title.size.width.as_f32() - natural).abs() < 1.,
        "the long project took the title from {natural} points to {}",
        title.size.width.as_f32()
    );
    let project = bounds_of(cx, window, "thread-place");
    assert!(
        project.size.width.as_f32() <= crate::design::fixed::HEADER_PROJECT + 1.,
        "the project paints {} points, past its {} cap",
        project.size.width.as_f32(),
        crate::design::fixed::HEADER_PROJECT
    );
    let gap = gap_beside_the_title(cx, window);
    let want = cx.update(|cx| crate::theme::space(crate::theme::SpaceStep::Sm, cx));
    assert!(
        (gap - want).abs() < 1.,
        "the project starts {gap} after the title, not the {want}-point gap"
    );
    // The page's right edge, less the page's own inset: the project never paints past it.
    let page = bounds_of(cx, window, "page-surface");
    let right = page.origin.x.as_f32() + page.size.width.as_f32();
    let heading = bounds_of(cx, window, "thread-heading");
    assert!(
        heading.origin.x.as_f32() + heading.size.width.as_f32() <= right + 1.,
        "the heading runs past the page's edge at {right}"
    );
}

// A title longer than its row is cut at the row's own edge, never painted over the controls beside it.
#[gpui::test]
fn a_long_thread_title_is_cut_at_the_row_it_shares_with_the_controls(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = named_thread(
        cx,
        &"A title that runs past the row, twice over, so the row must cut it ".repeat(3),
    );
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    assert_title_inside_heading(cx, window);
    let project = bounds_of(cx, window, "thread-place");
    assert!(
        project.size.width.as_f32() >= crate::design::geometry::shell::HEADER_PLACE_MIN_W - 0.5,
        "a long title squeezed the project to {} points, below its readable minimum",
        project.size.width.as_f32()
    );
    assert_project_cap(cx, window);
}

// A long title and a long project each keep a readable minimum, so neither erases the other.
#[gpui::test]
fn a_long_thread_title_and_a_long_project_name_keep_their_rooms(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let id = named_thread(
        cx,
        &"A title that runs past the row, twice over, so the row must cut it ".repeat(3),
    );
    let _project = move_to_long_project(cx, window, data.path(), &id);
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();

    assert_title_inside_heading(cx, window);
    let project = bounds_of(cx, window, "thread-place");
    assert!(
        project.size.width.as_f32() >= crate::design::geometry::shell::HEADER_PLACE_MIN_W - 0.5,
        "the long project narrowed to {} points, below its readable minimum",
        project.size.width.as_f32()
    );
    assert_project_cap(cx, window);
}

// The rename field takes the row it sits in; only the static title sizes to its own name.
#[gpui::test]
fn a_rename_field_takes_the_header_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    click(cx, window, "thread-actions-trigger");
    click(cx, window, "thread-rename");
    assert!(shows(cx, window, "thread-title-input"));
    let heading = bounds_of(cx, window, "thread-heading");
    let field = bounds_of(cx, window, "thread-title-input");
    let project = bounds_of(cx, window, "thread-place");
    let gap = cx.update(|cx| crate::theme::space(crate::theme::SpaceStep::Sm, cx));
    let room = heading.size.width.as_f32() - project.size.width.as_f32() - gap;
    assert!(
        (field.size.width.as_f32() - room).abs() < 1.,
        "the rename field is {} points, not the {room} its row has left",
        field.size.width.as_f32()
    );
}

#[gpui::test]
fn the_move_card_cuts_a_long_project_name_in_its_column(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("a".repeat(120));
    std::fs::create_dir_all(&folder).unwrap();
    let project = add_project(cx, &folder);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    let column = bounds_of(cx, window, "thread-move-search");
    let label = bounds_of(cx, window, &format!("thread-move-{}-label", project.id.0));
    assert!(
        label.origin.x.as_f32() + label.size.width.as_f32()
            <= column.origin.x.as_f32() + column.size.width.as_f32() + 1.,
        "the name runs past the card's column: {label:?} in {column:?}"
    );
}

#[gpui::test]
fn the_move_card_heading_stays_in_its_column_with_a_long_thread_title(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = named_thread(
        cx,
        "A very long thread title that should not fit in a menu heading but keeps going",
    );
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    let column = bounds_of(cx, window, "thread-move-search");
    let heading = bounds_of(cx, window, "thread-move-heading");
    assert!(
        heading.origin.x.as_f32() + heading.size.width.as_f32()
            <= column.origin.x.as_f32() + column.size.width.as_f32() + 1.,
        "the heading runs past the card's column: {heading:?} in {column:?}"
    );
}

#[gpui::test]
fn a_waiting_question_counts_on_the_panels_door(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    // The question drew the panels over the center; the first click makes them the column, the
    // second closes them, which leaves the door as the only sign that it waits.
    click(cx, window, "right-sidebar-toggle");
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-sidebar-waiting"));
    assert_eq!(
        value_of(cx, window, "right-sidebar-waiting").as_deref(),
        Some("1 waiting")
    );
    assert_eq!(
        value_of(cx, window, "right-sidebar-toggle").as_deref(),
        Some("hidden, 1 waiting")
    );
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "needs-you"));
    assert!(!shows(cx, window, "right-sidebar-waiting"));
}

#[gpui::test]
fn showing_the_list_after_a_fold_keeps_a_named_control(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    assert!(shows(cx, window, "sidebar-pane"));
}

#[gpui::test]
fn the_right_overlay_gives_the_keyboard_to_its_panel_door_when_the_shown_tab_has_no_header(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("NewTerminal"));
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));
    assert_eq!(
        focused_of(cx, window, "right-tab-add"),
        Some(true),
        "focused {:?}",
        focused_name(cx, window)
    );
}

#[gpui::test]
fn widening_the_right_overlay_keeps_the_focused_header(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    // The question drew the panels over the center; the toggle turns that into the column.
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-sidebar"));
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-overlay-panel"));
    assert_eq!(focused_of(cx, window, "needs-you-header"), Some(true));
    cx.simulate_window_resize(window, size(px(1492.), px(720.)));
    cx.run_until_parked();
    assert!(shows(cx, window, "needs-you-header"));
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert_eq!(focused_of(cx, window, "needs-you-header"), Some(true));
}

#[gpui::test]
fn the_drawer_overlay_opens_and_closes_without_the_list(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(640.), px(720.)));
    cx.run_until_parked();
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    assert!(shows(cx, window, "right-overlay-panel"));
    cx.dispatch_action(window, crate::kagan::actions::ToggleRightSidebar);
    cx.run_until_parked();
    assert!(!shows(cx, window, "right-overlay-panel"));
    cx.dispatch_action(window, crate::kagan::actions::ToggleSidebar);
    cx.run_until_parked();
    assert!(shows(cx, window, "page"));
}

#[gpui::test]
fn closing_the_panels_returns_to_the_focused_sidebar_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    if shows(cx, window, "right-overlay-panel") {
        press_key(cx, window, "escape");
    }
    focus_row(cx, window, "project-prj_kagan");
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "right-overlay-panel"));
    assert_eq!(focused_of(cx, window, "project-prj_kagan"), Some(true));
}

#[gpui::test]
fn the_drawn_panels_close_without_the_saved_sidebar_and_return_when_wide(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    // The question drew the panels over the center; the toggle turns that into the column.
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-sidebar"));
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "right-overlay-panel"));
    press_key(cx, window, "escape");
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert!(!shows(cx, window, "needs-you"));
    assert_eq!(focused_of(cx, window, "sidebar-pane"), Some(true));
    assert!(cx.update(|cx| kagan.read(cx).right_open()));

    click(cx, window, "right-sidebar-toggle");
    press_key(cx, window, "escape");
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert_eq!(focused_of(cx, window, "sidebar-pane"), Some(true));
    assert!(cx.update(|cx| kagan.read(cx).right_open()));

    cx.simulate_window_resize(window, size(px(1492.), px(720.)));
    cx.run_until_parked();
    let wide = viewport_width(cx, window);
    assert!((wide - 1492.).abs() < 1., "viewport {wide}");
    assert!(shows(cx, window, "needs-you"));
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert!(cx.update(|cx| kagan.read(cx).right_open()));
    assert_eq!(
        value_of(cx, window, "right-sidebar-toggle").as_deref(),
        Some("shown")
    );
}

#[gpui::test]
fn a_hidden_sidebar_counts_what_is_waiting_and_refuses_a_synthetic_answer(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    let options = vec![crate::tests::kagan::yes_option()];
    let first = cx.update(|cx| {
        Workspace::ask_for_person(
            None,
            None,
            "Install the plugin?".into(),
            options.clone(),
            cx,
        )
    });
    let second = cx
        .update(|cx| Workspace::ask_for_person(None, None, "Keep the plugin?".into(), options, cx));
    cx.run_until_parked();
    // A person-only question opens the panels over the center. Close them to see the count.
    assert!(shows(cx, window, "needs-you-header"));
    click(cx, window, "right-sidebar-toggle");
    assert_eq!(
        value_of(cx, window, "right-sidebar-toggle").as_deref(),
        Some("hidden, 2 waiting")
    );
    assert_eq!(
        value_of(cx, window, "right-sidebar-waiting").as_deref(),
        Some("2 waiting")
    );
    assert!(!shows(cx, window, "needs-you"));
    click(cx, window, "right-sidebar-toggle");
    assert!(shows(cx, window, "needs-you"));
    assert_eq!(
        value_of(cx, window, "right-sidebar-toggle").as_deref(),
        Some("shown")
    );
    let approval = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .approvals()
            .next()
            .expect("approval")
            .id
            .0
            .clone()
    });
    let clicked = ui(
        cx,
        UiOp::Click {
            element_id: format!("answer-{approval}-yes"),
            within: None,
            window: 0,
        },
    );
    assert!(matches!(clicked, Err(OpError::Invalid(ref message)) if message == UI_PERSON_ONLY));
    assert_eq!(
        cx.update(|cx| Workspace::global(cx).read(cx).approvals().count()),
        2
    );
    drop((first, second));
}

#[gpui::test]
fn settings_hides_the_drawn_panels_and_does_not_bring_them_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    // The person-only question has already opened the panels.
    assert!(shows(cx, window, "right-overlay-panel"));
    assert!(shows(cx, window, "needs-you"));
    open_settings(cx, window);
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert!(!shows(cx, window, "needs-you"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(!shows(cx, window, "right-overlay-panel"));
    assert!(!shows(cx, window, "needs-you"));
}

#[gpui::test]
fn colliding_project_names_show_the_shortest_parent(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let root = data.path();
    let left = root.join("a/webapp");
    let right = root.join("b/webapp");
    let solo = root.join("solo");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::create_dir_all(&right).unwrap();
    std::fs::create_dir_all(&solo).unwrap();
    let left = add_project(cx, &left);
    let right = add_project(cx, &right);
    let solo = add_project(cx, &solo);
    cx.run_until_parked();
    let left_id = format!("project-{}", left.id.0);
    let right_id = format!("project-{}", right.id.0);
    let solo_id = format!("project-{}", solo.id.0);
    wait_until(cx, |cx| label(cx, window, &left_id).contains('·'));
    assert_eq!(label(cx, window, &left_id), "webapp · a");
    assert_eq!(label(cx, window, &right_id), "webapp · b");
    assert_eq!(label(cx, window, &solo_id), "solo");
    assert_eq!(
        label(cx, window, &format!("project-disclose-{}", left.id.0)),
        "Hide threads in webapp · a"
    );
    assert_eq!(
        label(cx, window, &format!("project-new-{}", left.id.0)),
        "New thread in webapp · a"
    );
    assert_eq!(label(cx, window, "project-prj_kagan"), "Kagan project");
    assert_eq!(
        label(cx, window, "project-disclose-prj_kagan"),
        "Hide threads in Kagan project"
    );
    let names = cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .sidebar(cx)
            .projects
            .iter()
            .map(|project| project.name.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        names
            .iter()
            .filter(|name| name.as_str() == "webapp")
            .count(),
        2
    );
    assert!(names.iter().any(|name| name == "solo"));
    assert!(row_y(cx, window, &left_id) < row_y(cx, window, &solo_id));
    assert!(row_y(cx, window, &solo_id) < row_y(cx, window, "project-prj_kagan"));
    click(cx, window, &left_id);
    assert_eq!(selected_of(cx, window, &left_id), Some(true));
}

fn project_names(cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        Workspace::global(cx)
            .read(cx)
            .sidebar(cx)
            .projects
            .iter()
            .map(|project| project.name.clone())
            .collect()
    })
}

fn ui(cx: &mut TestAppContext, op: UiOp) -> Result<OpResult, OpError> {
    let result = crate::tests::kagan::ui(cx, op);
    cx.run_until_parked();
    result
}

#[gpui::test]
fn dragging_a_project_header_onto_another_reorders_the_sidebar(cx: &mut TestAppContext) {
    let (_kagan, _window, data) = open(cx);
    let root = data.path();
    let alpha = root.join("alpha");
    let beta = root.join("beta");
    let gamma = root.join("gamma");
    std::fs::create_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&beta).unwrap();
    std::fs::create_dir_all(&gamma).unwrap();
    let _alpha = add_project(cx, &alpha);
    let beta = add_project(cx, &beta);
    let gamma = add_project(cx, &gamma);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        project_names(cx)
            .iter()
            .filter(|name| matches!(name.as_str(), "alpha" | "beta" | "gamma"))
            .count()
            == 3
    });
    assert_eq!(
        project_names(cx)
            .into_iter()
            .filter(|name| matches!(name.as_str(), "alpha" | "beta" | "gamma"))
            .collect::<Vec<_>>(),
        ["alpha", "beta", "gamma"]
    );
    ui(
        cx,
        UiOp::Drag {
            from: format!("project-{}", gamma.id.0),
            to: format!("project-{}", beta.id.0),
            at: DropSide::Top,
            within: None,
            hold: false,
            window: 0,
        },
    )
    .unwrap();
    wait_until(cx, |cx| {
        project_names(cx)
            .into_iter()
            .filter(|name| matches!(name.as_str(), "alpha" | "beta" | "gamma"))
            .collect::<Vec<_>>()
            == ["alpha", "gamma", "beta"]
    });
    assert_eq!(
        project_names(cx).last().map(String::as_str),
        Some("Personal")
    );
}

fn two_project_folders(
    cx: &mut TestAppContext,
) -> (
    AnyWindowHandle,
    tempfile::TempDir,
    kg_domain::Project,
    kg_domain::Project,
) {
    let (_kagan, window, data) = open(cx);
    let root = data.path();
    let first = root.join("first");
    let second = root.join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    (
        window,
        data,
        add_project(cx, &first),
        add_project(cx, &second),
    )
}

#[gpui::test]
fn escape_cancels_a_project_header_drag_without_reordering(cx: &mut TestAppContext) {
    let (_window, _data, first, second) = two_project_folders(cx);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        project_names(cx).iter().any(|name| name == "first")
            && project_names(cx).iter().any(|name| name == "second")
    });
    let before = project_names(cx);
    ui(
        cx,
        UiOp::Drag {
            from: format!("project-{}", second.id.0),
            to: format!("project-{}", first.id.0),
            at: DropSide::Top,
            within: None,
            hold: true,
            window: 0,
        },
    )
    .unwrap();
    assert_eq!(
        ui(
            cx,
            UiOp::Key {
                keystroke: "escape".into(),
                window: 0,
            }
        ),
        Ok(OpResult::Done)
    );
    assert_eq!(project_names(cx), before);
    assert_eq!(
        ui(cx, UiOp::Drop { window: 0 }),
        Err(OpError::Invalid(
            "no drag is held; start one with kg ui drag --hold".into()
        ))
    );
}

#[gpui::test]
fn a_sidebar_refresh_keeps_a_held_project_drag_so_drop_still_reorders(cx: &mut TestAppContext) {
    let (_window, _data, first, second) = two_project_folders(cx);
    let thread = run_shell(cx);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        project_names(cx).iter().any(|name| name == "first")
            && project_names(cx).iter().any(|name| name == "second")
    });
    assert_eq!(
        project_names(cx)
            .into_iter()
            .filter(|name| matches!(name.as_str(), "first" | "second"))
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    ui(
        cx,
        UiOp::Drag {
            from: format!("project-{}", second.id.0),
            to: format!("project-{}", first.id.0),
            at: DropSide::Top,
            within: None,
            hold: true,
            window: 0,
        },
    )
    .unwrap();
    let pinned = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::SetPinned {
                id: thread,
                pinned: true,
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(pinned).unwrap();
    cx.run_until_parked();
    assert_eq!(ui(cx, UiOp::Drop { window: 0 }), Ok(OpResult::Done));
    wait_until(cx, |cx| {
        project_names(cx)
            .into_iter()
            .filter(|name| matches!(name.as_str(), "first" | "second"))
            .collect::<Vec<_>>()
            == ["second", "first"]
    });
}

#[gpui::test]
fn a_shared_parent_folder_keeps_the_folder_above_it(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let root = data.path();
    let left = root.join("team/client/webapp");
    let right = root.join("other/client/webapp");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::create_dir_all(&right).unwrap();
    let left = add_project(cx, &left);
    let right = add_project(cx, &right);
    cx.run_until_parked();
    let left_id = format!("project-{}", left.id.0);
    let right_id = format!("project-{}", right.id.0);
    wait_until(cx, |cx| label(cx, window, &left_id).contains('/'));
    assert_eq!(label(cx, window, &left_id), "webapp · team/client");
    assert_eq!(label(cx, window, &right_id), "webapp · other/client");
    assert_eq!(
        label(cx, window, &format!("project-new-{}", right.id.0)),
        "New thread in webapp · other/client"
    );
}

#[gpui::test]
fn duplicate_names_keep_the_suffix_at_the_minimum_width(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let root = data.path();
    let alpha = root.join("thr_ab12cd34-1/example-app-service");
    let beta = root.join("projects/example-app-service");
    std::fs::create_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&beta).unwrap();
    let alpha = add_project(cx, &alpha);
    let beta = add_project(cx, &beta);
    cx.run_until_parked();
    cx.simulate_window_resize(window, size(px(1312.), px(720.)));
    cx.run_until_parked();
    let alpha_id = format!("project-suffix-{}", alpha.id.0);
    let beta_id = format!("project-suffix-{}", beta.id.0);
    for width in [200., 256.] {
        cx.update_window(window, |_, window, cx| {
            kagan.update(cx, |kagan, cx| kagan.resize_left(px(width), window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(label(cx, window, &alpha_id), "thr_ab12cd34-1");
        assert_eq!(label(cx, window, &beta_id), "projects");
        for id in [&alpha.id, &beta.id] {
            let (_, width) = span(cx, window, &format!("project-name-{id}")).expect("name");
            assert!(width >= 40., "name width {width}");
        }
        let (alpha_x, alpha_w) = span(cx, window, &alpha_id).expect("alpha");
        let (_beta_x, beta_w) = span(cx, window, &beta_id).expect("beta");
        assert!(alpha_w > 32., "alpha suffix {alpha_w}");
        assert!(beta_w > 32., "beta suffix {beta_w}");
        assert_eq!(
            visible_of(cx, window, &format!("project-new-{}", alpha.id.0)),
            Some(false),
            "the row's controls take room at rest (width {width})"
        );
        let (row_x, row_w) = span(cx, window, &format!("project-{}", alpha.id.0)).expect("row");
        assert!(
            alpha_x + alpha_w <= row_x + row_w + 1.,
            "suffix {alpha_x}+{alpha_w} row {row_x}+{row_w}"
        );
    }
}

#[gpui::test]
fn a_narrow_opening_grows_back_to_the_preferred_sidebar(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(760.), px(720.)));
    cx.run_until_parked();
    cx.simulate_window_resize(window, size(px(1312.), px(720.)));
    cx.run_until_parked();
    let width = span(cx, window, "sidebar-pane").expect("sidebar").1;
    assert!(width > 240., "sidebar {width}");
    let saved_width = saved(cx, "main.left-width");
    if let Some(value) = saved_width.as_f64() {
        assert!(
            (value - 200.).abs() > 1.,
            "a squeezed width was saved: {value}"
        );
    }
}

#[gpui::test]
fn the_left_width_survives_resizes_and_settings(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "main.left-width", json!(300.));
    for width in [848., 1492., 948., 1312.] {
        cx.simulate_window_resize(window, size(px(width), px(720.)));
        cx.run_until_parked();
        let left = span(cx, window, "sidebar-pane").expect("sidebar").1;
        assert!((left - 300.).abs() < 2., "sidebar {left} at {width}");
    }
    open_settings(cx, window);
    cx.run_until_parked();
    assert!(!shows(cx, window, "sidebar-pane"));
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    let left = span(cx, window, "sidebar-pane").expect("sidebar").1;
    assert!((left - 300.).abs() < 2., "sidebar after settings {left}");
}

#[gpui::test]
fn a_narrow_window_clamps_a_wide_left_sidebar_so_header_actions_do_not_overlap(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "main.left-width", json!(340.));
    cx.simulate_window_resize(window, size(px(1312.), px(720.)));
    cx.run_until_parked();
    let wide = span(cx, window, "sidebar-pane").expect("wide sidebar").1;
    assert!((wide - 340.).abs() < 2., "wide sidebar {wide}");

    cx.simulate_window_resize(window, size(px(720.), px(720.)));
    cx.run_until_parked();
    let (header_x, header_w) = span(cx, window, "page-header").expect("page header");
    assert!(
        header_x + header_w <= 720. + 1.,
        "page header overflowed 720px window: {header_x} + {header_w}"
    );
    let (actions_x, actions_w) = span(cx, window, "header-actions").expect("header actions");
    let (door_x, _) = span(cx, window, "right-sidebar-toggle").expect("right drawer door");
    assert!(
        actions_x + actions_w <= door_x + 1.,
        "header actions ({actions_x} + {actions_w}) overlapped right drawer door ({door_x})"
    );

    cx.simulate_window_resize(window, size(px(680.), px(720.)));
    cx.run_until_parked();
    assert!(!shows(cx, window, "sidebar-pane"));

    cx.simulate_window_resize(window, size(px(1312.), px(720.)));
    cx.run_until_parked();
    let restored = span(cx, window, "sidebar-pane")
        .expect("restored sidebar")
        .1;
    assert!((restored - 340.).abs() < 2., "restored sidebar {restored}");
}

#[gpui::test]
fn a_chosen_minimum_width_stays_when_the_window_is_wide(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_window_resize(window, size(px(1312.), px(720.)));
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.resize_left(px(200.), window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let width = span(cx, window, "sidebar-pane").expect("sidebar").1;
    assert!((width - 200.).abs() < 8., "sidebar {width}");
    let saved_width = saved(cx, "main.left-width").as_f64().unwrap();
    assert!((saved_width - 200.).abs() < 1., "saved {saved_width}");
}

#[gpui::test]
fn the_left_toggle_names_the_sidebar_that_is_drawn(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "main.left-sidebar", json!(true));
    cx.simulate_window_resize(window, size(px(640.), px(720.)));
    cx.run_until_parked();
    assert!(!shows(cx, window, "sidebar-pane"));
    assert_eq!(label(cx, window, "left-sidebar-toggle"), "Show list");
    assert_eq!(
        value_of(cx, window, "left-sidebar-toggle").as_deref(),
        Some("hidden")
    );
    assert_eq!(saved(cx, "main.left-sidebar"), json!(true));
    cx.simulate_window_resize(window, size(px(1312.), px(720.)));
    cx.run_until_parked();
    assert!(shows(cx, window, "sidebar-pane"));
    assert_eq!(label(cx, window, "left-sidebar-toggle"), "Hide list");
    assert_eq!(
        value_of(cx, window, "left-sidebar-toggle").as_deref(),
        Some("shown")
    );
}

#[gpui::test]
fn archived_footer_appears_only_after_archive(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    assert!(!shows(cx, window, "archived"));
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("ArchiveThread"));
    wait_until(cx, |cx| shows(cx, window, "archived"));
    click(cx, window, "archived");
    assert_eq!(selected_of(cx, window, "project-prj_kagan"), Some(false));
    assert!(shows(cx, window, "archived-search"));
}

#[gpui::test]
fn a_thread_row_draws_one_action_only_while_it_is_in_use(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let actions = format!("thread-actions-{}", id.0);
    assert!(
        !shows(cx, window, &actions),
        "the menu is out of sight while the row is at rest"
    );
    focus_row(cx, window, &format!("thread-{}", id.0));
    assert!(
        shows(cx, window, &actions),
        "the menu comes out with the row's focus"
    );
    assert!(
        !present(cx, window, &format!("thread-archive-{}", id.0)),
        "Archive lives only in the menu, not on the row"
    );
}

// C65: the action keeps its room in the row, so a long title's ellipsis never lands under it.
#[gpui::test]
fn a_thread_rows_title_stops_clear_of_its_action(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = named_thread(
        cx,
        "Design audit of the settings page and every row around it",
    );
    let title = format!("thread-{}-title", id.0);
    let action = format!("thread-actions-{}", id.0);
    let clear = |cx: &mut TestAppContext| {
        let title = bounds_of(cx, window, &title);
        let action = bounds_of(cx, window, &action);
        assert!(
            title.right() <= action.left(),
            "the title runs under the action: {title:?} {action:?}"
        );
    };
    clear(cx);
    focus_row(cx, window, &format!("thread-{}", id.0));
    clear(cx);
    click(cx, window, &format!("thread-{}", id.0));
    clear(cx);
}

#[gpui::test]
fn thread_actions_on_a_focused_row_opens_that_rows_menu(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let shown = run_shell(cx);
    click(cx, window, &format!("thread-{}", shown.0));
    let row = run_shell(cx);
    focus_row(cx, window, &format!("thread-{}", row.0));
    cx.simulate_keystrokes(window, &chord("ThreadActions"));
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
    click(cx, window, "thread-archive");
    wait_until(cx, |cx| !present(cx, window, &format!("thread-{}", row.0)));
    assert!(
        present(cx, window, &format!("thread-{}", shown.0)),
        "the focused row's menu archived that row, not the shown thread"
    );
}

#[gpui::test]
fn escape_from_a_row_menu_returns_to_the_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    hover_row(cx, window, &format!("thread-{}", id.0));
    click(cx, window, &format!("thread-actions-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "popup-menu"));
    assert_eq!(
        focused_of(cx, window, &format!("thread-{}", id.0)),
        Some(true),
        "Escape gave the keyboard back to the row"
    );
}

#[gpui::test]
fn the_row_menu_draws_archive_with_its_key(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    hover_row(cx, window, &format!("thread-{}", id.0));
    click(cx, window, &format!("thread-actions-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
    assert!(shows(cx, window, "thread-archive-key"));
    assert!(
        value_of(cx, window, "thread-archive-key").is_some_and(|key| !key.is_empty()),
        "Archive draws the key it answers to"
    );
}

#[gpui::test]
fn the_row_menu_draws_its_keys_in_one_column(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    hover_row(cx, window, &format!("thread-{}", id.0));
    click(cx, window, &format!("thread-actions-{}", id.0));
    wait_until(cx, |cx| shows(cx, window, "popup-menu"));
    let mut rights = Vec::new();
    for (label, key) in [
        ("thread-pin-label", "thread-pin-key"),
        ("thread-archive-label", "thread-archive-key"),
        ("thread-rename-label", "thread-rename-key"),
        ("thread-copy-id-label", "thread-copy-id-key"),
    ] {
        let (label_x, label_width) = span(cx, window, label).expect("the menu label");
        let (key_x, key_width) = span(cx, window, key).expect("the menu key");
        let gap = key_x - (label_x + label_width);
        assert!(
            gap >= 16.,
            "{label} is only {gap} points from its key column"
        );
        rights.push(key_x + key_width);
    }
    let first = rights[0];
    assert!(
        rights.iter().all(|right| (right - first).abs() <= 1.),
        "the menu keys end in different columns: {rights:?}"
    );
}

pub(crate) fn named_thread(cx: &mut TestAppContext, title: &str) -> kg_domain::ThreadId {
    let id = run_shell(cx);
    let renamed = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Rename {
                id: id.clone(),
                title: title.into(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(renamed).unwrap();
    cx.run_until_parked();
    id
}

#[gpui::test]
fn archive_on_a_focused_row_archives_that_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let shown = named_thread(cx, "Shown thread");
    let row = named_thread(cx, "Focused row");
    click(cx, window, &format!("thread-{}", shown.0));
    focus_row(cx, window, &format!("thread-{}", row.0));
    cx.simulate_keystrokes(window, &chord("ArchiveThread"));
    wait_until(cx, |cx| thread_record(cx, &row).archived_at.is_some());
    assert!(
        thread_record(cx, &shown).archived_at.is_none(),
        "the key archived the row that drew it"
    );
}

#[gpui::test]
fn pin_on_a_focused_row_pins_that_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let shown = named_thread(cx, "Shown thread");
    let row = named_thread(cx, "Focused row");
    click(cx, window, &format!("thread-{}", shown.0));
    focus_row(cx, window, &format!("thread-{}", row.0));
    cx.simulate_keystrokes(window, &chord("TogglePinned"));
    wait_until(cx, |cx| thread_record(cx, &row).pinned);
    assert!(!thread_record(cx, &shown).pinned);
}

#[gpui::test]
fn copy_thread_id_on_a_focused_row_copies_that_row(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let shown = named_thread(cx, "Shown thread");
    let row = named_thread(cx, "Focused row");
    click(cx, window, &format!("thread-{}", shown.0));
    focus_row(cx, window, &format!("thread-{}", row.0));
    cx.simulate_keystrokes(window, &chord("CopyThreadId"));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| cx.read_from_clipboard())
            .and_then(|item| item.text()),
        Some(row.to_string()),
        "the key copied the shown thread's id instead"
    );
}

#[gpui::test]
fn rename_on_a_focused_row_renames_that_row(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let shown = named_thread(cx, "Shown thread");
    let row = named_thread(cx, "Focused row");
    click(cx, window, &format!("thread-{}", shown.0));
    focus_row(cx, window, &format!("thread-{}", row.0));
    cx.simulate_keystrokes(window, &chord("RenameThread"));
    wait_until(cx, |cx| shows(cx, window, "thread-title-input"));
    assert_eq!(
        cx.update(|cx| kagan.read(cx).shown_thread(cx)),
        Some(row.clone())
    );
    cx.simulate_input(window, "Notes");
    cx.simulate_keystrokes(window, "enter");
    wait_until(cx, |cx| thread_record(cx, &row).title == "Notes");
    assert_ne!(thread_record(cx, &shown).title, "Notes");
}

#[gpui::test]
fn move_on_a_focused_row_files_that_row_without_showing_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let shown_thread = named_thread(cx, "Shown thread");
    let row = named_thread(cx, "Focused row");
    click(cx, window, &format!("thread-{}", shown_thread.0));
    focus_row(cx, window, &format!("thread-{}", row.0));
    cx.simulate_keystrokes(window, &chord("MoveThread"));
    cx.run_until_parked();
    assert!(shows(cx, window, "thread-move-personal"));
    cx.simulate_keystrokes(window, "down enter");
    wait_until(cx, |cx| {
        thread_record(cx, &row).project_id == ProjectId::personal()
    });
    assert_eq!(shown(cx, &kagan), Some(shown_thread));
}

#[gpui::test]
fn the_row_menus_move_item_files_its_row_without_opening_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let shown_thread = named_thread(cx, "Shown thread");
    let row = named_thread(cx, "Focused row");
    click(cx, window, &format!("thread-{}", shown_thread.0));
    hover_row(cx, window, &format!("thread-{row}"));
    click(cx, window, &format!("thread-actions-{row}"));
    cx.run_until_parked();
    // "Move to project…" is the fifth row of the row menu. It opens the card on the thread's
    // own project, and Down + Enter files the row under the next project without opening it.
    cx.simulate_keystrokes(window, "down down down down down enter");
    wait_until(cx, |cx| shows(cx, window, "thread-move-search"));
    cx.simulate_keystrokes(window, "down enter");
    wait_until(cx, |cx| {
        thread_record(cx, &row).project_id == ProjectId::personal()
    });
    assert_eq!(shown(cx, &kagan), Some(shown_thread));
}

pub(crate) fn focus_row(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) {
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    for _ in 0..40 {
        if focused_of(cx, window, name) == Some(true) {
            return;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    panic!("{name} never took focus");
}

#[gpui::test]
fn left_and_right_fold_and_unfold_the_focused_project(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    focus_row(cx, window, "project-prj_kagan");

    press_key(cx, window, "left");
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "project-disclose-prj_kagan"),
        "Show threads in Kagan project"
    );

    press_key(cx, window, "right");
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "project-disclose-prj_kagan"),
        "Hide threads in Kagan project"
    );
}

#[gpui::test]
fn new_thread_on_a_focused_project_starts_it_there(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let path = data.path().join("other");
    std::fs::create_dir_all(&path).unwrap();
    let other = add_project(cx, &path);
    cx.run_until_parked();
    focus_row(cx, window, &format!("project-{}", other.id.0));

    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| screen_read::start_project(kagan.read(cx))),
        Some(other.id)
    );
}

#[gpui::test]
fn the_project_controls_are_hidden_at_rest_and_drawn_on_hover(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    assert_eq!(
        visible_of(cx, window, "project-disclose-prj_kagan"),
        Some(false),
        "the controls are drawn at rest"
    );
    let refused = cx
        .update_window(window, |_, window, _| {
            crate::ui_dispatch::located(
                window,
                &ElementId::Name("project-disclose-prj_kagan".into()),
                None,
            )
        })
        .unwrap();
    match refused {
        Err(OpError::NotFound(why)) if why.contains("is not visible") => {}
        other => panic!("a click reached a control drawn out of sight: {other:?}"),
    }
    hover_row(cx, window, "project-prj_kagan");
    assert_eq!(
        visible_of(cx, window, "project-disclose-prj_kagan"),
        Some(true),
        "hovering the row did not draw its controls"
    );
}

pub(crate) fn hover_row(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) {
    let bounds = cx
        .update_window(window, |_, window, _| {
            crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
                .unwrap()
                .bounds
        })
        .unwrap();
    hover_to(
        cx,
        window,
        point(bounds.origin.x + px(5.), bounds.origin.y + px(5.)),
    );
    cx.run_until_parked();
}

#[gpui::test]
fn a_nested_row_keeps_its_actions_inside_the_narrow_sidebar(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    set_preference(cx, "main.left-width", json!(200));
    let mut chain = vec![run_shell(cx)];
    for _ in 0..4 {
        let child = run_child(cx, chain.last().expect("parent"));
        chain.push(child);
    }
    cx.run_until_parked();
    let (sidebar_x, sidebar_w) = span(cx, window, "sidebar-pane").expect("sidebar-pane");
    let right = sidebar_x + sidebar_w;
    for thread in chain.iter().skip(1) {
        hover_row(cx, window, &format!("thread-{thread}"));
        cx.run_until_parked();
        let control = format!("thread-actions-{thread}");
        let (x, w) = span(cx, window, &control).expect("row control");
        assert!(
            x + w <= right + 0.5,
            "{control} ends at {} past the sidebar edge {right}",
            x + w
        );
    }
}

#[gpui::test]
fn a_row_menu_acts_on_its_own_row_while_another_thread_is_shown(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let shown_thread = run_shell(cx);
    let row = run_shell(cx);
    click(cx, window, &format!("thread-{shown_thread}"));
    assert_eq!(shown(cx, &kagan), Some(shown_thread.clone()));
    hover_row(cx, window, &format!("thread-{row}"));
    click(cx, window, &format!("thread-actions-{row}"));
    cx.run_until_parked();
    click(cx, window, "thread-pin");
    cx.run_until_parked();
    assert!(crate::tests::kagan::thread_record(cx, &row).pinned);
    assert!(!crate::tests::kagan::thread_record(cx, &shown_thread).pinned);
    assert_eq!(shown(cx, &kagan), Some(shown_thread));
}

#[gpui::test]
fn the_child_chevron_folds_without_selecting_its_parent(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let parent = run_shell(cx);
    let child = run_child(cx, &parent);
    let other = run_shell(cx);
    click(cx, window, &format!("thread-{other}"));
    assert_eq!(shown(cx, &kagan), Some(other.clone()));
    hover_row(cx, window, &format!("thread-{parent}"));
    click(cx, window, &format!("thread-disclose-{parent}"));
    cx.run_until_parked();
    assert!(!present(cx, window, &format!("thread-{child}")));
    assert_eq!(shown(cx, &kagan), Some(other));
}

#[gpui::test]
fn left_and_right_fold_a_thread_with_children(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let parent = run_shell(cx);
    let child = run_child(cx, &parent);
    focus_row(cx, window, &format!("thread-{parent}"));
    press_key(cx, window, "left");
    cx.run_until_parked();
    assert!(!present(cx, window, &format!("thread-{child}")));
    press_key(cx, window, "right");
    cx.run_until_parked();
    assert!(shows(cx, window, &format!("thread-{child}")));
}

fn center_of(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> gpui::Point<gpui::Pixels> {
    cx.update_window(window, |_, window, _| {
        let bounds = crate::ui_registry::find(window, &ElementId::Name(name.into()))
            .unwrap_or_else(|| panic!("{name}"))
            .bounds;
        point(
            bounds.origin.x + bounds.size.width / 2.,
            bounds.origin.y + bounds.size.height / 2.,
        )
    })
    .unwrap()
}

fn hint_of(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> Option<String> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.into()))
            .and_then(|element| element.hint.as_deref().map(str::to_owned))
    })
    .unwrap()
}

#[gpui::test]
fn the_personal_header_says_what_it_holds_on_hover(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    wait_until(cx, |cx| shows(cx, window, "project-personal"));
    let at = center_of(cx, window, "project-personal");
    hover_to(cx, window, at);
    cx.run_until_parked();
    assert_eq!(
        hint_of(cx, window, "project-personal").as_deref(),
        Some("Threads that are not in a project. Each one gets its own folder.")
    );
}

#[gpui::test]
fn a_theme_row_height_and_body_size_reach_the_sidebar(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let thread = run_shell(cx);
    let row = format!("thread-{}", thread.0);
    wait_until(cx, |cx| present(cx, window, &row));
    let height = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| {
            f32::from(
                crate::ui_registry::find(window, &ElementId::Name(row.clone().into()))
                    .expect("thread row")
                    .bounds
                    .size
                    .height,
            )
        })
        .unwrap()
    };
    assert!((height(cx) - 28.).abs() < 0.5, "default row {}", height(cx));

    cx.update(|cx| {
        crate::theme::set_look_for_test(
            kg_domain::Look {
                row: 22,
                type_sizes: kg_domain::TypeSizes {
                    body: 12,
                    ..Default::default()
                },
                ..Default::default()
            },
            cx,
        );
    });
    cx.run_until_parked();
    assert!((height(cx) - 22.).abs() < 0.5, "themed row {}", height(cx));
    let body = cx.update(|cx| crate::theme::type_body(cx));
    assert!((body - 12.).abs() < 0.5);
}

#[gpui::test]
fn focus_sidebar_leaves_settings_before_it_takes_focus(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("OpenSettings"));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), None);
    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| kagan.read(cx).shown_thread(cx)), Some(id));
}

// A name keeps the width the row has, not half of it, and its whole self stays in the tooltip.
#[gpui::test]
fn a_long_name_takes_the_rows_width_and_keeps_its_whole_self_in_a_tooltip(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    // Two projects of one name: the row keeps a suffix, and the name is still long enough to cut.
    let alpha = data
        .path()
        .join("thr_ab12cd34-1/a-project-whose-name-is-long-enough-to-be-cut");
    let beta = data
        .path()
        .join("projects/a-project-whose-name-is-long-enough-to-be-cut");
    std::fs::create_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&beta).unwrap();
    let alpha = add_project(cx, &alpha);
    let _beta = add_project(cx, &beta);
    cx.run_until_parked();
    cx.simulate_window_resize(window, size(px(1312.), px(720.)));
    cx.run_until_parked();
    let name = format!("project-name-{}", alpha.id.0);
    let row = format!("project-{}", alpha.id.0);
    let (_, name_width) = span(cx, window, &name).expect("the name");
    let (_, row_width) = span(cx, window, &row).expect("the row");
    assert!(
        name_width > row_width * 0.5,
        "the name is {name_width} of the row's {row_width}"
    );

    let id = run_shell(cx);
    let title = "A thread title long enough that the row cannot hold all of it";
    let renamed = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Rename {
                id: id.clone(),
                title: title.into(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(renamed).unwrap();
    wait_until(cx, |cx| {
        hint_of(cx, window, &format!("thread-{}", id.0)).as_deref() == Some(title)
    });
}

#[gpui::test]
fn each_project_header_after_the_first_sits_eight_points_below_the_one_before(
    cx: &mut TestAppContext,
) {
    let (_kagan, window, data) = open(cx);
    let first_path = data.path().join("first-project");
    let second_path = data.path().join("second-project");
    std::fs::create_dir_all(&first_path).unwrap();
    std::fs::create_dir_all(&second_path).unwrap();
    let first = add_project(cx, &first_path);
    let second = add_project(cx, &second_path);
    cx.run_until_parked();
    let first = crate::tests::kagan::bounds_of(cx, window, &format!("project-{}", first.id.0));
    let second = crate::tests::kagan::bounds_of(cx, window, &format!("project-{}", second.id.0));
    let gap = (second.origin.y - first.origin.y).as_f32() - first.size.height.as_f32();
    assert!(
        (gap - 8.).abs() < 0.5,
        "the second project starts {gap} points after the first"
    );
}

// The chosen project is one fill across its row, its hover controls drawn on it,
// so it never reads as two pills glued together.
#[gpui::test]
fn a_selected_project_row_is_one_fill_across_the_row(cx: &mut TestAppContext) {
    use kg_kit::component::ActiveTheme as _;
    let (_kagan, window, data) = open(cx);
    let (_repo, project) = crate::tests::kagan::committed_repo(cx, data.path());
    hover_row(cx, window, &format!("project-{}", project.id.0));
    click(cx, window, &format!("project-new-{}", project.id.0));
    wait_until(cx, |cx| shows(cx, window, "program-row"));
    let id = format!("project-{}", project.id.0);
    let actions_id = format!("project-actions-{}", project.id.0);
    let (x, y, width, height) = cx
        .update_window(window, |_, window, _| {
            let element = crate::ui_registry::find(window, &ElementId::Name(id.clone().into()))
                .expect("the selected project row");
            let bounds = element.bounds;
            (
                f32::from(bounds.origin.x),
                f32::from(bounds.origin.y),
                f32::from(bounds.size.width),
                f32::from(bounds.size.height),
            )
        })
        .unwrap();
    // The chosen row keeps its controls in view at the row's right end, on the same fill.
    let actions = span(cx, window, &actions_id).expect("the project controls");
    let right = actions.0 + actions.1;
    assert!(right > x + width, "the controls extend past the face");
    let fill = cx.update(|cx| cx.theme().sidebar_accent);
    let scale = cx
        .update_window(window, |_, window, _| window.scale_factor())
        .unwrap();
    let covered = cx
        .update_window(window, |_, window, _| {
            window.painted_quads().into_iter().any(|quad| {
                let bounds = quad.bounds;
                let (qx, qy) = (
                    bounds.origin.x.as_f32() / scale,
                    bounds.origin.y.as_f32() / scale,
                );
                let (qw, qh) = (
                    bounds.size.width.as_f32() / scale,
                    bounds.size.height.as_f32() / scale,
                );
                quad.background == fill.into()
                    && qx <= x + 0.5
                    && (qy - y).abs() < 1.
                    && (qh - height).abs() < 1.
                    && qx + qw >= right - 1.
            })
        })
        .unwrap();
    assert!(covered, "the selected fill ends before the row's controls");
}

// C76: a project's hover controls take no room until the row shows them, so its name and suffix
// keep the width they used to reserve, and hovering the row does not re-cut either.
#[gpui::test]
fn a_long_project_name_keeps_the_room_its_controls_would_take(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let alpha = data
        .path()
        .join("thr_ab12cd34-1/a-project-with-a-long-name");
    let beta = data.path().join("projects/a-project-with-a-long-name");
    std::fs::create_dir_all(&alpha).unwrap();
    std::fs::create_dir_all(&beta).unwrap();
    let alpha = add_project(cx, &alpha);
    let _beta = add_project(cx, &beta);
    cx.run_until_parked();
    let suffix = format!("project-suffix-{}", alpha.id.0);
    let (suffix_x, suffix_w) = span(cx, window, &suffix).expect("the suffix");
    let (list_x, list_w) = span(cx, window, "threads-rows").expect("the list");
    assert!(
        suffix_x + suffix_w > list_x + list_w - 24.,
        "the suffix ends at {} of the list's {}",
        suffix_x + suffix_w,
        list_x + list_w
    );
    hover_row(cx, window, &format!("project-{}", alpha.id.0));
    let (_, hovered) = span(cx, window, &suffix).expect("the suffix");
    assert_eq!(hovered, suffix_w, "hovering the row re-cut its name");
}

// B: the chosen row keeps its one action in view at rest, and it takes its room from the title,
// so the pointer arriving does not move anything.
#[gpui::test]
fn the_chosen_thread_row_keeps_its_action_in_view_without_moving(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let shown = run_shell(cx);
    let other = run_shell(cx);
    click(cx, window, &format!("thread-{}", shown.0));
    let action = format!("thread-actions-{}", shown.0);
    assert_eq!(
        visible_of(cx, window, &action),
        Some(true),
        "the chosen row hid its action"
    );
    assert_eq!(
        visible_of(cx, window, &format!("thread-actions-{}", other.0)),
        Some(false),
        "a row at rest drew its action"
    );
    let title = format!("thread-{}-title", shown.0);
    let (title_x, title_w) = span(cx, window, &title).expect("the title");
    let (action_x, _) = span(cx, window, &action).expect("the action");
    assert!(
        title_x + title_w <= action_x + 0.5,
        "the title runs under its action"
    );
    hover_row(cx, window, &format!("thread-{}", shown.0));
    let (_, hovered) = span(cx, window, &title).expect("the title");
    assert_eq!(hovered, title_w, "hovering the row moved its title");
}

// B, on a project: the chosen header keeps its `+` and `...` in view, and they take their room
// from the name rather than drawing over it.
#[gpui::test]
fn the_chosen_project_row_keeps_its_controls_in_view_without_moving(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let path = data.path().join("chosen-project");
    std::fs::create_dir_all(&path).unwrap();
    let project = add_project(cx, &path);
    cx.run_until_parked();
    let row = format!("project-{}", project.id.0);
    click(cx, window, &row);
    cx.run_until_parked();
    let new = format!("project-new-{}", project.id.0);
    assert_eq!(
        visible_of(cx, window, &new),
        Some(true),
        "the chosen row hid its controls"
    );
    let (_, rest) = span(cx, window, &new).expect("the controls");
    hover_row(cx, window, &row);
    let (_, hovered) = span(cx, window, &new).expect("the controls");
    assert_eq!(hovered, rest, "hovering the row moved its controls");
}

#[gpui::test]
fn the_list_rows_end_before_the_scroll_gutter(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let ids: Vec<_> = (0..40).map(|_| run_program(cx, "true")).collect();
    cx.run_until_parked();
    // The list draws only the rows its window shows, so measure one it did draw.
    let (row_x, row_width) = ids
        .iter()
        .find_map(|id| span(cx, window, &format!("thread-{}", id.0)))
        .expect("a drawn row");
    let (strip_x, _) = span(cx, window, "threads-scroll-strip").expect("the scroll gutter");
    assert!(
        row_x + row_width <= strip_x + 0.5,
        "the row ends at {} past the gutter's left edge {strip_x}",
        row_x + row_width
    );
}

#[gpui::test]
fn a_thread_row_at_rest_keeps_the_sky(cx: &mut TestAppContext) {
    use kg_kit::component::ActiveTheme as _;
    let (_kagan, window, _data) = open(cx);
    let id = run_program(cx, "true");
    cx.run_until_parked();
    let surface = cx.update(|cx| cx.theme().sidebar);
    assert!(
        !filled_with(cx, window, &format!("thread-{}", id.0), surface),
        "the row paints the surface under the sky"
    );
}

#[gpui::test]
fn list_options_sits_with_new_thread_and_search(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    assert!(shows_within(
        cx,
        window,
        "sidebar-list-options",
        "sidebar-top"
    ));
    assert!(!shows_within(
        cx,
        window,
        "sidebar-list-options",
        "sidebar-foot"
    ));
}

fn ask_over_new_thread_form(cx: &mut TestAppContext) -> (AnyWindowHandle, tempfile::TempDir, f32) {
    let (_kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    cx.simulate_window_resize(window, size(px(1492.), px(900.)));
    cx.run_until_parked();
    let page = width_of(cx, window, "center");
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Install hello?".into(), vec![], cx));
    wait_until(cx, |cx| shows(cx, window, "page-drawer"));
    (window, data, page)
}

// The question's drawer over a page takes the drawer's column, so the page keeps its controls.
#[gpui::test]
fn a_question_over_the_new_thread_form_gives_the_page_its_width_back(cx: &mut TestAppContext) {
    let (window, _data, page) = ask_over_new_thread_form(cx);
    assert!(
        !shows(cx, window, "right-overlay-panel"),
        "the question covers the page"
    );
    let (drawer_x, drawer_width) = span(cx, window, "page-drawer").unwrap();
    assert!((drawer_width - 288.).abs() < 2., "drawn {drawer_width}");
    let (start_x, start_width) = span(cx, window, "start").unwrap();
    assert!(
        start_x + start_width <= drawer_x,
        "Start {start_x}+{start_width} sits under the drawer at {drawer_x}"
    );
    let page_now = width_of(cx, window, "center");
    assert!(
        page_now <= page - 280.,
        "the page kept its width: {page} -> {page_now}"
    );
}

// Escape in the drawer takes back the drawing the question raised; the form and the ask stay.
#[gpui::test]
fn escape_takes_the_question_the_page_column_opened_and_leaves_the_page(cx: &mut TestAppContext) {
    let (window, _data, page) = ask_over_new_thread_form(cx);
    for _ in 0..4 {
        if focused_of(cx, window, "needs-you-header") == Some(true) {
            break;
        }
        cx.simulate_keystrokes(window, "f6");
        cx.run_until_parked();
    }
    assert_eq!(
        focused_of(cx, window, "needs-you-header"),
        Some(true),
        "F6 never reached the question's column"
    );
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "page-drawer"));
    assert!(shows(cx, window, "start"), "the page left with the column");
    let back = width_of(cx, window, "center");
    assert!(
        (back - page).abs() < 1.,
        "the page did not get its width back: {page} -> {back}"
    );
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    wait_until(cx, |cx| shows(cx, window, "needs-you-header"));
    assert!(
        shows(cx, window, "page-drawer"),
        "Escape dropped the question, not just its drawing"
    );
}

// A window too narrow for the column still draws the question over the page's edge.
#[gpui::test]
fn a_narrow_window_still_covers_the_page_with_a_question(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    start_in_plain_folder(cx, window, data.path());
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Install hello?".into(), vec![], cx));
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));
    assert!(!shows(cx, window, "page-drawer"), "the page was squeezed");
    // The door stays at the window's top-right even when the narrow window draws the drawer as an
    // overlay.
    assert!(shows(cx, window, "right-sidebar-toggle"));
    assert!(!shows_within(
        cx,
        window,
        "right-sidebar-toggle",
        "right-overlay-panel"
    ));
}

// A click on a tab switches the body and leaves the keyboard in the terminal, so typing and the
// window's own keys still reach it.
#[gpui::test]
fn a_click_on_a_tab_keeps_the_keyboard_in_the_terminal(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    wait_until(cx, |cx| focused_of(cx, window, "terminal") == Some(true));
    show_panels(cx, window);
    click(cx, window, "changes-header");
    assert_eq!(selected_of(cx, window, "changes-header"), Some(true));
    assert_eq!(
        focused_of(cx, window, "terminal"),
        Some(true),
        "the tab took the keyboard"
    );
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    assert!(!left_shown(cx, window), "a window key stopped working");
}

// A thread with nothing to look at opens on its Details, not on a Changes tab that has no changes.
#[gpui::test]
fn a_thread_with_nothing_to_show_opens_on_details(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "details-header"));
    assert_eq!(selected_of(cx, window, "details-header"), Some(true));
    assert_eq!(selected_of(cx, window, "changes-header"), Some(false));
    click(cx, window, "changes-header");
    wait_until(cx, |cx| shows(cx, window, "changes-not-git"));
}

// A thread with files to review still opens on Changes.
#[gpui::test]
fn a_thread_with_changes_still_opens_on_changes(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    repo_thread(cx, window, data.path());
    wait_until(cx, |cx| shows(cx, window, "changes-scope-uncommitted"));
    assert_eq!(selected_of(cx, window, "changes-header"), Some(true));
    assert_eq!(selected_of(cx, window, "details-header"), Some(false));
}

// The drawer belongs to the thread: a page hides it, and the thread brings it back as it was.
#[gpui::test]
fn the_drawer_leaves_a_page_that_is_not_a_thread_and_comes_back(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "page-drawer"));
    cx.simulate_keystrokes(window, &chord("OpenSkills"));
    wait_until(cx, |cx| shows(cx, window, "skill-row-kg-cli"));
    assert!(
        !shows(cx, window, "page-drawer"),
        "the drawer stayed on a page"
    );
    assert!(
        cx.update(|cx| kagan.read(cx).right_open()),
        "the open state went with the drawer"
    );
    click(cx, window, "skills-close");
    wait_until(cx, |cx| shows(cx, window, "page-drawer"));
}

#[gpui::test]
fn opening_a_page_collapses_the_drawer_in_the_same_step(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "page-drawer"));
    let width = cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.open_settings_for_test(window, cx);
        });
        kagan.read(cx).right_width_now(cx)
    });
    assert_eq!(width.unwrap(), 0., "the drawer was still docked");
    cx.run_until_parked();
    assert!(!shows(cx, window, "page-drawer"));
}

#[gpui::test]
fn a_docked_sidebar_header_shares_the_page_spine(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_window_resize(window, size(px(1200.), px(800.)));
    cx.run_until_parked();
    let inset = cx.update(|cx| crate::theme::space(crate::theme::SpaceStep::Sm, cx));
    let surface = bounds_of(cx, window, "page-surface");
    let heading = bounds_of(cx, window, "thread-heading");
    let actions = bounds_of(cx, window, "header-actions");
    assert!(
        (f32::from(heading.origin.x) - (f32::from(surface.origin.x) + inset)).abs() < 0.5,
        "heading starts {} inside the page, expected {inset}",
        f32::from(heading.origin.x) - f32::from(surface.origin.x)
    );
    assert!(
        (f32::from(surface.origin.x + surface.size.width)
            - f32::from(actions.origin.x + actions.size.width)
            - inset)
            .abs()
            < 0.5,
        "actions end inside the page's right edge"
    );
    click(cx, window, "left-sidebar-toggle");
    click(cx, window, "right-sidebar-toggle");
    cx.run_until_parked();
    let hidden = bounds_of(cx, window, "thread-heading");
    let surface = bounds_of(cx, window, "page-surface");
    assert!(
        f32::from(hidden.origin.x) > f32::from(surface.origin.x) + inset + 8.,
        "the header still keeps room for the hidden toggle"
    );
}

#[gpui::test]
fn a_narrow_right_overlay_has_a_scrim_and_can_fill_the_window(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_window_resize(window, size(px(800.), px(720.)));
    cx.run_until_parked();
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "right-overlay-panel"));
    assert!(shows(cx, window, "right-overlay-scrim"));
    assert!(shows(cx, window, "right-full"));
    let scrim = cx.update(|cx| {
        use kg_kit::component::ActiveTheme as _;
        cx.theme()
            .background
            .opacity(crate::design::alpha::DRAWER_SCRIM)
    });
    assert!(filled_with(cx, window, "right-overlay-scrim", scrim));
    click(cx, window, "right-full");
    wait_until(cx, |cx| !shows(cx, window, "center"));
    assert_eq!(selected_of(cx, window, "right-full"), Some(true));
    click(cx, window, "right-full");
    wait_until(cx, |cx| shows(cx, window, "center"));
    assert!(shows(cx, window, "right-overlay-panel"));
}

// The overflow count names the tabs the row had to hide and turns on only then; the add-panel
// `+` is its own control.
#[gpui::test]
fn the_overflow_count_names_the_hidden_tabs_and_not_the_add_panel_control(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "changes-header"));
    assert!(!present(cx, window, "right-tab-more"));
    assert_eq!(label(cx, window, "right-tab-add"), "Add panel");
    for item in [
        "right-add-browser",
        "right-add-terminal",
        "right-add-terminal",
    ] {
        open_panel_menu(cx, window);
        wait_until(cx, |cx| shows(cx, window, item));
        click(cx, window, item);
        cx.run_until_parked();
    }
    let hidden = [
        "changes-header",
        "details-header",
        "right-tab-browser",
        "right-tab-terminal-1",
        "right-tab-terminal-2",
    ]
    .into_iter()
    .filter(|header| !shows(cx, window, header))
    .count();
    assert!(hidden > 0, "the row held every tab");
    assert_eq!(
        value_of(cx, window, "right-tab-all").as_deref(),
        Some(format!("+{hidden}").as_str())
    );
    assert_eq!(label(cx, window, "right-tab-all"), "More tabs");
    assert_eq!(label(cx, window, "right-tab-add"), "Add panel");
    click(cx, window, "right-tab-more");
    assert_eq!(label(cx, window, "right-tab-all-menu"), "More tabs");
}

// K16: the list's top row and the page header sit on one 36-point line, so the Hide list door and
// the Panels door mirror each other to the half point.
#[gpui::test]
fn the_list_toggle_and_the_panels_door_share_one_line(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let middle = |bounds: gpui::Bounds<gpui::Pixels>| {
        f32::from(bounds.origin.y) + f32::from(bounds.size.height) / 2.
    };
    let hide = middle(bounds_of(cx, window, "left-sidebar-toggle"));
    let panels = middle(bounds_of(cx, window, "right-sidebar-toggle"));
    assert!(
        (hide - panels).abs() <= 0.5,
        "the list's door is {hide} and the panels door {panels}, not one line"
    );
}

// The needs banner is one row at thread-row height, and its key hint is drawn at rest rather than
// appearing on hover.
#[gpui::test]
fn the_needs_banner_is_one_row_with_its_key_at_rest(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let shown = run_shell(cx);
    let one = run_shell(cx);
    let two = run_shell(cx);
    click(cx, window, &format!("thread-{}", shown.0));
    let _one = ask(cx, &one, "Still there?");
    let _two = ask(cx, &two, "And here?");
    wait_until(cx, |cx| shows(cx, window, "activity-needs"));

    let banner = bounds_of(cx, window, "activity-needs");
    let row = cx.update(|cx| crate::theme::row_height(cx));
    assert!(
        (banner.size.height.as_f32() - row).abs() < 1.,
        "the banner is {} points tall, not the {row}-point row",
        banner.size.height.as_f32()
    );
    assert_eq!(
        visible_of(cx, window, "needs-key"),
        Some(true),
        "the key hint is hidden until hover"
    );
    assert!(
        value_of(cx, window, "needs-key").is_some_and(|hint| hint.starts_with("Next ")),
        "the hint does not say what the key does: {:?}",
        value_of(cx, window, "needs-key")
    );
    assert!(
        !shows(cx, window, "rail-waiting"),
        "the separate needs-you caption is still drawn"
    );
}

// A strip on the sky over every page, whether the list is shown or hidden: with the list gone the
// page starts below the strip, its corner clear of the window's own buttons.
fn assert_page_below_the_strip(cx: &mut TestAppContext, window: AnyWindowHandle) {
    assert!(shows(cx, window, "page-strip"), "no strip over the page");
    assert!(
        shows(cx, window, "left-sidebar-toggle"),
        "no door back to the list"
    );
    let strip = bounds_of(cx, window, "page-strip");
    let page = bounds_of(cx, window, "page-surface");
    assert!(
        page.origin.y.as_f32() + 0.5 >= (strip.origin.y + strip.size.height).as_f32(),
        "the page starts at {} under the strip's {}",
        page.origin.y.as_f32(),
        (strip.origin.y + strip.size.height).as_f32()
    );
    #[cfg(target_os = "macos")]
    {
        let toggle = bounds_of(cx, window, "left-sidebar-toggle");
        assert!(
            toggle.origin.x.as_f32() >= crate::design::fixed::TRAFFIC_LIGHT_INSET,
            "the door starts at {} under the window's own buttons",
            toggle.origin.x.as_f32()
        );
    }
}

#[gpui::test]
fn every_page_kind_keeps_its_corner_clear_of_the_window_buttons(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    assert_page_below_the_strip(cx, window);

    cx.simulate_keystrokes(window, &chord("OpenSettings"));
    wait_until(cx, |cx| shows(cx, window, "settings-page"));
    assert_page_below_the_strip(cx, window);
    assert!(
        hint_of(cx, window, "left-sidebar-toggle")
            .is_some_and(|hint| hint.contains("Settings hides the list")),
        "the disabled door does not say why"
    );
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();

    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    cx.dispatch_action(window, crate::kagan::actions::ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-title"));
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    assert_page_below_the_strip(cx, window);
}

fn a_page_plugin(data: &std::path::Path) {
    let root = data.join("page");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        root.join("kagan.json"),
        json!({
            "id": "dev.test.page",
            "name": "Page",
            "version": "1.0.0",
            "kagan": ">=0.27.0",
            "entry": "main.js",
            "instructions": "A surface fixture.",
            "powers": {},
            "ui": {"panels": [{"id": "page", "title": "Board", "web": "ui/index.html", "placement": "center"}]}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(root.join("main.js"), "\n// @ts-check\n").unwrap();
    std::fs::create_dir(root.join("ui")).unwrap();
    std::fs::write(root.join("ui/index.html"), "<p>page</p>").unwrap();
    insert_plugin(
        data,
        &plugin(
            "dev.test.page",
            root,
            json!({"powers": {}, "downloads": {}, "folders": {}}),
        ),
    );
}

#[gpui::test]
fn a_plugin_page_keeps_its_corner_clear_of_the_window_buttons(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins_then(cx, a_page_plugin);
    let opened = cx.update(|cx| {
        Workspace::dispatch(
            Op::Surface(kg_domain::SurfaceOp::Open {
                plugin: kg_domain::PluginId("dev.test.page".into()),
                id: "page".into(),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(opened).unwrap();
    wait_until(cx, |cx| shows(cx, window, "surface-page"));
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    assert_page_below_the_strip(cx, window);
}

// Off macOS nothing draws over the window's left edge, so the strip starts at the page's own inset.
#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn the_strip_starts_at_the_windows_edge_off_macos(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    let toggle = bounds_of(cx, window, "left-sidebar-toggle");
    let inset = crate::design::fixed::PAGE_INSET;
    assert!(
        toggle.origin.x.as_f32() <= inset + 12.5,
        "the door starts at {} with no window buttons to clear",
        toggle.origin.x.as_f32()
    );
}

#[gpui::test]
fn sidebar_doors_and_project_actions_keep_their_accessible_names(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open_with_plugins_then(cx, a_page_plugin);
    let project_dir = data.path().join("alpha");
    std::fs::create_dir_all(&project_dir).unwrap();
    let project = add_project(cx, &project_dir);
    cx.run_until_parked();

    assert_eq!(label(cx, window, "automations-door"), "Automations");
    assert_eq!(label(cx, window, "skills-door"), "Skills");
    assert_eq!(label(cx, window, "plugins-door"), "Plugins");
    assert_eq!(label(cx, window, "settings-door"), "Settings");

    let actions_id = format!("project-actions-{}", project.id.0);
    assert_eq!(label(cx, window, &actions_id), "Project actions");
}

#[gpui::test]
fn a_child_thread_row_draws_only_its_left_connector_line(cx: &mut TestAppContext) {
    use kg_kit::component::ActiveTheme as _;
    let (_kagan, window, _data) = open(cx);
    let parent = run_shell(cx);
    let child = run_child(cx, &parent);
    cx.run_until_parked();
    let row = format!("thread-{child}");
    assert!(shows(cx, window, &row));
    let (border, ring) = cx.update(|cx| (cx.theme().border, cx.theme().ring));
    let scale = cx
        .update_window(window, |_, window, _| window.scale_factor())
        .unwrap();
    let connector_only = |cx: &mut TestAppContext| {
        let bounds = bounds_of(cx, window, &row);
        let (left, top) = (
            f32::from(bounds.origin.x) * scale,
            f32::from(bounds.origin.y) * scale,
        );
        let (right, bottom) = (
            left + f32::from(bounds.size.width) * scale,
            top + f32::from(bounds.size.height) * scale,
        );
        let mut connector = false;
        for quad in painted(cx, window) {
            if quad.background != border.into() && quad.border_color != border {
                continue;
            }
            let visible = quad.bounds.intersect(&quad.content_mask.bounds);
            let (ql, qt) = (visible.origin.x.as_f32(), visible.origin.y.as_f32());
            let (qr, qb) = (
                ql + visible.size.width.as_f32(),
                qt + visible.size.height.as_f32(),
            );
            if qr < left - scale - 0.01 || ql > right || qb < top || qt > bottom {
                continue;
            }
            let vertical = qr - ql <= scale + 0.01 && qb - qt >= bottom - top - scale;
            assert!(
                vertical
                    && qr <= left + 0.01
                    && (qt - top).abs() <= scale
                    && (qb - bottom).abs() <= scale,
                "child row painted a border other than its left connector: \
                 visible=({ql},{qt},{qr},{qb}) row=({left},{top},{right},{bottom})"
            );
            connector = true;
        }
        connector
    };
    assert!(
        connector_only(cx),
        "child row painted no left connector line"
    );
    assert!(
        !ringed_with(cx, window, &row, ring),
        "unfocused child row painted a focus ring"
    );
    focus_row(cx, window, &row);
    assert_eq!(focused_of(cx, window, &row), Some(true));
    assert!(connector_only(cx), "focus replaced the left connector line");
    assert!(
        ringed_with(cx, window, &row, ring),
        "focused child row painted no focus ring"
    );
}
