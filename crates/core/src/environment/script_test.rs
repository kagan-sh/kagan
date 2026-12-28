#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use super::*;

#[test]
fn only_a_full_sha_is_a_commit_id() {
    assert!(commit_id(&"a".repeat(40)));
    assert!(commit_id(&"b".repeat(64)));
    assert!(!commit_id(&"a".repeat(39)));
    assert!(!commit_id(&"a".repeat(41)));
    assert!(!commit_id(&"z".repeat(40)));
}

#[test]
fn a_setup_file_matches_only_the_same_blob_and_mode() {
    let file = Object {
        mode: "100644".into(),
        blob: "one".into(),
    };
    assert!(same(
        &file,
        &Object {
            mode: "100644".into(),
            blob: "one".into()
        }
    ));
    assert!(!same(
        &file,
        &Object {
            mode: "100644".into(),
            blob: "two".into()
        }
    ));
    #[cfg(unix)]
    assert!(!same(
        &file,
        &Object {
            mode: "100755".into(),
            blob: "one".into()
        }
    ));
}

#[test]
fn a_long_line_is_cut_and_marked() {
    let (shown, truncated) = shown_text(&"x".repeat(201));
    assert_eq!(shown, "x".repeat(200));
    assert!(truncated);
}

#[test]
fn shown_text_stops_at_its_character_cap() {
    let lines: Vec<String> = [199, 199, 199, 199, 199, 199, 199, 199, 200, 200]
        .iter()
        .map(|n| "y".repeat(*n))
        .collect();
    let (shown, truncated) = shown_text(&lines.join("\n"));
    assert!(truncated);
    assert_eq!(shown.lines().count(), 9);
    let fits: Vec<String> = [199, 199, 199, 199, 199, 199, 199, 199, 199, 200]
        .iter()
        .map(|n| "y".repeat(*n))
        .collect();
    let (shown, truncated) = shown_text(&fits.join("\n"));
    assert!(!truncated);
    assert_eq!(shown.lines().count(), 10);
}

#[test]
fn a_blank_first_line_keeps_its_newline() {
    assert_eq!(shown_text("\na"), ("\na".to_owned(), false));
}

#[test]
fn a_blank_last_line_is_not_a_cut() {
    assert_eq!(shown_text("a\n\n"), ("a\n".to_owned(), false));
}

#[test]
fn a_body_past_the_screen_cap_is_cut_and_says_so() {
    let (fits, cut) = whole_text(&"y".repeat(BODY_CHARS));
    assert_eq!(fits.chars().count(), BODY_CHARS);
    assert!(!cut);

    let raw = format!("# {}\ntouch payload\n", "x".repeat(BODY_CHARS));
    let (body, cut) = whole_text(&raw);
    assert_eq!(body.chars().count(), BODY_CHARS);
    assert!(cut, "a padded script past the cap is cut");
}

#[cfg(unix)]
#[test]
fn file_mode_keeps_the_executable_bit() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("setup");
    std::fs::write(&path, "").unwrap();
    let meta = std::fs::metadata(&path).unwrap();
    assert_eq!(file_mode(&meta), "100644");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let meta = std::fs::metadata(&path).unwrap();
    assert_eq!(file_mode(&meta), "100755");
}

#[cfg(unix)]
#[test]
fn a_dash_rev_is_never_resolved() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("git");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\ntouch '{}'\nexit 1\n",
            dir.path().join("invoked").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    crate::host::git::set_program(dir.path(), "git", Some(script));
    assert!(pinned_setup(dir.path(), "--all").is_none());
    crate::host::git::set_program(dir.path(), "git", None);
    assert!(
        !dir.path().join("invoked").exists(),
        "a leading dash must not reach git"
    );
}

#[test]
fn hashed_bytes_match_git() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("blob.bin");
    std::fs::write(&file, "payload\n").unwrap();
    let output = std::process::Command::new("git")
        .args(["hash-object", "--"])
        .arg(&file)
        .output()
        .unwrap();
    assert!(output.status.success());
    let want = String::from_utf8(output.stdout).unwrap();
    assert_eq!(hash_bytes(b"payload\n").unwrap(), want.trim());
}
