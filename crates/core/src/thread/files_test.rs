#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::path::Path;

fn git(root: &Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "user.name=Kagan",
            "-c",
            "user.email=kagan@example.com",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_list_holds_tracked_and_untracked_files_and_not_ignored_ones() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "--quiet"]);
    std::fs::write(root.join(".gitignore"), "secret.txt\n").unwrap();
    std::fs::write(root.join("tracked.rs"), "fn main() {}\n").unwrap();
    git(root, &["add", ".gitignore", "tracked.rs"]);
    git(root, &["commit", "--quiet", "-m", "first"]);
    std::fs::write(root.join("new.rs"), "").unwrap();
    std::fs::write(root.join("secret.txt"), "").unwrap();

    assert_eq!(
        super::paths(root),
        vec![
            std::path::PathBuf::from(".gitignore"),
            std::path::PathBuf::from("new.rs"),
            std::path::PathBuf::from("tracked.rs"),
        ]
    );
}

#[test]
fn a_folder_that_is_not_a_repository_offers_no_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("loose.rs"), "").unwrap();
    assert!(super::paths(dir.path()).is_empty());
}
