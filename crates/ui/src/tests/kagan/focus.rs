//! The focus model: where the keyboard starts, how it moves, and what it can reach.

use gpui_kit::{AppContext as _, Entity, Role, TestAppContext};
use kg_core::Workspace;
use kg_domain::ThreadId;

use crate::kagan::Kagan;
use crate::tests::kagan::{
    chord, click, focused_name, focused_of, label, open, open_empty, role_of, run_shell,
    set_preference, setup, shown, shows, start_plugin, thread_record, value_of, visible_of,
    wait_for_mark, wait_until,
};

fn open_with_a_thread(cx: &mut TestAppContext) -> (Entity<Kagan>, ThreadId) {
    setup(cx);
    let id = run_shell(cx);
    let kagan = cx.update(|cx| crate::kagan::open(cx).unwrap());
    cx.run_until_parked();
    (kagan, id)
}

#[gpui_kit::test]
fn the_window_opens_on_the_shown_thread_row(cx: &mut TestAppContext) {
    let (_kagan, id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    assert_eq!(
        focused_of(cx, window, &format!("thread-{}", id.0)),
        Some(true)
    );
}

#[gpui_kit::test]
fn a_hidden_sidebar_starts_on_the_page(cx: &mut TestAppContext) {
    setup(cx);
    run_shell(cx);
    set_preference(cx, "main.left-sidebar", serde_json::json!(false));
    let _kagan = cx.update(|cx| crate::kagan::open(cx).unwrap());
    cx.run_until_parked();
    let window = cx.update(|cx| cx.windows()[0]);
    // The layout loads off the first frame, so paint the frame that shows where it put the keyboard.
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    assert_eq!(focused_name(cx, window).as_deref(), Some("terminal"));
}

#[gpui_kit::test]
fn hiding_the_sidebar_leaves_the_keyboard_on_the_page(cx: &mut TestAppContext) {
    let (_kagan, id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    assert_eq!(
        focused_of(cx, window, &format!("thread-{}", id.0)),
        Some(true)
    );
    set_preference(cx, "main.left-sidebar", serde_json::json!(false));
    cx.run_until_parked();
    assert_eq!(focused_name(cx, window).as_deref(), Some("terminal"));
}

#[gpui_kit::test]
fn the_terminal_names_itself(cx: &mut TestAppContext) {
    let (_kagan, _id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    assert_eq!(role_of(cx, window, "terminal"), Some(Role::Terminal));
    assert_eq!(label(cx, window, "terminal"), "Terminal");
}

#[gpui_kit::test]
fn a_window_with_no_thread_starts_on_the_list(cx: &mut TestAppContext) {
    let (_kagan, _window, _data) = open(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    assert_eq!(focused_name(cx, window).as_deref(), Some("sidebar-pane"));
}

#[gpui_kit::test]
fn a_focused_row_shows_its_actions(cx: &mut TestAppContext) {
    let (_kagan, id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    let row = format!("thread-{}", id.0);
    assert_eq!(focused_of(cx, window, &row), Some(true));
    assert_eq!(
        visible_of(cx, window, &format!("thread-actions-{}", id.0)),
        Some(true)
    );
}

#[gpui_kit::test]
fn tab_never_leaves_nothing_focused(cx: &mut TestAppContext) {
    let (_kagan, _id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    for press in 1..=40 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        assert!(
            focused_name(cx, window).is_some(),
            "Tab press {press} left nothing focused"
        );
    }
}

#[gpui_kit::test]
fn f6_reaches_the_archived_search_from_the_sidebar(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, crate::kagan::ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, &format!("thread-{}", id.0)));
    assert_eq!(focused_of(cx, window, "archived-search"), Some(true));

    cx.dispatch_action(window, crate::kagan::FocusSidebar);
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "archived-search"), Some(false));
    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "archived-search"), Some(true));
}

#[gpui_kit::test]
fn f6_reaches_the_skills_search_from_the_sidebar(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| kagan.show_skills(window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    cx.dispatch_action(window, crate::kagan::FocusSidebar);
    cx.run_until_parked();

    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "skills-search"), Some(true));
}

#[gpui_kit::test]
fn f6_reaches_the_project_page_close_from_the_sidebar(cx: &mut TestAppContext) {
    use kg_core::Workspace;
    use kg_domain::{Op, SettingsOp};

    let (_kagan, window, _data) = open(cx);
    cx.update(|cx| {
        Workspace::dispatch(
            Op::Settings(SettingsOp::Project {
                id: kg_domain::ProjectId("prj_kagan".into()),
            }),
            cx,
        )
    })
    .detach();
    cx.run_until_parked();
    cx.dispatch_action(window, crate::kagan::FocusSidebar);
    cx.run_until_parked();

    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "project-settings-close"), Some(true));
}

#[gpui_kit::test]
fn tab_on_the_new_thread_form_never_leaves_nothing_focused(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    for press in 1..=8 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        assert!(
            focused_name(cx, window).is_some(),
            "Tab press {press} on the new-thread form left nothing focused"
        );
    }
}

#[gpui_kit::test]
fn f6_walks_the_sections_and_shift_f6_walks_back(cx: &mut TestAppContext) {
    let (_kagan, id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    let row = format!("thread-{}", id.0);

    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    // A terminal owns Tab, so the center step is its page header; the terminal is next on Tab.
    assert_eq!(focused_of(cx, window, "stop"), Some(true));

    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "details-header"), Some(true));

    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, &row), Some(true));

    cx.simulate_keystrokes(window, "shift-f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "details-header"), Some(true));
}

#[gpui_kit::test]
fn settings_takes_the_keyboard_and_keeps_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &crate::tests::kagan::chord("OpenSettings"));
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "settings-sections"), Some(true));

    for press in 1..=24 {
        cx.simulate_keystrokes(window, "tab");
        cx.run_until_parked();
        assert!(
            cx.update_window(window, |_, window, cx| {
                crate::kagan::screen_read::settings_focused(kagan.read(cx), window, cx)
            })
            .unwrap(),
            "Tab press {press} left Settings"
        );
    }
}

#[gpui_kit::test]
fn the_keyboard_section_opens_with_the_arrows_and_enter(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &crate::tests::kagan::chord("OpenSettings"));
    cx.run_until_parked();
    for _ in 0..2 {
        cx.simulate_keystrokes(window, "down");
        cx.run_until_parked();
    }
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| crate::kagan::screen_read::settings_section(kagan.read(cx))),
        "keyboard"
    );
}

#[gpui_kit::test]
fn the_new_thread_form_starts_on_the_title(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "start-title"), Some(true));
    assert_eq!(role_of(cx, window, "start-title"), Some(Role::TextInput));
    assert_eq!(label(cx, window, "start-title"), "Thread title");
}

#[gpui_kit::test]
fn escape_leaves_the_new_thread_screen_on_the_thread_it_covered(cx: &mut TestAppContext) {
    let (_kagan, id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    let row = format!("thread-{}", id.0);

    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();

    assert_eq!(focused_of(cx, window, &row), Some(true));
    assert_eq!(focused_of(cx, window, "terminal"), Some(false));
}

#[gpui_kit::test]
fn a_key_with_nothing_to_do_says_why(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);

    cx.simulate_keystrokes(window, &chord("NextThreadNeedingYou"));
    cx.run_until_parked();
    assert_eq!(label(cx, window, "toast-message"), "No thread needs you.");

    cx.simulate_keystrokes(window, &chord("ArchiveThread"));
    cx.run_until_parked();
    assert_eq!(label(cx, window, "toast-message"), "Open a thread first.");

    cx.simulate_keystrokes(window, &chord("NextThread"));
    cx.run_until_parked();
    assert_eq!(
        label(cx, window, "toast-message"),
        "There is no thread to open."
    );
}

#[gpui_kit::test]
fn the_attention_key_on_the_thread_that_needs_you_says_so(cx: &mut TestAppContext) {
    use kg_core::Workspace;
    use kg_domain::{InteractionOption, Op, ThreadOp};

    let (kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    let other = run_shell(cx);
    let mark = format!("thread-mark-{}", id.0);
    wait_until(cx, |cx| {
        shows(cx, window, &format!("thread-{}", id.0))
            && shows(cx, window, &format!("thread-{}", other.0))
    });
    let _asking = cx.update(|cx| {
        Workspace::dispatch(
            Op::Thread(ThreadOp::Ask {
                id: id.clone(),
                title: "Keep going?".into(),
                options: vec![
                    InteractionOption {
                        id: "yes".into(),
                        label: "Yes".into(),
                        description: None,
                        role: None,
                    },
                    InteractionOption {
                        id: "no".into(),
                        label: "No".into(),
                        description: None,
                        role: None,
                    },
                ],
                describe: Vec::new(),
                other: false,
                fields: None,
            }),
            cx,
        )
    });
    wait_for_mark(cx, window, &mark, "needs you");
    click(cx, window, &format!("thread-{}", id.0));
    assert_eq!(label(cx, window, &mark), "needs you");

    // The shown thread is in the attention pair's cycle, so the key lands on it again rather
    // than claiming nothing needs you.
    cx.simulate_keystrokes(window, &chord("NextThreadNeedingYou"));
    cx.run_until_parked();
    assert_eq!(shown(cx, &kagan), Some(id.clone()));
    assert_ne!(label(cx, window, "toast-message"), "No thread needs you.");
}

#[gpui_kit::test]
fn f6_on_the_empty_window_never_leaves_nothing_focused(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    for press in 1..=4 {
        cx.simulate_keystrokes(window, "f6");
        cx.run_until_parked();
        assert!(
            focused_name(cx, window).is_some(),
            "F6 press {press} left nothing focused"
        );
    }
}

#[gpui_kit::test]
fn f6_walks_the_list_the_page_and_the_drawer(cx: &mut TestAppContext) {
    let (_kagan, _id) = open_with_a_thread(cx);
    let window = cx.update(|cx| cx.windows()[0]);
    let _asked =
        cx.update(|cx| Workspace::ask_for_person(None, None, "Waiting?".into(), vec![], cx));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("ToggleRightSidebar"));
    cx.run_until_parked();
    let mut seen_page = false;
    for _ in 0..4 {
        cx.simulate_keystrokes(window, "f6");
        cx.run_until_parked();
        if focused_of(cx, window, "stop") == Some(true) {
            seen_page = true;
        }
        if focused_of(cx, window, "needs-you-header") == Some(true) {
            assert!(seen_page, "F6 reached the drawer by way of the page");
            cx.simulate_keystrokes(window, "shift-f6");
            cx.run_until_parked();
            assert!(
                focused_name(cx, window).is_some(),
                "Shift+F6 left nothing focused"
            );
            return;
        }
    }
    panic!("F6 never reached the drawer's header");
}

#[gpui_kit::test]
fn f6_on_the_new_thread_screen_never_leaves_nothing_focused(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    for press in 1..=4 {
        cx.simulate_keystrokes(window, "f6");
        cx.run_until_parked();
        assert!(
            focused_name(cx, window).is_some(),
            "F6 press {press} left nothing focused"
        );
    }
}

#[gpui_kit::test]
fn f6_returns_to_the_new_thread_screen_on_its_title(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();

    cx.simulate_keystrokes(window, "shift-f6");
    cx.run_until_parked();
    let left = focused_name(cx, window);
    assert!(
        left.is_some() && left.as_deref() != Some("start-title"),
        "Shift+F6 left the form's Title: {left:?}"
    );

    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "start-title"), Some(true));
}

// The plugin ask hides the Title field, so F6 must land on the ask's own field rather than a
// control the screen does not draw.
#[gpui_kit::test]
fn f6_on_the_plugin_ask_lands_on_its_own_field(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    start_plugin(cx);
    wait_until(cx, |cx| shows(cx, window, "plugin-ask"));
    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    assert_eq!(focused_of(cx, window, "plugin-ask"), Some(true));
    assert!(
        focused_name(cx, window).is_some(),
        "F6 left the ask without a control"
    );
}

#[gpui_kit::test]
fn escape_after_f6_on_the_empty_window_leaves_a_named_control(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    cx.simulate_keystrokes(window, "f6");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("NewThread"));
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "escape");
    cx.run_until_parked();
    assert!(
        focused_name(cx, window).is_some(),
        "Escape returned the keyboard to no control"
    );
}

// U1: with nothing in the work column the only thing to act on is the door back to the list, so
// hiding the list hands the keyboard to it, once and on the same handle every frame.
#[gpui_kit::test]
fn hiding_the_list_with_no_thread_lands_on_the_show_list_door(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open_empty(cx);
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, "left-sidebar-toggle"),
        Some(true),
        "hiding the list left the keyboard on no control"
    );
    assert_eq!(
        value_of(cx, window, "left-sidebar-toggle").as_deref(),
        Some("hidden")
    );
    let first = cx
        .update_window(window, |_, window, cx| window.focused(cx))
        .unwrap();
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    cx.run_until_parked();
    let second = cx
        .update_window(window, |_, window, cx| window.focused(cx))
        .unwrap();
    assert!(
        first.is_some() && first == second,
        "the door's focus handle changed between frames"
    );

    cx.simulate_keystrokes(window, "tab");
    cx.run_until_parked();
    let next = focused_name(cx, window);
    assert!(
        next.is_some() && next.as_deref() != Some("Show list"),
        "Tab from the door reached no other named control: {next:?}"
    );
}

#[gpui_kit::test]
fn hiding_the_list_on_a_page_lands_on_that_pages_close(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    cx.dispatch_action(window, crate::kagan::ArchiveThread);
    wait_until(cx, |cx| thread_record(cx, &id).archived_at.is_some());
    click(cx, window, "archived");
    wait_until(cx, |cx| shows(cx, window, "archived-title"));

    cx.dispatch_action(window, crate::kagan::FocusSidebar);
    cx.run_until_parked();
    cx.simulate_keystrokes(window, &chord("ToggleSidebar"));
    cx.run_until_parked();
    assert!(!shows(cx, window, "sidebar-pane"), "the list stayed drawn");
    assert_eq!(
        focused_of(cx, window, "archived-close"),
        Some(true),
        "hiding the list on a page left the keyboard on the pane"
    );
}
