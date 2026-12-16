//! The built-in Browser tab belongs to the thread that drives it, and its page leaves the screen
//! in the same step that takes its tab or panel away.

use gpui_kit::{AnyWindowHandle, AppContext as _, Bounds, Entity, Pixels, TestAppContext};

use crate::kagan::Kagan;
use crate::tests::kagan::{
    click, label, open, open_panel_menu, run_shell, show_panels, shows, wait_until,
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

#[gpui_kit::test]
fn another_threads_browser_is_not_shown_in_this_one(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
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
    assert!(!shows(cx, window, "browser-take-back"));
    assert!(shows(cx, window, "browser-held"));
}

#[gpui_kit::test]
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

#[gpui_kit::test]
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
        crate::ui_registry::find(window, &gpui_kit::ElementId::Name(name.to_owned().into()))
            .map(|element| element.bounds)
    })
    .unwrap()
    .unwrap_or_else(|| panic!("{name} is not in the frame"))
}

fn left_edge(cx: &mut TestAppContext, window: AnyWindowHandle, name: &str) -> f32 {
    f32::from(bounds_of(cx, window, name).origin.x)
}

// The divider's band reaches 4 px into the panel it edges (gpui-base keeps that private, so the
// number is repeated here on purpose). The page's box must start past it.
#[gpui_kit::test]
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

#[gpui_kit::test]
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

#[gpui_kit::test]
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

#[gpui_kit::test]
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

#[gpui_kit::test]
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

#[gpui_kit::test]
fn closing_a_held_browser_tab_leaves_the_drive_running(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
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
    click(cx, window, "right-tab-close-browser");
    assert_eq!(
        kagan.read_with(cx, |kagan, _| kagan.browser_driver_for_test()),
        Some(driver)
    );
}

// A terminal link in a held tab opens in the system browser, never in the other thread's page.
#[gpui_kit::test]
fn a_link_in_a_held_tab_never_reaches_the_other_page(cx: &mut TestAppContext) {
    let (kagan, window, _data) = open(cx);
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
    let before = Kagan::browser_tab_opens_for_test();
    cx.update_window(window, |_, window, cx| {
        kagan.update(cx, |kagan, cx| {
            kagan.open_link("https://example.com/x", window, cx);
        });
    })
    .unwrap();
    assert_eq!(Kagan::browser_tab_opens_for_test(), before);
    assert_eq!(
        kagan.read_with(cx, |kagan, _| kagan.browser_driver_for_test()),
        Some(driver)
    );
}

// The driven row exists to name the page and its thread, so neither may be squeezed out of it.
#[gpui_kit::test]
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
        url.origin.y >= thread.origin.y + thread.size.height - gpui_kit::px(1.),
        "the URL is on its own line: {url:?} under {thread:?}"
    );
}

// One action ends the program, the other only takes the page back: they never share a name.
#[gpui_kit::test]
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
#[gpui_kit::test]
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
