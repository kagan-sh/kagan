//! The built-in Browser tab belongs to the thread that drives it, and its page leaves the screen
//! in the same step that takes its tab or panel away.

use gpui::{AnyWindowHandle, AppContext as _, Bounds, Entity, Pixels, TestAppContext};

use crate::kagan::Kagan;
use crate::tests::kagan::{
    chord, click, label, open, open_panel_menu, present, run_shell, show_panels, shows, wait_until,
    with_sh,
};

fn driven_browser(cx: &mut TestAppContext, window: AnyWindowHandle, kagan: &Entity<Kagan>) {
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(id.clone(), "http://localhost:1/");
        });
    });
    open_panel_menu(cx, window);
    click(cx, window, "right-add-browser");
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
}

fn held_browser(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    kagan: &Entity<Kagan>,
) -> kg_domain::ThreadId {
    let driver = run_shell(cx);
    let here = run_shell(cx);
    click(cx, window, &format!("thread-{}", here.0));
    show_panels(cx, window);
    cx.update(|cx| {
        kagan.update(cx, |kagan, _| {
            kagan.drive_browser_for_test(driver.clone(), "http://localhost:1/");
        });
    });
    open_panel_menu(cx, window);
    click(cx, window, "right-add-browser");
    driver
}

#[gpui::test]
fn another_threads_browser_does_not_block_or_replace_this_one(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let driver = held_browser(cx, window, &kagan);
    assert!(!shows(cx, window, "browser-take-back"));
    assert!(!shows(cx, window, "browser-held"));
    assert!(shows(cx, window, "browser-hint"));
    assert!(
        kagan
            .read_with(cx, |kagan, _| kagan.browser_driver_for_test())
            .is_none()
    );
    let driven_thread = kagan.read_with(cx, |kagan, _| {
        kagan.browser_driver_for_thread_for_test(&driver)
    });
    assert_eq!(driven_thread, Some(driver));
}

#[gpui::test]
fn another_threads_browser_never_shows_the_held_page(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let _driver = held_browser(cx, window, &kagan);
    assert!(!present(cx, window, "browser-held"));
}

#[gpui::test]
fn taking_the_right_panel_away_hides_the_page_in_that_step(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    assert!(kagan.read_with(cx, |kagan, _| kagan.browser_shown_for_test()));
    let shown = cx.update(|cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.close_right_panel_for_test(cx);
            kagan.browser_shown_for_test()
        })
    });
    assert!(!shown);
}

#[gpui::test]
fn leaving_the_browser_tab_hides_the_page_in_that_step(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    let shown = cx.update(|cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.select_changes_tab_for_test(cx);
            kagan.browser_shown_for_test()
        })
    });
    assert!(!shown);
}

fn bounds_of(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> Bounds<Pixels> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &gpui::ElementId::Name(name.to_owned().into()))
            .map(|element| element.bounds)
    })
    .unwrap()
    .unwrap_or_else(|| panic!("{name} is not in the frame"))
}

fn left_edge(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> f32 {
    f32::from(bounds_of(cx, window, name).origin.x)
}

// The divider's band reaches 4 px into the panel it edges (kg-kit::base keeps that private, so
// the number is repeated here on purpose). The page's box must start past it.
#[gpui::test]
fn the_page_starts_clear_of_the_divider_band(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    let panel = left_edge(cx, window, "right-sidebar");
    let page = left_edge(cx, window, "browser-page");
    assert!(
        page - panel >= 4.,
        "the page starts {} px into the panel",
        page - panel
    );
}

#[gpui::test]
fn the_stop_button_stays_inside_the_narrowest_panel(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    let panel = bounds_of(cx, window, "right-sidebar");
    let stop = bounds_of(cx, window, "browser-take-back");
    let panel_right = f32::from(panel.origin.x + panel.size.width);
    let stop_right = f32::from(stop.origin.x + stop.size.width);
    assert!(
        stop_right <= panel_right,
        "the page button ends {} px past the panel edge",
        stop_right - panel_right
    );
}

#[gpui::test]
fn opening_settings_hides_the_page_in_that_step(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    assert!(kagan.read_with(cx, |kagan, _| kagan.browser_shown_for_test()));
    let shown = cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.open_settings_for_test(window, cx);
            kagan.browser_shown_for_test()
        })
    });
    assert!(!shown.unwrap());
}

#[gpui::test]
fn switching_threads_hides_the_page_in_that_step(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    assert!(kagan.read_with(cx, |kagan, _| kagan.browser_shown_for_test()));
    // Calls leave_thread directly on purpose: a thread click renders a frame, which would hide the
    // page anyway and mask a missing hide in this step.
    let shown = cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.leave_browser_thread_for_test(window, cx);
            kagan.browser_shown_for_test()
        })
    });
    assert!(!shown.unwrap());
}

#[gpui::test]
fn dismissing_the_right_overlay_hides_the_page_in_that_step(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.close_right_sidebar_for_test(window, cx);
        });
        kagan.update(cx, |kagan, cx| {
            kagan.open_right_overlay_for_test(window, cx);
        });
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    assert!(kagan.read_with(cx, |kagan, _| kagan.browser_shown_for_test()));
    let shown = cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.dismiss_right_overlay_for_test(window, cx);
            kagan.browser_shown_for_test()
        })
    });
    assert!(!shown.unwrap());
}

#[gpui::test]
fn opening_the_command_list_hides_the_browser_page_and_restores_it(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    assert!(kagan.read_with(cx, |kagan, _| kagan.browser_shown_for_test()));

    cx.simulate_keystrokes(window, &chord("SearchThreads"));
    wait_until(cx, |cx| shows(cx, window, "command-list"));
    draw(cx, window);
    assert!(
        !kagan.read_with(cx, |kagan, _| kagan.browser_shown_for_test()),
        "the browser page paints over the command list"
    );

    cx.simulate_keystrokes(window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "command-list"));
    draw(cx, window);
    assert!(
        kagan.read_with(cx, |kagan, _| kagan.browser_shown_for_test()),
        "the browser page was not restored"
    );
}

#[gpui::test]
fn a_confirmation_dialog_hides_the_browser_page_and_restores_it(cx: &mut TestAppContext) {
    use kg_kit::component::WindowExt as _;

    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    cx.update_window(window, |_, window, cx| {
        window.open_alert_dialog(cx, |dialog, _, _| {
            dialog
                .title("Archive thread?")
                .description("A dialog over the window.")
        });
    })
    .unwrap();
    cx.run_until_parked();
    paint(cx, window);
    assert!(
        !kagan.read_with(cx, |kagan, _| kagan.browser_shown_for_test()),
        "the browser page paints over the confirmation dialog"
    );

    cx.update_window(window, |_, window, cx| window.close_dialog(cx))
        .unwrap();
    cx.run_until_parked();
    paint(cx, window);
    assert!(
        kagan.read_with(cx, |kagan, _| kagan.browser_shown_for_test()),
        "the browser page was not restored"
    );
}

#[gpui::test]
fn closing_this_threads_browser_tab_leaves_another_threads_drive_running(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let driver = held_browser(cx, window, &kagan);
    click(cx, window, "right-tab-close-browser");
    assert_eq!(
        kagan.read_with(cx, |kagan, _| {
            kagan.browser_driver_for_thread_for_test(&driver)
        }),
        Some(driver.clone())
    );
    assert!(kagan.read_with(cx, |kagan, _| {
        kagan.browser_has_session_for_test(&driver)
    }));
}

#[gpui::test]
fn a_link_in_a_held_tab_stays_in_this_threads_session(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    let driver = held_browser(cx, window, &kagan);
    let before = kagan.read_with(cx, |kagan, _| {
        kagan.browser_tabs_for_thread_for_test(&driver)
    });
    let opens = Kagan::browser_tab_opens_for_test();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.open_link("https://example.com/x", true, window, cx);
        });
    })
    .unwrap();
    assert_eq!(Kagan::browser_tab_opens_for_test(), opens + 1);
    assert_eq!(
        kagan.read_with(cx, |kagan, _| kagan
            .browser_tabs_for_thread_for_test(&driver)),
        before
    );
    assert_eq!(
        kagan.read_with(cx, |kagan, _| {
            kagan.browser_driver_for_thread_for_test(&driver)
        }),
        Some(driver)
    );
}

#[gpui::test]
fn the_driven_browser_keeps_the_tab_strip_visible(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    assert!(shows(cx, window, "browser-tabs"));
    assert!(shows(cx, window, "browser-tab-add"));
    assert!(shows(cx, window, "browser-take-back"));
}

// The driven row exists to name the page and its thread, so neither may be squeezed out of it.
#[gpui::test]
fn the_driven_row_keeps_the_thread_and_gives_the_url_its_own_line(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    let thread = bounds_of(cx, window, "browser-driven-thread");
    let url = bounds_of(cx, window, "browser-driven-url");
    assert!(
        f32::from(thread.size.width) > 40.,
        "the thread's name has room: {}",
        f32::from(thread.size.width)
    );
    assert!(
        f32::from(url.size.width) > 40.,
        "the URL has room: {}",
        f32::from(url.size.width)
    );
    assert!(
        url.origin.y >= thread.origin.y + thread.size.height - gpui::px(1.),
        "the URL is on its own line: {url:?} under {thread:?}"
    );
}

// One action ends the program, the other only takes the page back: they never share a name.
#[gpui::test]
fn the_driven_page_and_the_thread_menu_do_not_name_one_action_twice(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    assert!(shows(cx, window, "browser-take-back"));
    assert_eq!(label(cx, window, "browser-take-back"), "Take back page");
    click(cx, window, "thread-actions-trigger");
    wait_until(cx, |cx| shows(cx, window, "thread-stop"));
    assert_eq!(label(cx, window, "thread-stop"), "Stop");
    assert_ne!(
        label(cx, window, "thread-stop"),
        label(cx, window, "browser-take-back")
    );
}

// The built-in Browser fills the column edge to edge, like a plugin page: no scroll gutter.
#[gpui::test]
fn the_browser_fills_the_drawer_edge_to_edge(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    driven_browser(cx, window, &kagan);
    let side = bounds_of(cx, window, "right-sidebar-body");
    let page = bounds_of(cx, window, "browser");
    assert_eq!(
        page.origin.x, side.origin.x,
        "the page starts at the drawer's edge"
    );
    assert_eq!(
        page.size.width, side.size.width,
        "the page is the drawer's width"
    );
    assert_eq!(
        page.origin.y + page.size.height,
        side.origin.y + side.size.height,
        "the page ends at the drawer's bottom"
    );
}

fn tabs_for(
    cx: &mut TestAppContext,
    kagan: &Entity<Kagan>,
    thread: &kg_domain::ThreadId,
) -> Vec<(u32, bool, String)> {
    kagan.read_with(cx, |kagan, _| {
        kagan.browser_tabs_for_thread_for_test(thread)
    })
}

fn assert_first_keeps_alpha(
    cx: &mut TestAppContext,
    kagan: &Entity<Kagan>,
    first: &kg_domain::ThreadId,
) {
    let first_tabs = tabs_for(cx, kagan, first);
    assert_eq!(first_tabs.len(), 2);
    assert!(
        first_tabs
            .iter()
            .any(|(_, _, title)| title == "alpha.example")
    );
}

#[gpui::test]
fn switching_threads_keeps_each_threads_tabs_without_rendering_held(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
    with_sh(cx);
    let first = run_shell(cx);
    let second = run_shell(cx);
    click(cx, window, &format!("thread-{}", first.0));
    show_panels(cx, window);
    open_panel_menu(cx, window);
    click(cx, window, "right-add-browser");
    click(cx, window, "browser-tab-add");
    cx.simulate_input(window, "alpha.example");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    let first_tabs = tabs_for(cx, &kagan, &first);
    assert_eq!(first_tabs.len(), 2);
    assert!(
        first_tabs
            .iter()
            .any(|(_, active, title)| { *active && title == "alpha.example" })
    );

    click(cx, window, &format!("thread-{}", second.0));
    cx.run_until_parked();
    show_panels(cx, window);
    open_panel_menu(cx, window);
    click(cx, window, "right-add-browser");
    assert_eq!(tabs_for(cx, &kagan, &second).len(), 1);
    cx.simulate_input(window, "beta.example");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    let second_tabs = tabs_for(cx, &kagan, &second);
    assert_eq!(second_tabs.len(), 1);
    assert!(second_tabs[0].1);
    assert_eq!(second_tabs[0].2, "beta.example");
    assert_first_keeps_alpha(cx, &kagan, &first);

    click(cx, window, &format!("thread-{}", first.0));
    cx.run_until_parked();
    draw(cx, window);
    let address = cx.update(|cx| crate::kagan::screen_read::browser_address(kagan.read(cx), cx));
    assert_eq!(address, "https://alpha.example/");
    assert!(!present(cx, window, "browser-held"));
    assert_first_keeps_alpha(cx, &kagan, &first);
}

fn open_empty_browser(
    cx: &mut TestAppContext,
) -> (Entity<Kagan>, AnyWindowHandle, kg_domain::ThreadId) {
    let (kagan, window, _data) = open(cx);
    with_sh(cx);
    let id = run_shell(cx);
    click(cx, window, &format!("thread-{}", id.0));
    show_panels(cx, window);
    open_panel_menu(cx, window);
    click(cx, window, "right-add-browser");
    (kagan, window, id)
}

fn draw(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        crate::ui_dispatch::render_frame(window, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn paint(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        window.draw(cx).clear(cx);
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn a_blocked_passkey_banner_continues_in_the_system_browser(cx: &mut TestAppContext) {
    let (kagan, window, _thread) = open_empty_browser(cx);
    cx.simulate_input(window, "https://example.com/login");
    cx.run_until_parked();
    cx.update(|cx| kagan.update(cx, Kagan::block_browser_passkey_for_test));
    draw(cx, window);
    assert!(shows(cx, window, "browser-passkey"));
    assert!(shows(cx, window, "browser-passkey-text"));
    assert_eq!(
        label(cx, window, "browser-passkey-continue"),
        "Continue in System Browser"
    );
    click(cx, window, "browser-passkey-continue");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://example.com/login")
    );
    assert!(
        cx.update(|cx| kagan.read(cx).browser_passkey_blocked_for_test()),
        "opening the system browser leaves the banner for the person to dismiss"
    );
}

#[gpui::test]
fn a_passkey_banner_clears_on_dismiss_and_navigation(cx: &mut TestAppContext) {
    let (kagan, window, _thread) = open_empty_browser(cx);
    cx.update(|cx| kagan.update(cx, Kagan::block_browser_passkey_for_test));
    draw(cx, window);
    assert!(shows(cx, window, "browser-passkey"));
    click(cx, window, "browser-passkey-dismiss");
    assert!(!present(cx, window, "browser-passkey"));
    assert!(!cx.update(|cx| kagan.read(cx).browser_passkey_blocked_for_test()));

    cx.update(|cx| kagan.update(cx, Kagan::block_browser_passkey_for_test));
    draw(cx, window);
    assert!(shows(cx, window, "browser-passkey"));
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.focus_browser_address_for_test(window, cx);
        });
    })
    .unwrap();
    cx.simulate_input(window, "https://example.com/next");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    draw(cx, window);
    assert!(!present(cx, window, "browser-passkey"));
    assert!(!cx.update(|cx| kagan.read(cx).browser_passkey_blocked_for_test()));
}

fn open_link(cx: &mut TestAppContext, window: AnyWindowHandle, kagan: &Entity<Kagan>, link: &str) {
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.open_link(link, true, window, cx);
        });
    })
    .unwrap();
}

#[gpui::test]
fn a_link_that_cannot_open_falls_back_and_leaves_the_tab_unchanged(cx: &mut TestAppContext) {
    let (kagan, window, thread) = open_empty_browser(cx);
    let before = tabs_for(cx, &kagan, &thread);
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].2, "New tab");
    open_link(cx, window, &kagan, "https://alpha.example/one");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://alpha.example/one")
    );
    assert_eq!(tabs_for(cx, &kagan, &thread), before);
}

#[gpui::test]
fn a_second_unopenable_link_leaves_no_dead_tab_behind(cx: &mut TestAppContext) {
    let (kagan, window, thread) = open_empty_browser(cx);
    cx.simulate_input(window, "alpha.example");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    let before = tabs_for(cx, &kagan, &thread);
    assert_eq!(before, vec![(1, true, "alpha.example".into())]);
    open_link(cx, window, &kagan, "https://beta.example/two");
    assert_eq!(cx.opened_url().as_deref(), Some("https://beta.example/two"));
    assert_eq!(tabs_for(cx, &kagan, &thread), before);
}

#[gpui::test]
fn a_failed_link_to_a_closed_tab_restores_the_active_tab(cx: &mut TestAppContext) {
    let (kagan, window, thread) = open_empty_browser(cx);
    click(cx, window, "browser-tab-add");
    draw(cx, window);
    click(cx, window, "browser-tab-1");
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.focus_browser_address_for_test(window, cx);
        });
    })
    .unwrap();
    cx.simulate_input(window, "alpha.example");
    cx.simulate_keystrokes(window, "enter");
    cx.run_until_parked();
    click(cx, window, "browser-tab-2");
    draw(cx, window);
    let before = tabs_for(cx, &kagan, &thread);
    assert_eq!(
        before,
        vec![
            (1, false, "alpha.example".into()),
            (2, true, "New tab".into())
        ]
    );
    open_link(cx, window, &kagan, "https://alpha.example/");
    assert_eq!(cx.opened_url().as_deref(), Some("https://alpha.example/"));
    assert_eq!(tabs_for(cx, &kagan, &thread), before);
}
