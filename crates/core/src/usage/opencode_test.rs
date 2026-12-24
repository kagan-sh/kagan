use super::{BAD_REPLY, BASE, HOST, official, parse};
use crate::usage::http::allowed;

#[test]
fn the_endpoints_are_on_the_pinned_host() {
    for path in [super::ACCOUNT_PATH, super::KEY_PATH] {
        let url = format!("{BASE}{path}");
        let parsed = url::Url::parse(&url).unwrap();
        assert_eq!(parsed.scheme(), "https");
        assert_eq!(parsed.host_str(), Some(HOST));
        assert_eq!(parsed.path(), path);
        assert!(allowed(&url, HOST));
    }
}

#[test]
fn a_token_never_goes_to_another_host() {
    for url in [
        "https://evil.example/x",
        "https://opencode.ai.evil.example/x",
        "https://opencode.ai@evil.example/x",
        "http://opencode.ai/zen/go/v1/usage",
        "not a url",
    ] {
        assert!(!allowed(url, HOST), "{url} must not get the token");
    }
}

#[test]
fn only_the_official_console_is_accepted() {
    for url in [
        "https://opencode.ai",
        "https://opencode.ai/",
        "https://opencode.ai/console",
        "https://opencode.ai/console/",
        "https://opencode.ai:443/console/",
    ] {
        assert!(official(url), "{url} is the official console");
    }
    for url in [
        "http://opencode.ai/console",
        "https://opencode.ai/console/other",
        "https://opencode.ai:8443/console",
        "https://opencode.ai.evil.example/console",
        "https://evil.example/console",
        "not a url",
    ] {
        assert!(!official(url), "{url} must not get the token");
    }
}

fn ok_window(percent: f64) -> serde_json::Value {
    serde_json::json!({
        "status": "ok",
        "percent": percent,
        "resetsAt": "2099-01-01T05:00:00Z"
    })
}

#[test]
fn the_three_windows_are_read_and_clamped() {
    let reply = serde_json::json!({
        "usage": {
            "rolling": ok_window(40.0),
            "weekly": ok_window(130.0),
            "monthly": { "status": "rate-limited", "percent": -5.0, "resetsAt": "2099-02-01T00:00:00Z" }
        }
    });
    let windows = parse(reply.to_string().as_bytes()).unwrap();
    let labels: Vec<&str> = windows.iter().map(|window| window.label.as_str()).collect();
    assert_eq!(labels, ["5h", "7d", "month"]);
    assert!((windows[0].percent - 40.0).abs() < f64::EPSILON);
    assert!((windows[1].percent - 100.0).abs() < f64::EPSILON);
    assert!(windows[2].percent.abs() < f64::EPSILON);
    assert_eq!(windows[0].resets_at, Some(4_070_926_800));
    assert_eq!(windows[2].resets_at, Some(4_073_587_200));
}

#[test]
fn another_reply_shape_is_unreadable() {
    for body in [
        "not json",
        "{}",
        r#"{"usage":{}}"#,
        r#"{"usage":{"rolling":{"status":"ok","percent":1},"weekly":{"status":"ok","percent":1,"resetsAt":"2099-01-01T00:00:00Z"},"monthly":{"status":"ok","percent":1,"resetsAt":"2099-01-01T00:00:00Z"}}}"#,
        r#"{"usage":{"rolling":{"status":"paused","percent":1,"resetsAt":"2099-01-01T00:00:00Z"},"weekly":{"status":"ok","percent":1,"resetsAt":"2099-01-01T00:00:00Z"},"monthly":{"status":"ok","percent":1,"resetsAt":"2099-01-01T00:00:00Z"}}}"#,
    ] {
        assert_eq!(parse(body.as_bytes()).err(), Some(BAD_REPLY), "{body}");
    }
}
