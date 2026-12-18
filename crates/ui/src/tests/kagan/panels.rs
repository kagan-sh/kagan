use super::chord;
use gpui::{AppContext as _, TestAppContext, px, size};
use kg_core::Workspace;
use kg_domain::{ApprovalDetail, InteractionOption, Op, PluginId, PluginOp, ProjectId};

use kg_plugins::HostUi;

use crate::kagan::changes::POLL;
use kg_core::TYPING_QUIET;

use super::{
    PAGE, bounds_of, click, focused_of, frames_requested_by_a_draw, label, open, open_lines,
    open_surface, open_with_plugins, pending, press_key, repo_thread, run_hidden_shell, run_shell,
    selected_of, set_preference, setup, show_panels, shows, thread_record, value_of, wait_until,
};

#[gpui::test]
fn opening_again_brings_the_same_window_forward(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let first = cx.update(crate::open_window);
    cx.foreground_executor().block_test(first).unwrap();
    cx.run_until_parked();
    let second = cx.update(crate::open_window);
    cx.foreground_executor().block_test(second).unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

// Two shows while the first open is still in flight share that one window, and the queued
// actions run in order: settings first, then skills, so the skills page is showing.
#[gpui::test]
fn concurrent_shows_while_opening_share_one_window_and_run_actions_in_order(
    cx: &mut TestAppContext,
) {
    let _data = setup(cx);
    let settings = cx.update(crate::kagan::show_settings);
    let skills = cx.update(crate::kagan::show_skills);
    cx.foreground_executor().block_test(settings).unwrap();
    cx.foreground_executor().block_test(skills).unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    let window = cx.update(|cx| cx.windows()[0]);
    assert!(
        shows(cx, window, "skills-search"),
        "the second queued action runs last"
    );
}

// Dropping the first show's task cannot cancel the in-flight open: the driver is detached, so
// the second waiter still resolves and the main window is never wedged in `Opening`.
#[gpui::test]
fn dropping_the_first_show_does_not_wedge_the_main_window(cx: &mut TestAppContext) {
    let _data = setup(cx);
    let first = cx.update(crate::kagan::show);
    drop(first);
    let second = cx.update(crate::kagan::show);
    cx.foreground_executor().block_test(second).unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

#[gpui::test]
fn the_right_sidebar_opens_and_closes_from_its_shortcut(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    assert!(
        !cx.update(|cx| kagan.read(cx).right_open()),
        "a thread starts with its own panel closed"
    );
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    cx.run_until_parked();
    assert!(cx.update(|cx| kagan.read(cx).right_open()));
    assert!(shows(cx, window, "needs-you"));
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    cx.run_until_parked();
    assert!(!cx.update(|cx| kagan.read(cx).right_open()));
    assert!(!shows(cx, window, "needs-you"));
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    cx.run_until_parked();
    assert!(cx.update(|cx| kagan.read(cx).right_open()));
    assert!(shows(cx, window, "needs-you"));
}

#[gpui::test]
fn a_question_waits_while_the_person_types(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.simulate_keystrokes(window, "x");
    cx.run_until_parked();

    let option = crate::tests::kagan::yes_option();
    let _asked = cx.update(|cx| Workspace::ask(&id, "Ship the change?".into(), vec![option], cx));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).question_titles(cx)) == ["Ship the change?"]
    });
    let question = pending(cx, &id).remove(0).id.0;
    assert!(shows(cx, window, "needs-held"));
    assert!(!shows(cx, window, &format!("answer-{question}-yes")));

    cx.executor().advance_clock(TYPING_QUIET);
    cx.run_until_parked();
    assert!(!shows(cx, window, "needs-held"));
    assert!(shows(cx, window, &format!("answer-{question}-yes")));
}

#[gpui::test]
fn dock_count_tracks_distinct_threads_after_the_window_closes(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    click(cx, window, &format!("thread-{}", second.0));
    let option = crate::tests::kagan::yes_option();
    let _one = cx.update(|cx| Workspace::ask(&first, "First?".into(), vec![option.clone()], cx));
    let _two = cx.update(|cx| Workspace::ask(&first, "Second?".into(), vec![option.clone()], cx));
    wait_until(cx, |cx| {
        cx.update(|cx| {
            let attention = crate::kagan::attention::global(cx);
            let attention = attention.read(cx);
            attention.questions.len() == 2 && attention.count(cx) == 1
        })
    });
    let show = cx.update(crate::about::show);
    cx.foreground_executor().block_test(show).unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    let _three = cx.update(|cx| Workspace::ask(&second, "Third?".into(), vec![option], cx));
    wait_until(cx, |cx| {
        cx.update(|cx| {
            let attention = crate::kagan::attention::global(cx);
            let attention = attention.read(cx);
            attention.questions.len() == 3 && attention.count(cx) == 2
        })
    });
}

// A permission waiting in another thread's drawer says how long ago it was asked, in the words a
// question's own card says: a person can tell a fresh wait from one that has waited.
#[gpui::test]
fn a_permission_from_another_thread_says_how_long_ago_it_was_asked(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let option = crate::tests::kagan::yes_option();
    let _asked = cx.update(|cx| {
        Workspace::ask_for_person(Some(&id), None, "Run the tests?".into(), vec![option], cx)
    });
    show_panels(cx, window);
    let asked = pending(cx, &id).remove(0).id.0;
    let caption = format!("needs-caption-{asked}");
    wait_until(cx, |cx| shows(cx, window, &caption));
    let said = value_of(cx, window, &caption).expect("the caption's words");
    assert!(
        said.ends_with(" · asked just now"),
        "the caption names the thread and then how long ago the question came: {said}"
    );
}

#[gpui::test]
fn a_drawer_permission_names_the_command_it_asks_for(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let option = crate::tests::kagan::yes_option();
    let detail = ApprovalDetail {
        source: None,
        path: None,
        powers: Vec::new(),
        caution: None,
        command: Some("cargo t -p kg-core".into()),
    };
    let _asked = cx.update(|cx| {
        Workspace::ask_for_person_detail(
            Some(&id),
            None,
            "Run the tests?".into(),
            Some(detail),
            vec![option],
            cx,
        )
    });
    show_panels(cx, window);
    let asked = pending(cx, &id).remove(0).id.0;
    let command = format!("approval-command-{asked}");
    wait_until(cx, |cx| shows(cx, window, &command));
    assert_eq!(
        value_of(cx, window, &command).as_deref(),
        Some("cargo t -p kg-core"),
        "the drawer card names the command, not only the kind"
    );
    assert!(
        !shows(cx, window, &format!("approval-powers-{asked}")),
        "a tool permission never reads the plugin's cannot-do line"
    );
}

#[gpui::test]
fn a_drawer_permission_jumps_to_the_thread_it_came_from(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    let option = crate::tests::kagan::yes_option();
    let _asked = cx.update(|cx| {
        Workspace::ask_for_person(
            Some(&second),
            None,
            "Run the tests?".into(),
            vec![option],
            cx,
        )
    });
    show_panels(cx, window);
    let asked = pending(cx, &second).remove(0).id.0;
    let jump = format!("needs-thread-{asked}");
    wait_until(cx, |cx| shows(cx, window, &jump));
    let title = thread_record(cx, &second).title.clone();
    assert_eq!(
        label(cx, window, &jump),
        title,
        "the caption names the thread that asks"
    );
    for _ in 0..80 {
        if focused_of(cx, window, &jump) == Some(true) {
            break;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert_eq!(
        focused_of(cx, window, &jump),
        Some(true),
        "the jump takes the keyboard on the Tab path"
    );
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        selected_of(cx, window, &format!("thread-{}", second.0)) == Some(true)
    });
    click(cx, window, &format!("thread-{}", first.0));
    wait_until(cx, |cx| {
        selected_of(cx, window, &format!("thread-{}", first.0)) == Some(true)
    });
    click(cx, window, &jump);
    wait_until(cx, |cx| {
        selected_of(cx, window, &format!("thread-{}", second.0)) == Some(true)
    });
    assert_ne!(
        selected_of(cx, window, &format!("thread-{}", first.0)),
        Some(true),
        "the jump leaves the other thread"
    );
}

#[gpui::test]
fn questions_from_every_thread_wait_in_needs_you(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    let option = crate::tests::kagan::yes_option();
    let _one = cx.update(|cx| Workspace::ask(&first, "Ship one?".into(), vec![option.clone()], cx));
    let _two = cx.update(|cx| Workspace::ask(&second, "Ship two?".into(), vec![option], cx));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).question_titles(cx)).len() == 2
    });
    show_panels(cx, window);
    let one = pending(cx, &first).remove(0).id.0;
    let two = pending(cx, &second).remove(0).id.0;
    assert!(shows(cx, window, &format!("answer-{one}-yes")));
    assert!(shows(cx, window, &format!("answer-{two}-yes")));
}

#[gpui::test]
fn changes_lists_the_files_the_shown_thread_changed(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let (thread, _repo) = repo_thread(cx, window, data.path());
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| shows(cx, window, "review"));

    let other = run_shell(cx);
    click(cx, window, &format!("thread-{}", other.0));
    show_panels(cx, window);
    click(cx, window, "changes-header");
    wait_until(cx, |cx| shows(cx, window, "changes-not-git"));
    assert!(!shows(cx, window, "change-notes.txt"));
    click(cx, window, &format!("thread-{}", thread.0));
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
}

#[gpui::test]
fn an_open_diff_follows_the_disk_without_a_click(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    click(cx, window, "change-notes.txt");
    wait_until(cx, |cx| {
        open_lines(cx, &kagan)
            .iter()
            .any(|line| line.contains("two"))
    });

    std::fs::write(repo.join("notes.txt"), "one\ntwo\nthree\n").unwrap();
    cx.executor().advance_clock(POLL);
    cx.run_until_parked();
    wait_until(cx, |cx| {
        open_lines(cx, &kagan)
            .iter()
            .any(|line| line.contains("three"))
    });
}

#[gpui::test]
fn disabling_a_plugin_takes_its_panel_away(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins(cx, true);
    cx.simulate_window_resize(window, size(px(1400.), px(900.)));
    cx.run_until_parked();
    open_surface(cx, &PluginId(PAGE.into()), "page");
    wait_until(cx, |cx| shows(cx, window, "panel-dev.test.page-page-body"));

    let off = cx.update(|cx| {
        Workspace::dispatch(
            Op::Plugin(PluginOp::Disable {
                id: PluginId(PAGE.into()),
            }),
            cx,
        )
    });
    cx.foreground_executor().block_test(off).unwrap();
    wait_until(cx, |cx| !shows(cx, window, "panel-dev.test.page-page-body"));
}

// Full screen stops drawing the center, so the terminal keeps a focus handle with no node in the
// frame. The exit button still gives the window back.
#[gpui::test]
fn full_screen_gives_the_drawer_the_window_and_the_page_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "page-drawer"));
    let column = f32::from(bounds_of(cx, window, "right-sidebar").size.width);

    click(cx, window, "right-full");
    assert!(!shows(cx, window, "center"), "full screen hides the page");
    assert!(
        f32::from(bounds_of(cx, window, "right-sidebar").size.width) > column,
        "full screen gives the drawer the window"
    );
    assert_eq!(selected_of(cx, window, "right-full"), Some(true));

    click(cx, window, "right-full");
    assert!(shows(cx, window, "center"), "Exit gives the page back");
    assert!(
        (f32::from(bounds_of(cx, window, "right-sidebar").size.width) - column).abs() < 0.5,
        "Exit gives the drawer its column back"
    );
}

// Full screen draws no columns group, so a saved sidebar width it cannot apply yet must not
// schedule another restore on every frame.
#[gpui::test]
fn full_screen_does_not_keep_requesting_a_sidebar_restore(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "right-full"));
    click(cx, window, "right-full");
    wait_until(cx, |cx| !shows(cx, window, "center"));
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.squeeze_left_for_test(px(200.), window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| kagan.update(cx, |kagan, _| kagan.set_saved_left_for_test(px(300.))));
    let (sizes, saved) = cx.read(|cx| kagan.read(cx).left_probe_for_test(cx));
    assert_eq!(sizes.first(), Some(&200.), "squeezed column: {sizes:?}");
    assert_eq!(saved, 300., "saved width");
    for _ in 0..3 {
        frames_requested_by_a_draw(cx, window);
        cx.run_until_parked();
    }
    let (sizes, _) = cx.read(|cx| kagan.read(cx).left_probe_for_test(cx));
    assert_eq!(
        sizes.first(),
        Some(&200.),
        "full screen resized an unmounted column: {sizes:?}"
    );
    click(cx, window, "right-full");
    wait_until(cx, |cx| shows(cx, window, "center"));
    for _ in 0..3 {
        frames_requested_by_a_draw(cx, window);
        cx.run_until_parked();
    }
    let (sizes, _) = cx.read(|cx| kagan.read(cx).left_probe_for_test(cx));
    assert!(
        (sizes.first().copied().unwrap_or_default() - 300.).abs() < 1.,
        "the mounted sidebar did not restore its saved width: {sizes:?}"
    );
}

// Full screen is drawn at rest and the keyboard reaches it and presses it.
#[gpui::test]
fn the_full_screen_control_is_drawn_at_rest_and_answers_the_keyboard(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    assert!(
        shows(cx, window, "right-full"),
        "the control is drawn without the pointer"
    );
    focus_right_sidebar(cx, window);
    focus_full_screen(cx, window);
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(!shows(cx, window, "center"), "Enter did not turn it on");
}

// Full screen ends with the drawer it filled: a drawer closed and opened again shows the page.
#[gpui::test]
fn closing_the_drawer_in_full_screen_gives_the_page_back(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    click(cx, window, "right-full");
    assert!(!shows(cx, window, "center"));

    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    wait_until(cx, |cx| !shows(cx, window, "right-sidebar"));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "center"));
    assert_eq!(selected_of(cx, window, "right-full"), Some(false));
}

// With the keyboard on Full screen, the frame drawn around the control changes.
#[gpui::test]
fn the_full_screen_control_draws_a_ring_when_the_keyboard_is_on_it(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "right-full"));
    focus_right_sidebar(cx, window);
    let resting = painted_around(cx, window, "right-full");
    focus_full_screen(cx, window);
    assert!(
        resting != painted_around(cx, window, "right-full"),
        "the keyboard is on Full screen and its frame does not change"
    );
}

fn focus_right_sidebar(cx: &mut TestAppContext, window: gpui::AnyWindowHandle) {
    for _ in 0..6 {
        if focused_of(cx, window, "right-sidebar") == Some(true) {
            break;
        }
        cx.simulate_keystrokes(window, "f6");
        cx.run_until_parked();
    }
    assert_eq!(
        focused_of(cx, window, "right-sidebar"),
        Some(true),
        "F6 never reached the drawer"
    );
}

fn focus_full_screen(cx: &mut TestAppContext, window: gpui::AnyWindowHandle) {
    for _ in 0..8 {
        if focused_of(cx, window, "right-full") == Some(true) {
            break;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert_eq!(
        focused_of(cx, window, "right-full"),
        Some(true),
        "Tab never reached Full screen"
    );
}

// The quads that touch the named element and the 4 points around it, as the frame paints them.
fn painted_around(
    cx: &mut TestAppContext,
    window: gpui::AnyWindowHandle,
    name: &str,
) -> Vec<(f32, f32, f32, f32, gpui::Hsla)> {
    cx.update_window(window, |_, window, _| {
        let outer = crate::ui_registry::find(window, &gpui::ElementId::Name(name.into()))
            .expect("an element to frame")
            .bounds;
        let scale = window.scale_factor();
        let grow = 4. * scale;
        let left = f32::from(outer.origin.x) * scale - grow;
        let top = f32::from(outer.origin.y) * scale - grow;
        let right = left + f32::from(outer.size.width) * scale + 2. * grow;
        let bottom = top + f32::from(outer.size.height) * scale + 2. * grow;
        window
            .painted_quads()
            .into_iter()
            .filter_map(|quad| {
                let (x, y) = (quad.bounds.origin.x.as_f32(), quad.bounds.origin.y.as_f32());
                let (w, h) = (
                    quad.bounds.size.width.as_f32(),
                    quad.bounds.size.height.as_f32(),
                );
                let touches = x < right && x + w > left && y < bottom && y + h > top;
                touches.then_some((x, y, w, h, quad.border_color))
            })
            .collect()
    })
    .unwrap()
}

// macOS draws its window buttons over the window's top-left, so in Full screen the drawer's first
// tab starts past them.
#[cfg(target_os = "macos")]
#[gpui::test]
fn full_screen_tab_row_starts_clear_of_the_traffic_lights(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    click(cx, window, "right-full");
    wait_until(cx, |cx| !shows(cx, window, "center"));
    let first = f32::from(bounds_of(cx, window, "changes-header").origin.x);
    assert!(
        first >= crate::design::fixed::TRAFFIC_LIGHT_INSET,
        "the first tab starts at {first}, under the window's buttons"
    );
}

#[gpui::test]
fn the_right_sidebar_keeps_its_width_when_collapsed(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    cx.run_until_parked();
    // The question opened the panels over the center; the toggle turns that into the column.
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    cx.run_until_parked();
    assert!(cx.update(|cx| kagan.read(cx).right_open()));
    let dragged = cx.update(|cx| kagan.read(cx).right_width_now(cx));
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    cx.run_until_parked();
    assert!(!cx.update(|cx| kagan.read(cx).right_open()));
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    cx.run_until_parked();
    let reopened = cx.update(|cx| kagan.read(cx).right_width_now(cx));
    assert!(
        (reopened - dragged).abs() < 1.,
        "dragged {dragged}, reopened {reopened}"
    );
}

#[gpui::test]
fn a_failed_preference_read_is_not_an_unset_value(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    let unset = cx.update(|cx| crate::kagan::layout_read::<u8>("terminal-font-size", cx));
    assert_eq!(cx.foreground_executor().block_test(unset), Ok(None));
    set_preference(cx, "main.left-width", serde_json::json!(320.0));
    let wrong_shape = cx.update(|cx| crate::kagan::layout_read::<String>("main.left-width", cx));
    assert!(cx.foreground_executor().block_test(wrong_shape).is_err());
    let unknown = cx.update(|cx| crate::kagan::layout_read::<bool>("no-such-preference", cx));
    assert!(cx.foreground_executor().block_test(unknown).is_err());
}

#[gpui::test]
fn a_question_on_a_hidden_thread_waits_in_needs_you(cx: &mut TestAppContext) {
    let (kagan, _window, _data) = open(cx);
    let id = run_hidden_shell(cx);
    let option = crate::tests::kagan::yes_option();
    let _asked = cx.update(|cx| Workspace::ask(&id, "Hidden ask?".into(), vec![option], cx));
    wait_until(cx, |cx| {
        cx.update(|cx| {
            let attention = crate::kagan::attention::global(cx);
            let attention = attention.read(cx);
            kagan.read(cx).question_titles(cx) == ["Hidden ask?"] && attention.count(cx) == 0
        })
    });
}

#[gpui::test]
fn a_question_already_on_screen_stays_up_while_the_person_types(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    let option = || InteractionOption {
        id: "yes".into(),
        label: "Yes".into(),
        description: None,
        role: None,
    };
    let _first = cx.update(|cx| Workspace::ask(&id, "Ship one?".into(), vec![option()], cx));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).question_titles(cx)) == ["Ship one?"]
    });
    let first = pending(cx, &id).remove(0).id.0;
    assert!(shows(cx, window, &format!("answer-{first}-yes")));

    cx.simulate_keystrokes(window, "x");
    cx.run_until_parked();
    let _second = cx.update(|cx| Workspace::ask(&id, "Ship two?".into(), vec![option()], cx));
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).question_titles(cx)).len() == 2
    });
    let second = pending(cx, &id)
        .into_iter()
        .find(|asked| asked.title == "Ship two?")
        .expect("second question")
        .id
        .0;
    assert!(shows(cx, window, &format!("answer-{first}-yes")));
    assert!(!shows(cx, window, &format!("answer-{second}-yes")));
    assert!(shows(cx, window, "needs-held"));

    cx.executor().advance_clock(TYPING_QUIET);
    cx.run_until_parked();
    assert!(shows(cx, window, &format!("answer-{second}-yes")));
}

#[gpui::test]
fn a_plugin_panel_is_told_the_shown_thread_and_project(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_with_plugins(cx, true);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.run_until_parked();
    let shown = cx.update(|cx| {
        HostUi::global(cx).and_then(|host| host.read(cx).window_thread(window.window_id()))
    });
    assert_eq!(shown, Some((Some(id), Some(ProjectId("prj_kagan".into())))));
}

#[gpui::test]
fn tab_reaches_a_changed_file_and_enter_or_space_opens_it(cx: &mut TestAppContext) {
    let (kagan, window, data) = open(cx);
    let (_thread, repo) = repo_thread(cx, window, data.path());
    show_panels(cx, window);
    wait_until(cx, |cx| shows(cx, window, "change-notes.txt"));
    let row = cx
        .update(|cx| kagan.read(cx).change_focus("notes.txt"))
        .expect("a focus handle for the row");

    cx.simulate_keystrokes(window, &chord("FocusSidebar"));
    cx.run_until_parked();
    for _ in 0..60 {
        if cx
            .update_window(window, |_, window, _| row.is_focused(window))
            .unwrap()
        {
            break;
        }
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
    }
    assert!(
        cx.update_window(window, |_, window, _| row.is_focused(window))
            .unwrap(),
        "Tab did not reach the row"
    );

    std::fs::write(repo.join("notes.txt"), "one\ntwo\nthree\n").unwrap();
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert!(
        open_lines(cx, &kagan)
            .iter()
            .any(|line| line.contains("three")),
        "Enter did not open the file"
    );

    std::fs::write(repo.join("notes.txt"), "one\ntwo\nthree\nfour\n").unwrap();
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.focus(&row, cx))
        .unwrap();
    cx.simulate_keystrokes(window, "space");
    cx.run_until_parked();
    assert!(
        open_lines(cx, &kagan)
            .iter()
            .any(|line| line.contains("four")),
        "Space did not open the file"
    );
}

#[gpui::test]
fn a_question_answered_elsewhere_leaves_needs_you(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    let option = |id: &str| InteractionOption {
        id: id.into(),
        label: id.into(),
        description: None,
        role: None,
    };
    let _asked = cx.update(|cx| {
        Workspace::ask(
            &id,
            "Ship it?".into(),
            vec![option("yes"), option("no")],
            cx,
        )
    });
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).question_titles(cx)) == ["Ship it?"]
    });
    let question = pending(cx, &id).remove(0).id;
    assert!(shows(cx, window, &format!("answer-{}-yes", question.0)));

    let answered = cx.update(|cx| Workspace::answer(&id, question.clone(), "no".into(), cx));
    cx.foreground_executor().block_test(answered).unwrap();
    wait_until(cx, |cx| {
        cx.update(|cx| kagan.read(cx).question_titles(cx))
            .is_empty()
    });
    assert!(!shows(cx, window, &format!("answer-{}-yes", question.0)));
}
