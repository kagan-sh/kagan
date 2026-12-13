use std::time::Duration;

use gpui_kit::{AnyWindowHandle, AppContext as _, Role, TestAppContext, px};

use crate::about::{DOCS, LICENSE, NOTICES_ONLINE, REPO, notices, version};
use crate::kagan::menus::{About, Close};

use crate::tests::kagan::{
    bounds_of, click, label, open, press_key, role_of, value_of, wait_until,
};

fn open_about(cx: &mut TestAppContext, main: AnyWindowHandle) -> AnyWindowHandle {
    cx.dispatch_action(main, About);
    cx.run_until_parked();
    let windows = cx.update(|cx| cx.windows());
    assert_eq!(windows.len(), 2);
    windows.into_iter().find(|window| *window != main).unwrap()
}

fn open_windows(cx: &mut TestAppContext) -> Vec<AnyWindowHandle> {
    let mut windows = cx.update(|cx| cx.windows());
    windows.sort_by_key(AnyWindowHandle::window_id);
    windows
}

#[test]
fn the_version_has_the_commit_only_when_the_build_knew_it() {
    let crate_version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        version(Some("abc1234")),
        format!("{crate_version} (abc1234)")
    );
    assert_eq!(version(None), crate_version);
}

#[gpui_kit::test]
fn about_opens_its_own_window_with_the_name_version_and_footer(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    let about = open_about(cx, main);

    assert_eq!(role_of(cx, about, "about-icon"), Some(Role::Image));
    assert_eq!(label(cx, about, "about-name"), "kagan");
    assert_eq!(
        label(cx, about, "about-version"),
        format!("Version {}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(
        label(cx, about, "about-tagline"),
        "An agentic IDE for coding agents."
    );
    assert_eq!(
        label(cx, about, "about-footer"),
        "© 2026 Altynbek Orumbayev (MakerX). Apache-2.0 License."
    );
}

#[gpui_kit::test]
fn the_footer_fits_inside_the_about_window(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    let about = open_about(cx, main);
    let footer = bounds_of(cx, about, "about-footer");
    let height = cx
        .update_window(about, |_, window, _| window.viewport_size().height)
        .unwrap();
    assert!(
        footer.bottom() <= height,
        "the footer ends at {} in a {} window",
        footer.bottom(),
        height
    );
}

// The window takes the height its card paints plus the 24-point pad, so nothing is ever cut.
#[gpui_kit::test]
fn the_window_takes_the_height_its_footer_needs(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    let about = open_about(cx, main);
    // A resize repaints the window in the app; the test's parked loop needs to ask for that frame.
    wait_until(cx, |cx| {
        cx.update_window(about, |_, window, _| window.refresh())
            .unwrap();
        cx.run_until_parked();
        let footer = bounds_of(cx, about, "about-footer");
        let height = cx
            .update_window(about, |_, window, _| window.viewport_size().height)
            .unwrap();
        (footer.bottom() + px(24.) - height).abs() < px(0.5)
    });
}

// The type check allows 48 points, and a taller card must grow the window rather than be cut,
// on both sides: the links row is wider than 360 at that size.
#[gpui_kit::test]
fn the_card_fits_at_the_largest_type_the_theme_allows(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    cx.update(|cx| {
        crate::theme::set_look_for_test(
            kg_domain::Look {
                type_sizes: kg_domain::TypeSizes {
                    caption: 48,
                    body: 48,
                    title: 48,
                    display: 48,
                    mono: 48,
                },
                ..Default::default()
            },
            cx,
        );
    });
    cx.run_until_parked();
    let about = open_about(cx, main);
    // A resize repaints the window in the app; the test's parked loop needs to ask for that frame.
    wait_until(cx, |cx| {
        cx.update_window(about, |_, window, _| window.refresh())
            .unwrap();
        cx.run_until_parked();
        let footer = bounds_of(cx, about, "about-footer");
        let links = bounds_of(cx, about, "about-links");
        let size = cx
            .update_window(about, |_, window, _| window.viewport_size())
            .unwrap();
        footer.bottom() <= size.height
            && links.origin.x >= px(0.)
            && links.origin.x + links.size.width <= size.width
    });
    cx.update_window(about, |_, window, _| window.refresh())
        .unwrap();
    cx.run_until_parked();
    let size = cx
        .update_window(about, |_, window, _| window.viewport_size())
        .unwrap();
    assert!(
        size.width > px(crate::theme::fixed::ABOUT_WIDTH),
        "the card asks for a wider window: {}",
        size.width
    );
}

// The release the person installs is stamped from its tag; a build whose version is older than
// a shipped suggested plugin's minimum greys out that plugin's Install.
#[test]
fn the_build_can_install_its_own_suggested_plugins() {
    let shipped: serde_json::Value =
        serde_json::from_str(include_str!("../../kagan/settings/suggested_plugins.json")).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    for plugin in shipped["plugins"].as_array().unwrap() {
        let minimum = plugin["kagan"].as_str().unwrap();
        assert_eq!(
            kg_plugins::kagan_at_least(minimum, version),
            Some(true),
            "{} needs kagan {minimum} or later, and this build is {version}",
            plugin["id"]
        );
    }
}

#[gpui_kit::test]
fn a_second_about_focuses_the_open_one(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    let about = open_about(cx, main);

    cx.dispatch_action(main, About);
    cx.run_until_parked();

    assert_eq!(open_windows(cx), [main, about]);
    assert_eq!(cx.update(|cx| cx.active_window()), Some(about));
}

// Dropping the first show's task cannot cancel the in-flight open: the driver is detached, so
// the second waiter still resolves and About is never wedged in `Opening`.
#[gpui_kit::test]
fn dropping_the_first_about_show_does_not_wedge_about(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    let first = cx.update(crate::about::show);
    drop(first);
    let second = cx.update(crate::about::show);
    cx.foreground_executor().block_test(second).unwrap();
    cx.run_until_parked();
    let windows = open_windows(cx);
    assert_eq!(windows.len(), 2);
    assert!(windows.contains(&main));
    assert!(cx.update(|cx| crate::about::shown(cx)).is_some());
}

#[gpui_kit::test]
fn copy_diagnostics_copies_the_build_and_says_copied_for_a_moment(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    let about = open_about(cx, main);

    click(cx, about, "about-copy");

    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some(format!("kagan {}", version(option_env!("KG_COMMIT"))).as_str())
    );
    assert_eq!(value_of(cx, about, "about-copy").as_deref(), Some("Copied"));
    assert_eq!(label(cx, about, "about-copy"), "Copy diagnostics");

    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(value_of(cx, about, "about-copy"), None);
    assert_eq!(label(cx, about, "about-copy"), "Copy diagnostics");
}

#[gpui_kit::test]
fn escape_closes_about_and_leaves_the_main_window(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    let about = open_about(cx, main);

    cx.simulate_keystrokes(about, "escape");
    cx.run_until_parked();

    assert_eq!(open_windows(cx), [main]);
}

#[gpui_kit::test]
fn close_closes_about_and_leaves_the_main_window(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    let about = open_about(cx, main);

    // The OS owns the window keys off macOS, so the test runs the action the menu binds on a Mac.
    cx.dispatch_action(about, Close);
    cx.run_until_parked();

    assert_eq!(open_windows(cx), [main]);
}

#[gpui_kit::test]
fn a_click_outside_closes_about(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    let about = open_about(cx, main);
    cx.update_window(about, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();

    cx.update_window(main, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();

    assert_eq!(open_windows(cx), [main]);
}

#[gpui_kit::test]
fn each_link_opens_its_target(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    let about = open_about(cx, main);

    for (id, target) in [
        ("about-github", REPO),
        ("about-docs", DOCS),
        ("about-license", LICENSE),
        ("about-acknowledgements", NOTICES_ONLINE),
    ] {
        assert_eq!(role_of(cx, about, id), Some(Role::Link));
        assert_eq!(value_of(cx, about, id).as_deref(), Some(target));
        click(cx, about, id);
        assert_eq!(cx.opened_url().as_deref(), Some(target), "{id}");
    }
}

#[test]
fn acknowledgements_open_the_bundled_notices() {
    let bundle = tempfile::tempdir().unwrap();
    let contents = bundle.path().join("kagan.app/Contents");
    std::fs::create_dir_all(contents.join("MacOS")).unwrap();
    std::fs::create_dir_all(contents.join("Resources")).unwrap();
    let exe = contents.join("MacOS/kg");
    assert_eq!(notices(&exe), NOTICES_ONLINE);

    let bundled = contents.join("Resources/THIRD-PARTY-NOTICES.txt");
    std::fs::write(&bundled, "notices").unwrap();
    let url = notices(&exe);
    assert!(url.starts_with("file://"), "{url}");
    assert_eq!(
        url::Url::parse(&url).unwrap().to_file_path().unwrap(),
        bundled
    );
}

#[gpui_kit::test]
fn tab_reaches_copy_diagnostics_and_each_link_and_enter_uses_it(cx: &mut TestAppContext) {
    let (_kagan, main, _data) = open(cx);
    let about = open_about(cx, main);

    press_key(cx, about, "tab");
    press_key(cx, about, "enter");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some(format!("kagan {}", version(option_env!("KG_COMMIT"))).as_str())
    );

    for target in [REPO, DOCS, LICENSE, NOTICES_ONLINE] {
        press_key(cx, about, "tab");
        press_key(cx, about, "enter");
        assert_eq!(cx.opened_url().as_deref(), Some(target));
    }
}

#[gpui_kit::test]
fn a_start_failure_shows_its_message_with_quit(cx: &mut TestAppContext) {
    let message =
        "/data/kagan.sqlite3 was made by a pre-release build of kagan and cannot be opened.";
    let show = cx.update(|cx| crate::show_start_failure(message.into(), cx));
    cx.foreground_executor().block_test(show).unwrap();
    cx.run_until_parked();
    let windows = open_windows(cx);
    assert_eq!(windows.len(), 1);
    assert_eq!(label(cx, windows[0], "start-failed-message"), message);
    assert_eq!(label(cx, windows[0], "start-failed-quit"), "Quit");
}
