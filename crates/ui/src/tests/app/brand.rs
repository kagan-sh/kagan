use gpui::{Role, TestAppContext};

use crate::tests::kagan::{
    click, focused_of, label, open, open_settings, role_of, shows, value_of, wait_until,
};

#[gpui::test]
fn the_list_foot_holds_rooms_and_utility_rail(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    assert!(!shows(cx, window, "kagan-door"));
    for (id, name) in [
        ("add-project", "Add project"),
        ("automations-door", "Automations"),
        ("skills-door", "Skills"),
        ("plugins-door", "Plugins"),
        ("settings-door", "Settings"),
    ] {
        assert!(shows(cx, window, id), "{id} is drawn");
        assert_eq!(label(cx, window, id), name);
        assert_eq!(role_of(cx, window, id), Some(Role::Button));
    }
    assert_eq!(
        value_of(cx, window, "plugins-door"),
        None,
        "a plugin count is announced only when there is one"
    );
    assert!(
        !shows(cx, window, "settings-gear"),
        "the foot uses the named Settings utility button"
    );
}

#[gpui::test]
fn the_kagan_door_opens_settings(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    open_settings(cx, window);
    wait_until(cx, |cx| shows(cx, window, "settings-page"));
    assert_eq!(focused_of(cx, window, "settings-page"), None);
}

#[gpui::test]
fn the_start_screen_shows_a_mark_that_takes_no_focus(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    // The welcome's one action is the guide's step while it shows; its buttons are the content
    // once it is hidden, and they stay in view at the smallest window.
    click(cx, window, "setup-guide-dismiss");
    cx.simulate_window_resize(window, gpui::size(gpui::px(696.), gpui::px(360.)));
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
