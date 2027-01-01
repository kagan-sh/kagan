use crate::receipt::WorktreeState;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const GIT_HOOK_ENV: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_PREFIX",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_QUARANTINE_PATH",
    "GIT_NAMESPACE",
];

fn git_command(cwd: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(cwd);
    for key in GIT_HOOK_ENV {
        cmd.env_remove(key);
    }
    cmd
}

fn git_stdout(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let output = git_command(cwd)
        .args(args)
        .output()
        .map_err(|err| format!("failed to run git {}: {err}", args.join(" ")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!("git {} failed", args.join(" "))
        } else {
            format!("git {} failed: {detail}", args.join(" "))
        });
    }
    String::from_utf8(output.stdout)
        .map_err(|err| format!("git {} emitted non-UTF-8 output: {err}", args.join(" ")))
}

fn git_nul_paths(cwd: &Path, args: &[&str]) -> Result<Vec<String>, String> {
    let raw = git_stdout(cwd, args)?;
    Ok(raw
        .split('\0')
        .filter(|entry| !entry.is_empty())
        .map(|entry| entry.replace('\\', "/"))
        .collect())
}

pub(crate) fn is_hex_sha40(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(crate) fn repo_root(start: &Path) -> Result<PathBuf, String> {
    let top = git_stdout(start, &["rev-parse", "--show-toplevel"])?;
    let trimmed = top.trim();
    if trimmed.is_empty() {
        return Err("git rev-parse --show-toplevel returned empty output".to_string());
    }
    Ok(PathBuf::from(trimmed))
}

pub(crate) fn git_dir(repo_root: &Path) -> Result<PathBuf, String> {
    let raw = git_stdout(repo_root, &["rev-parse", "--git-dir"])?;
    let path = PathBuf::from(raw.trim());
    Ok(if path.is_absolute() {
        path
    } else {
        repo_root.join(path)
    })
}

pub(crate) fn git_common_dir(repo_root: &Path) -> Result<PathBuf, String> {
    let raw = git_stdout(repo_root, &["rev-parse", "--git-common-dir"])?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("git rev-parse --git-common-dir returned empty output".to_string());
    }
    let path = PathBuf::from(trimmed);
    Ok(if path.is_absolute() {
        path
    } else {
        repo_root.join(path)
    })
}

pub(crate) fn resolve_head(repo_root: &Path) -> Result<String, String> {
    let sha = git_stdout(repo_root, &["rev-parse", "--verify", "HEAD"])?;
    let trimmed = sha.trim();
    if !is_hex_sha40(trimmed) {
        return Err(format!("HEAD did not resolve to a 40-hex SHA: {trimmed}"));
    }
    Ok(trimmed.to_string())
}

pub(crate) fn resolve_merge_base(repo_root: &Path, base_ref: &str) -> Result<String, String> {
    let commit_spec = format!("{base_ref}^{{commit}}");
    let verified = git_stdout(
        repo_root,
        &["rev-parse", "--verify", "--quiet", &commit_spec],
    )
    .map_err(|_| format!("base ref '{base_ref}' is not a commit; fetch it or pass --base <ref>"))?;
    let base_sha = verified.trim();
    if !is_hex_sha40(base_sha) {
        return Err(format!(
            "base ref '{base_ref}' did not resolve to a 40-hex SHA"
        ));
    }
    if let Ok(mb) = git_stdout(repo_root, &["merge-base", base_sha, "HEAD"]) {
        let trimmed = mb.trim();
        if is_hex_sha40(trimmed) {
            return Ok(trimmed.to_string());
        }
    }
    Ok(base_sha.to_string())
}

pub(crate) fn worktree_state(repo_root: &Path) -> Result<WorktreeState, String> {
    let status = git_stdout(
        repo_root,
        &["status", "--porcelain", "--untracked-files=normal"],
    )?;
    if status.trim().is_empty() {
        Ok(WorktreeState::Clean)
    } else {
        Ok(WorktreeState::Dirty)
    }
}

pub(crate) fn changed_files(
    repo_root: &Path,
    merge_base: &str,
) -> Result<BTreeSet<String>, String> {
    let mut files = BTreeSet::new();
    for args in [
        &["diff", "--name-only", "-z", merge_base, "HEAD"][..],
        &["diff", "--name-only", "-z"][..],
        &["diff", "--cached", "--name-only", "-z"][..],
        &["ls-files", "--others", "--exclude-standard", "-z"][..],
    ] {
        files.extend(git_nul_paths(repo_root, args)?);
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_lowercase_40_hex_shas() {
        let valid: String = std::iter::repeat_n('a', 40).collect();
        let upper: String = std::iter::repeat_n('A', 40).collect();
        let short: String = std::iter::repeat_n('a', 39).collect();
        let non_hex = format!("{}g", "0".repeat(39));
        assert!(is_hex_sha40(&valid));
        assert!(!is_hex_sha40(&upper));
        assert!(!is_hex_sha40(&short));
        assert!(!is_hex_sha40(&non_hex));
    }

    #[test]
    fn resolves_common_dir_for_main_and_linked_worktrees() {
        use std::fs;
        use tempfile::TempDir;

        let dir = TempDir::new().unwrap();
        let main = dir.path().join("main");
        fs::create_dir_all(&main).unwrap();
        assert!(
            git_command(&main)
                .args(["init", "-q"])
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(git_common_dir(&main).unwrap(), main.join(".git"));

        assert!(
            git_command(&main)
                .args([
                    "-c",
                    "user.name=test",
                    "-c",
                    "user.email=test@example.com",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "init",
                ])
                .status()
                .unwrap()
                .success()
        );
        let linked = dir.path().join("linked");
        assert!(
            git_command(&main)
                .arg("worktree")
                .arg("add")
                .arg("-q")
                .arg("-b")
                .arg("slot-test")
                .arg(&linked)
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(
            fs::canonicalize(git_common_dir(&linked).unwrap()).unwrap(),
            fs::canonicalize(main.join(".git")).unwrap()
        );
    }
}
