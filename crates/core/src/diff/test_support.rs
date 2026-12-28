#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: std::process::Command call sites are cleaned up in W1 and W2"
)]
use std::fs;
use std::path::Path;
use std::process::Command;

pub(super) fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .status()
        .expect("git");
    assert!(status.success(), "{args:?}");
}

pub(super) fn commit_file(root: &Path, name: &str, body: &str) {
    fs::write(root.join(name), body).expect("write");
    git(root, &["add", "--", name]);
    git(root, &["commit", "-qm", name]);
}
