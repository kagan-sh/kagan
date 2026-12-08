use std::path::{Path, PathBuf};

use gpui_kit::TestAppContext;
#[cfg(unix)]
use kg_core::Workspace;
#[cfg(unix)]
use kg_domain::{Op, OpResult, ThreadOp};
use serde_json::json;

#[cfg(unix)]
use super::{bounds_of, focused_of, label, press_key, shows};
use super::{click, open, present, set_preference, wait_until};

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

#[gpui_kit::test]
fn the_usage_button_follows_the_preference(cx: &mut TestAppContext) {
    let (_kagan, window, _data) = open(cx);
    wait_until(cx, |cx| present(cx, window, "usage"));
    set_preference(cx, "usage-limits", json!(false));
    wait_until(cx, |cx| !present(cx, window, "usage"));
}

#[gpui_kit::test]
fn the_popup_says_when_no_provider_is_signed_in(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    point_at(cx, data.path().join("no-codex"));
    set_preference(cx, "usage-limits", json!(true));
    wait_until(cx, |cx| present(cx, window, "usage"));
    click(cx, window, "usage");
    wait_until(cx, |cx| present(cx, window, "usage-panel"));
    assert!(present(cx, window, "usage-refresh"));
    assert!(!present(cx, window, "usage-retry"));
}

#[gpui_kit::test]
fn a_reading_that_fails_offers_a_retry(cx: &mut TestAppContext) {
    let (_kagan, window, data) = open(cx);
    point_at(cx, sign_in(data.path()));
    set_preference(cx, "usage-limits", json!(true));
    wait_until(cx, |cx| present(cx, window, "usage"));
    click(cx, window, "usage");
    wait_until(cx, |cx| present(cx, window, "usage-retry"));
}

#[cfg(unix)]
#[gpui_kit::test]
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
#[gpui_kit::test]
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
    click(cx, window, "usage");
    wait_until(cx, |cx| present(cx, window, "usage-limit-claude-0"));
    let now = kg_domain::unix_now();
    assert_eq!(
        label(cx, window, "usage-limit-claude-0"),
        format!(
            "5 hours 82%, {} left",
            kg_domain::resets_in(fixture.five_hour, now)
        )
    );
    assert_eq!(
        label(cx, window, "usage-limit-claude-1"),
        format!("Week 40%, {} left", kg_domain::resets_in(fixture.week, now))
    );
    assert_eq!(
        label(cx, window, "usage-limit-claude-2"),
        format!(
            "Week · Fable 10%, {} left",
            kg_domain::resets_in(fixture.scoped, now)
        )
    );
    assert_eq!(label(cx, window, "usage-when"), "updated just now");
    // The tenth limit is drawn and scrolled out of the eight-row window.
    assert!(present(cx, window, "usage-limit-claude-9"));
    assert!(!shows(cx, window, "usage-limit-claude-9"));
    let list = bounds_of(cx, window, "usage-list");
    assert!(
        list.size.height.as_f32() <= 32. + 8. * 28. + 0.5,
        "the list stops at eight rows and the sign-in's head: {}",
        list.size.height
    );
}

// C38: a signed-out sign-in says so and keeps its door; a door that cannot start says why.
#[cfg(unix)]
#[gpui_kit::test]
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
    // The door starts the provider's own sign-in in a terminal thread of its own.
    click(cx, window, "usage-sign-in-codex");
    wait_until(cx, |cx| {
        let listed = cx.update(|cx| {
            Workspace::dispatch(
                Op::Thread(ThreadOp::List {
                    project_id: None,
                    archived: None,
                    limit: None,
                    before: None,
                }),
                cx,
            )
        });
        cx.foreground_executor()
            .block_test(listed)
            .is_ok_and(|result| {
                matches!(result, OpResult::Threads(threads)
                if threads.iter().any(|thread| thread.title == "Sign in to Codex"))
            })
    });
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
    let week = now + 4 * 86_400;
    let scoped_at = now + 3 * 86_400 + 7_200;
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
                "resets_at": at(3 * 86_400 + 7_200 + index),
            })
            .to_string()
        })
        .collect();
    let rates = format!(
        "{{\"five_hour\":{},\"seven_day\":{},\"model_scoped\":[{}]}}",
        window(82.0, 2 * 3_600 + 1_800),
        window(40.0, 4 * 86_400),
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
#[gpui_kit::test]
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
    press_key(cx, window, "escape");
    wait_until(cx, |cx| !shows(cx, window, "usage-panel"));
    assert_eq!(
        focused_of(cx, window, "usage"),
        Some(true),
        "Escape gives the pie back"
    );
}
