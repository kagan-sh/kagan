#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::path::Path;
use std::process::Command;

use super::repositories;

fn init(path: &Path) {
    std::fs::create_dir_all(path).unwrap();
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["init", "-q", "-b", "main"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_folder_that_is_a_repository_lists_itself() {
    let dir = tempfile::tempdir().unwrap();
    init(dir.path());
    let found = repositories(dir.path());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, dir.path());
    assert_eq!(
        found[0].name,
        dir.path().file_name().unwrap().to_string_lossy()
    );
}

#[test]
fn a_project_folder_lists_only_direct_visible_repositories() {
    let dir = tempfile::tempdir().unwrap();
    init(&dir.path().join("api"));
    init(&dir.path().join("docs"));
    init(&dir.path().join(".hidden"));
    std::fs::create_dir(dir.path().join("plain")).unwrap();
    init(&dir.path().join("plain").join("nested"));
    let found = repositories(dir.path());
    let names: Vec<&str> = found.iter().map(|repo| repo.name.as_str()).collect();
    assert_eq!(names, ["api", "docs"]);
    assert_eq!(
        found[0].path,
        dunce::canonicalize(dir.path().join("api")).unwrap()
    );
    assert_eq!(
        found[1].path,
        dunce::canonicalize(dir.path().join("docs")).unwrap()
    );
}
