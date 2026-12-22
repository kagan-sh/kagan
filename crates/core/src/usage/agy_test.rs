use kg_domain::{UsageProvider, UsageStatus};

use super::super::cli::Search;
use super::{Cli, TIMEOUT, answer, read};

const FIXTURE: &str = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"gemini-weekly","window":"weekly","remaining_fraction":0.9252,"reset_time":"2026-12-18T16:25:06Z"},{"id":"gemini-5h","window":"5h","remaining_fraction":0.7308,"reset_time":"2026-12-11T21:25:06Z"}]},{"name":"Claude and GPT models","buckets":[{"id":"3p-weekly","window":"weekly","remaining_fraction":1},{"id":"3p-5h","window":"5h","remaining_fraction":1}]}]}}}"#;

#[test]
fn the_usage_reply_orders_five_hour_before_weekly_and_converts_remaining_to_used() {
    let account = answer(0, FIXTURE.as_bytes(), "", 100).account;
    assert_eq!(account.provider, UsageProvider::Agy);
    assert_eq!(account.provider.label(), "Antigravity");
    assert_eq!(account.status, UsageStatus::Ok);
    assert_eq!(account.fetched_at, Some(100));

    let labels: Vec<&str> = account.windows.iter().map(|w| w.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "5h · Gemini",
            "7d · Gemini",
            "5h · Claude/GPT",
            "7d · Claude/GPT",
        ]
    );
    assert!((account.windows[0].percent - 26.92).abs() < 1e-9);
    assert!((account.windows[1].percent - 7.48).abs() < 1e-9);
    assert!(account.windows[2].percent.abs() < 1e-9);
    assert!(account.windows[3].percent.abs() < 1e-9);
    assert_eq!(account.windows[0].resets_at, Some(1_797_024_306));
    assert_eq!(account.windows[1].resets_at, Some(1_797_611_106));
    assert_eq!(account.windows[2].resets_at, None);
    assert_eq!(account.windows[3].resets_at, None);
}

#[test]
fn remaining_fractions_clamp_and_empty_reset_times_become_none() {
    let payload = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Imagen Models","buckets":[{"id":"over","window":"5h","remaining_fraction":-0.25,"reset_time":""},{"id":"under","window":"weekly","remaining_fraction":1.5,"reset_time":null}]}]}}}"#;
    let account = answer(0, payload.as_bytes(), "", 1).account;
    assert_eq!(account.status, UsageStatus::Ok);
    assert_eq!(account.windows.len(), 2);
    assert_eq!(account.windows[0].label, "5h · Imagen");
    assert!((account.windows[0].percent - 100.0).abs() < 1e-9);
    assert_eq!(account.windows[0].resets_at, None);
    assert_eq!(account.windows[1].label, "7d · Imagen");
    assert!(account.windows[1].percent.abs() < 1e-9);
    assert_eq!(account.windows[1].resets_at, None);
}

#[test]
fn empty_groups_report_no_limits_not_zero() {
    let payload = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[]}}}"#;
    let account = answer(0, payload.as_bytes(), "", 1).account;
    assert_eq!(account.status, UsageStatus::NoLimits);
    assert!(account.windows.is_empty());
}

#[test]
fn non_empty_groups_with_no_parsed_buckets_map_to_error() {
    let bad_bucket = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models","buckets":[{"id":"x","window":"5h","remaining_fraction":"0.5"}]}]}}}"#;
    let from_bad_bucket = answer(0, bad_bucket.as_bytes(), "", 1).account;
    assert_eq!(
        from_bad_bucket.status,
        UsageStatus::Error {
            message: "Antigravity sent a reply kagan could not read.".to_owned(),
        }
    );
    assert!(from_bad_bucket.windows.is_empty());

    let missing_buckets = r#"{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini Models"}]}}}"#;
    let from_missing_buckets = answer(0, missing_buckets.as_bytes(), "", 1).account;
    assert_eq!(
        from_missing_buckets.status,
        UsageStatus::Error {
            message: "Antigravity sent a reply kagan could not read.".to_owned(),
        }
    );
}

#[test]
fn sign_in_failures_map_to_expired() {
    let stderr =
        "Error: Please sign in to view account usage. Launch the CLI without arguments to sign in.";
    let from_stderr = answer(1, b"", stderr, 1).account;
    assert_eq!(from_stderr.status, UsageStatus::Expired);
    assert!(from_stderr.windows.is_empty());

    let json_err =
        r#"{"status":"ERROR","error":{"code":"UNAUTHENTICATED","message":"Session invalid."}}"#;
    let from_json = answer(1, json_err.as_bytes(), "", 1).account;
    assert_eq!(from_json.status, UsageStatus::Expired);

    let login_err = r#"{"status":"ERROR","error":{"message":"Not logged in. Run agy login."}}"#;
    let from_login = answer(1, login_err.as_bytes(), "", 1).account;
    assert_eq!(from_login.status, UsageStatus::Expired);
}

#[test]
fn transient_errors_mentioning_logged_in_or_sign_in_map_to_errors() {
    let stderr = "You are logged in as person@example.test; quota service unavailable.";
    let from_stderr = answer(1, b"", stderr, 1).account;
    assert_eq!(
        from_stderr.status,
        UsageStatus::Error {
            message: stderr.to_owned(),
        }
    );

    let refresh = answer(
        1,
        b"",
        "Error: failed to refresh sign-in token: network unreachable",
        1,
    )
    .account;
    assert_eq!(
        refresh.status,
        UsageStatus::Error {
            message: "failed to refresh sign-in token: network unreachable".to_owned(),
        }
    );

    let json_err = r#"{"status":"ERROR","error":{"code":"UNAVAILABLE","message":"You are logged in as person@example.test; quota service unavailable."}}"#;
    let from_json = answer(1, json_err.as_bytes(), "", 1).account;
    assert_eq!(
        from_json.status,
        UsageStatus::Error {
            message: stderr.to_owned(),
        }
    );
}

#[test]
fn malformed_json_and_non_auth_failures_map_to_errors() {
    let malformed = answer(0, b"<html>not json</html>", "", 1).account;
    assert_eq!(
        malformed.status,
        UsageStatus::Error {
            message: "Antigravity sent a reply kagan could not read.".to_owned(),
        }
    );

    let missing_groups = answer(
        0,
        br#"{"status":"SUCCESS","command":{"name":"usage"}}"#,
        "",
        1,
    )
    .account;
    assert_eq!(
        missing_groups.status,
        UsageStatus::Error {
            message: "Antigravity sent a reply kagan could not read.".to_owned(),
        }
    );

    let failed = answer(1, b"", "Error: Quota service unavailable.", 1).account;
    assert_eq!(
        failed.status,
        UsageStatus::Error {
            message: "Quota service unavailable.".to_owned(),
        }
    );
}

#[test]
fn a_missing_binary_returns_none() {
    let dir = tempfile::tempdir().unwrap();
    let empty_path = dir.path().join("empty-bin");
    let empty_home = dir.path().join("empty-home");
    std::fs::create_dir_all(&empty_path).unwrap();
    std::fs::create_dir_all(&empty_home).unwrap();
    let source = Cli {
        search: Search::Path {
            path: Some(empty_path.into_os_string()),
            home: Some(empty_home),
        },
        timeout: TIMEOUT,
    };
    assert!(read(&source, 1).is_none());
}

#[cfg(unix)]
#[test]
fn agy_is_found_in_local_bin_when_absent_from_path() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let empty_path = dir.path().join("empty-bin");
    let home = dir.path().join("home");
    let local_bin = home.join(".local/bin");
    std::fs::create_dir_all(&empty_path).unwrap();
    std::fs::create_dir_all(&local_bin).unwrap();
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}/args.txt'\ncat <<'JSON'\n{FIXTURE}\nJSON\n",
        dir.path().display()
    );
    let binary = local_bin.join("agy");
    std::fs::write(&binary, script).unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();

    let source = Cli {
        search: Search::Path {
            path: Some(empty_path.into_os_string()),
            home: Some(home),
        },
        timeout: TIMEOUT,
    };
    let answer = read(&source, 42).expect("agy in ~/.local/bin should be found");
    assert_eq!(answer.account.provider, UsageProvider::Agy);
    assert_eq!(answer.account.status, UsageStatus::Ok);
    assert_eq!(answer.account.windows.len(), 4);
    let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
    assert_eq!(args.lines().collect::<Vec<_>>(), super::ARGS);
}
