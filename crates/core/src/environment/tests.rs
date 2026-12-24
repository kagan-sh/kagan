use super::*;
#[cfg(unix)]
use crate::environment::provision::branch_free;

#[test]
fn slugs_are_safe_and_bounded() {
    assert_eq!(slug("Fix/Login: A\\B?", "env_id"), "fix-login--a-b");
    assert_eq!(slug("../", "env_id"), "env_id");
    assert_eq!(slug("CON", "env_id"), "env_id");
    assert_eq!(slug(&"A".repeat(100), "env_id").len(), 80);
}

#[test]
fn paths_skip_existing_and_taken_folders() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes");
    std::fs::create_dir(&path).unwrap();
    assert_eq!(
        available_path(&path, &[dir.path().join("notes-2")]),
        dir.path().join("notes-3")
    );
}

#[cfg(unix)]
#[test]
fn a_fatal_git_failure_is_not_a_taken_branch() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("git");
    std::fs::write(&script, "#!/bin/sh\necho 'fatal: nope' >&2\nexit 128\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    crate::host::git::set_program(dir.path(), "git", Some(script));
    let result = branch_free(dir.path(), "x");
    crate::host::git::set_program(dir.path(), "git", None);
    assert!(result.unwrap_err().to_string().contains("fatal: nope"));
}

#[cfg(unix)]
#[test]
fn a_silent_git_failure_is_named_by_its_code() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("git");
    std::fs::write(&script, "#!/bin/sh\nexit 2\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    crate::host::git::set_program(dir.path(), "git", Some(script));
    let result = branch_free(dir.path(), "x");
    crate::host::git::set_program(dir.path(), "git", None);
    assert!(result.unwrap_err().to_string().contains("git failed (2)"));
}
