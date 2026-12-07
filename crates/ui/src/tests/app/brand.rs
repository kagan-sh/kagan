use gpui_kit::{Role, TestAppContext};

use crate::tests::kagan::{click, focused_of, label, open, role_of, shows, wait_until};

#[gpui_kit::test]
fn the_list_foot_holds_the_navigation_icons(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    for (id, name) in [
        ("skills-rail", "Skills"),
        ("automations-rail", "Automations"),
        ("plugins-manage", "Manage plugins"),
        ("settings-gear", "Settings"),
    ] {
        assert!(shows(cx, window, id), "{id} is drawn");
        assert_eq!(label(cx, window, id), name);
    }
    assert!(
        !shows(cx, window, "sidebar-rail"),
        "the rail column is gone"
    );
    assert_eq!(role_of(cx, window, "settings-gear"), Some(Role::Button));
}

#[gpui_kit::test]
fn the_list_foot_settings_icon_opens_settings(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    click(cx, window, "settings-gear");
    wait_until(cx, |cx| shows(cx, window, "settings-page"));
    assert_eq!(focused_of(cx, window, "settings-page"), None);
}

#[gpui_kit::test]
fn the_start_screen_shows_a_mark_that_takes_no_focus(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    // The welcome's one action is the guide's step while it shows; its buttons are the content
    // once it is hidden, and they stay in view at the smallest window.
    click(cx, window, "setup-guide-dismiss");
    cx.simulate_window_resize(
        window,
        gpui_kit::size(gpui_kit::px(696.), gpui_kit::px(360.)),
    );
    cx.run_until_parked();
    assert!(shows(cx, window, "welcome-mark"));
    assert_eq!(role_of(cx, window, "welcome-mark"), None);
    assert_eq!(focused_of(cx, window, "welcome-mark"), None);
    for id in [
        "welcome-title",
        "new-personal-thread",
        "welcome-add-project",
    ] {
        assert!(
            shows(cx, window, id),
            "{id} is in view at the smallest window"
        );
    }
}
