#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use super::*;

#[test]
fn the_timeout_message_names_the_ten_minute_limit_only_for_it() {
    assert_eq!(
        timeout_message(".kagan/setup", SCRIPT_LIMIT),
        ".kagan/setup ran longer than 10 minutes."
    );
    assert_eq!(
        timeout_message(".kagan/teardown", Duration::from_secs(1)),
        ".kagan/teardown timed out."
    );
}

#[test]
fn a_failed_setup_names_its_exit_code_and_stderr() {
    let status = std::process::Command::new("sh")
        .args(["-c", "exit 7"])
        .status()
        .unwrap();
    assert_eq!(
        script_error(".kagan/setup", status, "").to_string(),
        ".kagan/setup failed (exit 7)."
    );
    let status = std::process::Command::new("sh")
        .args(["-c", "echo why >&2; exit 7"])
        .status()
        .unwrap();
    assert_eq!(
        script_error(".kagan/setup", status, "why").to_string(),
        ".kagan/setup failed (exit 7). why"
    );
}

#[test]
fn stderr_is_kept_without_a_named_file() {
    use std::io::Write as _;
    let mut log = StderrFile::create().unwrap();
    log.file.write_all(b"boom").unwrap();
    assert_eq!(log.text(), "boom");
}
