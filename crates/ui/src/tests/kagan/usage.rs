use std::path::{Path, PathBuf};

use gpui::TestAppContext;
use serde_json::json;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;

use super::label;
#[cfg(unix)]
use super::{bounds_of, focused_of, press_key, send, shows};
use super::{click, open, present, set_preference, wait_until};
#[cfg(unix)]
use gpui::AppContext as _;
#[cfg(unix)]
use gpui::InputEvent as _;
#[cfg(unix)]
use gpui::px;

// The rendered label for `resets_at` must match one of the countdowns any instant in the
// rendering window could have shown, so a minute rollover during the test changes nothing.
#[cfg(unix)]
#[track_caller]
fn assert_left(got: &str, prefix: &str, resets_at: i64, before: i64, after: i64) {
    let mut expected = Vec::new();
    for now in before.min(after)..=before.max(after) {
        let label = format!("{prefix}, {} left", kg_domain::resets_in(resets_at, now));
        if !expected.contains(&label) {
            expected.push(label);
        }
    }
    assert!(
        expected.iter().any(|label| label == got),
        "reading {got:?} was rendered between {before} and {after}, so it must be one of {expected:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_reading_window_that_steps_backwards_still_accepts_a_second_in_between() {
    let resets_at = 1_000;
    let before = 130;
    let after = 70;
    let got = format!("Resets, {} left", kg_domain::resets_in(resets_at, 100));
    assert_left(&got, "Resets", resets_at, before, after);
}

/// Nothing listens on port 1, so the usage request is refused at once and reaches no provider.
const REFUSED: &str = "http://127.0.0.1:1/wham/usage";

fn sign_in(dir: &Path) -> PathBuf {
    let home = dir.join("codex");
    std::fs::create_dir_all(&home).unwrap();
    let auth = json!({ "tokens": { "access_token": "fixture-token" } });
    std::fs::write(home.join("auth.json"), auth.to_string()).unwrap();
    home
}

fn point_at(cx: &mut TestAppContext, home: PathBuf) {
    cx.update(|cx| kg_core::use_codex_source(cx, Some(home), REFUSED.to_owned()));
}

#[gpui::test]
fn the_usage_button_follows_the_preference(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    wait_until(cx, |cx| present(cx, window, "usage"));
    set_preference(cx, "usage-limits", json!(false));
    wait_until(cx, |cx| !present(cx, window, "usage"));
}

#[gpui::test]
fn the_popup_says_when_no_provider_is_signed_in(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    point_at(cx, data.path().join("no-codex"));
    set_preference(cx, "usage-limits", json!(true));
    wait_until(cx, |cx| present(cx, window, "usage"));
    click(cx, window, "usage");
    wait_until(cx, |cx| present(cx, window, "usage-empty"));
    assert!(present(cx, window, "usage-refresh"));
    assert!(!present(cx, window, "usage-retry"));
    assert_eq!(
        label(cx, window, "usage-empty"),
        "No signed-in providers found. Sign in with `claude` or `codex login` in a terminal."
    );
}

#[gpui::test]
fn a_reading_that_fails_offers_a_retry(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    point_at(cx, sign_in(data.path()));
    set_preference(cx, "usage-limits", json!(true));
    wait_until(cx, |cx| present(cx, window, "usage"));
    click(cx, window, "usage");
    wait_until(cx, |cx| present(cx, window, "usage-retry"));
}

#[cfg(unix)]
#[gpui::test]
fn claude_is_started_only_when_the_popup_opens(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("claude-bin");
    std::fs::create_dir_all(&folder).unwrap();
    let marker = data.path().join("started");
    let program = folder.join("claude");
    let script = format!("#!/bin/sh\ntouch '{}'\ncat > /dev/null\n", marker.display());
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    cx.update(|cx| kg_core::use_claude_path(cx, Some(folder.into_os_string())));
    wait_until(cx, |cx| present(cx, window, "usage"));
    assert!(!marker.exists(), "starting kagan never starts Claude");

    click(cx, window, "usage");
    wait_until(cx, |_| marker.exists());
}

// C38: one section per sign-in, each limit in words with what is left, and eight rows in view.
#[cfg(unix)]
#[gpui::test]
fn ten_limits_read_in_words_and_stop_at_eight_rows(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("claude-bin");
    std::fs::create_dir_all(&folder).unwrap();
    let program = folder.join("claude");
    let fixture = fake_claude();
    std::fs::write(&program, fixture.script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    cx.update(|cx| kg_core::use_claude_path(cx, Some(folder.into_os_string())));
    point_at(cx, data.path().join("no-codex"));
    set_preference(cx, "usage-limits", json!(true));
    wait_until(cx, |cx| present(cx, window, "usage"));
    let before = kg_domain::unix_now();
    click(cx, window, "usage");
    wait_until(cx, |cx| present(cx, window, "usage-limit-claude-0"));
    let after = kg_domain::unix_now();
    for (id, prefix, resets_at) in [
        ("usage-limit-claude-0", "5 hours 82%", fixture.five_hour),
        ("usage-limit-claude-1", "Week 40%", fixture.week),
        ("usage-limit-claude-2", "Week · Fable 10%", fixture.scoped),
    ] {
        assert_left(&label(cx, window, id), prefix, resets_at, before, after);
    }
    let when = label(cx, window, "usage-when");
    assert!(
        when.starts_with("updated ") && !when.contains("showing "),
        "a fresh reading says when it was updated: {when:?}"
    );
    // The ninth limit starts under the list's bottom edge, so eight rows are in view.
    let list = bounds_of(cx, window, "usage-list");
    assert_eq!(
        list.size.height.as_f32(),
        32. + 8. * 28.,
        "one head and eight rows"
    );
    let ninth = bounds_of(cx, window, "usage-limit-claude-8");
    assert!(
        ninth.top() >= list.bottom() - px(0.5),
        "the ninth row starts at {} under the edge {}",
        ninth.top(),
        list.bottom()
    );
    assert!(present(cx, window, "usage-limit-claude-9"));
    // The port fills the card's window instead of growing to its rows, so nothing below the
    // edge is painted over the foot.
    let port = bounds_of(cx, window, "usage-scroll");
    assert!(
        port.bottom() <= list.bottom() + px(0.5),
        "the port ends at {} under the card's bottom {}",
        port.bottom(),
        list.bottom()
    );
    for index in 0..10 {
        let row = bounds_of(cx, window, &format!("usage-limit-claude-{index}"));
        if row.top() < list.bottom() - px(0.5) {
            assert!(
                row.bottom() <= list.bottom() + px(0.5),
                "row {index} ends at {} under the card's bottom {}",
                row.bottom(),
                list.bottom()
            );
        }
    }
    let card = bounds_of(cx, window, "usage-panel");
    let viewport = cx
        .update_window(window, |_, window, _| window.viewport_size())
        .unwrap();
    assert!(
        card.bottom() <= viewport.height,
        "the card's bottom {} stays inside the window {}",
        card.bottom(),
        viewport.height
    );
}

/// A Claude stand-in whose one limit reads `100%` and resets in the longest time `resets_in`
/// writes: 365 days and 23 hours.
#[cfg(unix)]
fn wide_claude() -> (String, i64) {
    let now = kg_domain::unix_now();
    // 30 s off the hour boundary keeps a slow render from changing the label.
    let resets_at = now + 365 * 86_400 + 23 * 3_600 + 30;
    let at = jiff::Timestamp::from_second(resets_at).map_or_default(|time| time.to_string());
    let usage = format!(
        "{{\"subscription_type\":\"max\",\"rate_limits\":{{\"five_hour\":{{\"utilization\":100,\"resets_at\":\"{at}\"}}}}}}"
    );
    let initialize =
        "{\"account\":{\"email\":\"person@example.test\",\"subscriptionType\":\"max\"}}";
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\nprintf '%s\\n' '{{\"type\":\"control_response\",\"response\":{{\"request_id\":\"initialize\",\"subtype\":\"success\",\"response\":{initialize}}}}}'\nprintf '%s\\n' '{{\"type\":\"control_response\",\"response\":{{\"request_id\":\"usage\",\"subtype\":\"success\",\"response\":{usage}}}}}'\n"
    );
    (script, resets_at)
}

// C38/B1: the percent and its time stay 4 points apart at 100% and at the longest reset.
#[cfg(unix)]
#[gpui::test]
fn the_percent_and_the_time_keep_their_gap_at_the_widest_values(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("claude-bin");
    std::fs::create_dir_all(&folder).unwrap();
    let program = folder.join("claude");
    let (script, resets_at) = wide_claude();
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    cx.update(|cx| kg_core::use_claude_path(cx, Some(folder.into_os_string())));
    point_at(cx, data.path().join("no-codex"));
    set_preference(cx, "usage-limits", json!(true));
    wait_until(cx, |cx| present(cx, window, "usage"));
    let before = kg_domain::unix_now();
    click(cx, window, "usage");
    wait_until(cx, |cx| present(cx, window, "usage-left-text-claude-0"));
    let after = kg_domain::unix_now();
    let time = bounds_of(cx, window, "usage-left-text-claude-0");
    let percent = bounds_of(cx, window, "usage-percent-text-claude-0");
    assert!(
        f32::from(time.left() - percent.right()) >= 4.,
        "the time ({time:?}) keeps 4 points after the percent ({percent:?})"
    );
    assert_left(
        &label(cx, window, "usage-limit-claude-0"),
        "5 hours 100%",
        resets_at,
        before,
        after,
    );
}

/// Two sign-ins: ten Claude limits and an expired Codex sign-in.
#[cfg(unix)]
#[gpui::test]
fn two_sign_ins_keep_one_head_and_eight_rows_in_view(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("claude-bin");
    std::fs::create_dir_all(&folder).unwrap();
    let program = folder.join("claude");
    std::fs::write(&program, fake_claude().script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    cx.update(|cx| kg_core::use_claude_path(cx, Some(folder.into_os_string())));
    point_at(cx, expired_sign_in(data.path()));
    set_preference(cx, "usage-limits", json!(true));
    wait_until(cx, |cx| present(cx, window, "usage"));
    click(cx, window, "usage");
    wait_until(cx, |cx| present(cx, window, "usage-limit-claude-0"));
    assert_eq!(
        bounds_of(cx, window, "usage-list").size.height.as_f32(),
        32. + 8. * 28.,
        "one head and eight limit rows"
    );
    let list = bounds_of(cx, window, "usage-list");
    let ninth = bounds_of(cx, window, "usage-limit-claude-8");
    assert!(
        ninth.top() >= list.bottom() - px(0.5),
        "the ninth row starts at {} under the edge {}",
        ninth.top(),
        list.bottom()
    );
    let codex = bounds_of(cx, window, "usage-account-Codex");
    assert!(
        codex.top() >= list.bottom() - px(0.5),
        "a later sign-in's head starts at {} under the edge {}",
        codex.top(),
        list.bottom()
    );
}

// C38/B2: the list keeps the sidebar's scroll line, so a row ends before the 6-point gutter.
#[cfg(unix)]
#[gpui::test]
fn the_usage_list_keeps_the_scroll_gutter(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    let folder = data.path().join("claude-bin");
    std::fs::create_dir_all(&folder).unwrap();
    let program = folder.join("claude");
    std::fs::write(&program, fake_claude().script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    cx.update(|cx| kg_core::use_claude_path(cx, Some(folder.into_os_string())));
    point_at(cx, data.path().join("no-codex"));
    set_preference(cx, "usage-limits", json!(true));
    wait_until(cx, |cx| present(cx, window, "usage"));
    click(cx, window, "usage");
    wait_until(cx, |cx| present(cx, window, "usage-left-text-claude-0"));
    let list = bounds_of(cx, window, "usage-list");
    let strip = bounds_of(cx, window, "usage-scroll-strip");
    // Scroll the list the way a wheel would, then read the row's right edge against the gutter.
    let before = bounds_of(cx, window, "usage-left-text-claude-0").top();
    let center = list.center();
    send(
        cx,
        window,
        gpui::ScrollEvent {
            position: center,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-80.))),
            modifiers: gpui::Modifiers::default(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        }
        .to_platform_input(),
    );
    cx.run_until_parked();
    let after = bounds_of(cx, window, "usage-left-text-claude-0").top();
    assert!(
        after < before,
        "the wheel moves the rows (before {before}, after {after})"
    );
    let row = bounds_of(cx, window, "usage-left-text-claude-6");
    assert!(
        row.right() <= strip.left() + px(0.5),
        "the row ends at {} past the gutter's left edge {}",
        row.right(),
        strip.left()
    );
}

// C38: a signed-out sign-in says so and keeps its door; a door that cannot start says why.
#[cfg(unix)]
#[gpui::test]
fn a_signed_out_provider_says_so_and_offers_its_door(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    point_at(cx, expired_sign_in(data.path()));
    set_preference(cx, "usage-limits", json!(true));
    wait_until(cx, |cx| present(cx, window, "usage"));
    click(cx, window, "usage");
    wait_until(cx, |cx| shows(cx, window, "usage-signed-out-codex"));
    assert!(
        shows(cx, window, "usage-sign-in-codex"),
        "the door is drawn"
    );
    assert!(
        !present(cx, window, "usage-retry"),
        "an expired sign-in is not a retry"
    );
    // The door is not clicked: it runs the real `codex login` from the login PATH.
}

/// A Codex sign-in whose access token expired in 2001: no request leaves the machine.
#[cfg(unix)]
fn expired_sign_in(dir: &Path) -> PathBuf {
    let home = dir.join("expired-codex");
    std::fs::create_dir_all(&home).unwrap();
    let access = "eyJhbGciOiJub25lIn0.eyJleHAiOjEwMDAwMDAwMDB9.signature";
    let auth = json!({ "tokens": { "access_token": access } });
    std::fs::write(home.join("auth.json"), auth.to_string()).unwrap();
    home
}

/// A Claude Code stand-in that answers the two control requests with ten limits, one over 80%.
/// Every reset sits inside its own window, and the test reads the same times back.
#[cfg(unix)]
struct Claude {
    script: String,
    five_hour: i64,
    week: i64,
    scoped: i64,
}

#[cfg(unix)]
fn fake_claude() -> Claude {
    let now = kg_domain::unix_now();
    let five_hour = now + 2 * 3_600 + 1_800;
    // 30 s off each boundary keeps a slow render from changing the label.
    let week = now + 4 * 86_400 + 30;
    let scoped_at = now + 3 * 86_400 + 7_200 + 30;
    let at = |seconds: i64| {
        jiff::Timestamp::from_second(now + seconds).map_or_default(|time| time.to_string())
    };
    let window = |percent: f64, seconds: i64| {
        json!({ "utilization": percent, "resets_at": at(seconds) }).to_string()
    };
    let scoped: Vec<String> = (0..8)
        .map(|index| {
            json!({
                "display_name": "Fable",
                "utilization": 10.0,
                "resets_at": at(scoped_at - now + index),
            })
            .to_string()
        })
        .collect();
    let rates = format!(
        "{{\"five_hour\":{},\"seven_day\":{},\"model_scoped\":[{}]}}",
        window(82.0, 2 * 3_600 + 1_800),
        window(40.0, week - now),
        scoped.join(",")
    );
    let usage = format!("{{\"subscription_type\":\"max\",\"rate_limits\":{rates}}}");
    let initialize =
        "{\"account\":{\"email\":\"person@example.test\",\"subscriptionType\":\"max\"}}";
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\nprintf '%s\\n' '{{\"type\":\"control_response\",\"response\":{{\"request_id\":\"initialize\",\"subtype\":\"success\",\"response\":{initialize}}}}}'\nprintf '%s\\n' '{{\"type\":\"control_response\",\"response\":{{\"request_id\":\"usage\",\"subtype\":\"success\",\"response\":{usage}}}}}'\n"
    );
    Claude {
        script,
        five_hour,
        week,
        scoped: scoped_at,
    }
}

// C38: a keyboard alone walks the popover's own controls, and Escape gives the pie back.
#[cfg(unix)]
#[gpui::test]
fn the_keyboard_walks_the_usage_popover_and_escape_returns_to_the_pie(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    point_at(cx, expired_sign_in(data.path()));
    set_preference(cx, "usage-limits", json!(true));
    wait_until(cx, |cx| present(cx, window, "usage"));
    let mut reached = false;
    for _ in 0..24 {
        press_key(cx, window, "tab");
        cx.run_until_parked();
        if focused_of(cx, window, "usage") == Some(true) {
            reached = true;
            break;
        }
    }
    assert!(reached, "Tab reaches the pie");
    press_key(cx, window, "enter");
    wait_until(cx, |cx| {
        focused_of(cx, window, "usage-refresh") == Some(true)
    });
    assert!(shows(cx, window, "usage-panel"));
    wait_until(cx, |cx| shows(cx, window, "usage-signed-out-codex"));
    press_key(cx, window, "tab");
    assert_eq!(
        focused_of(cx, window, "usage-sign-in-codex"),
        Some(true),
        "Tab moves to the signed-out door"
    );
    press_key(cx, window, "tab");
    assert_eq!(
        focused_of(cx, window, "usage-refresh"),
        Some(true),
        "Tab wraps back to Refresh"
    );
    cx.simulate_keystrokes(window, "shift-tab");
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, "usage-sign-in-codex"),
        Some(true),
        "Shift-Tab wraps back to the door"
    );
    cx.simulate_keystrokes(window, "shift-tab");
    cx.run_until_parked();
    assert_eq!(
        focused_of(cx, window, "usage-refresh"),
        Some(true),
        "Shift-Tab from the first stop wraps to the last"
    );
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "usage-panel"));
    assert_eq!(
        focused_of(cx, window, "usage"),
        Some(true),
        "Escape gives the pie back"
    );
}

#[cfg(unix)]
#[gpui::test]
fn antigravity_limits_and_signed_out_door_render_in_the_popover(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    point_at(cx, data.path().join("no-codex"));
    let folder = data.path().join("agy-bin");
    std::fs::create_dir_all(&folder).unwrap();
    let program = folder.join("agy");
    let now = kg_domain::unix_now();
    // 30 s off the hour boundary keeps a slow render from changing the label.
    let five_hour = now + 2 * 3_600 + 30;
    let at = jiff::Timestamp::from_second(five_hour).map_or_default(|time| time.to_string());
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' '{{\"status\":\"SUCCESS\",\"command\":{{\"name\":\"usage\",\"data\":{{\"groups\":[{{\"name\":\"Gemini Models\",\"buckets\":[{{\"id\":\"g-w\",\"window\":\"weekly\",\"remaining_fraction\":0.9}},{{\"id\":\"g-5h\",\"window\":\"5h\",\"remaining_fraction\":0.75,\"reset_time\":\"{at}\"}}]}}]}}}}}}'\n"
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    cx.update(|cx| kg_core::use_agy_path(cx, Some(folder.clone().into_os_string()), None));
    set_preference(cx, "usage-limits", json!(true));
    wait_until(cx, |cx| present(cx, window, "usage"));
    let before = kg_domain::unix_now();
    click(cx, window, "usage");
    wait_until(cx, |cx| present(cx, window, "usage-limit-antigravity-0"));
    let after = kg_domain::unix_now();
    assert_left(
        &label(cx, window, "usage-limit-antigravity-0"),
        "5 hours · Gemini 25%",
        five_hour,
        before,
        after,
    );
    assert_eq!(
        label(cx, window, "usage-limit-antigravity-1"),
        "Week · Gemini 10%, no reset time"
    );

    std::fs::write(
        &program,
        "#!/bin/sh\necho 'Error: Please sign in to view account usage.' >&2\nexit 1\n",
    )
    .unwrap();
    cx.update(|cx| kg_core::advance_usage_clock(cx, std::time::Duration::from_secs(31)));
    click(cx, window, "usage-refresh");
    wait_until(cx, |cx| shows(cx, window, "usage-signed-out-antigravity"));
    assert!(shows(cx, window, "usage-sign-in-antigravity"));
}
