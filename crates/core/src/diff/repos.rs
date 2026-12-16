use std::path::{Path, PathBuf};

use kg_domain::RepoWorktree;

use crate::host::git::{current_branch, git, is_repository};

#[cfg(test)]
#[path = "repos_test.rs"]
mod tests;

pub(crate) struct FoundRepo {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

pub(crate) fn repositories(folder: &Path) -> Vec<FoundRepo> {
    if is_repository(folder) {
        return vec![FoundRepo {
            name: folder_name(folder),
            path: folder.to_path_buf(),
        }];
    }
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() || !is_repository(&path) {
            continue;
        }
        found.push(FoundRepo {
            name: name.into_owned(),
            path: std::fs::canonicalize(&path).unwrap_or(path),
        });
    }
    found.sort_by(|left, right| left.name.cmp(&right.name));
    found
}

pub(crate) fn worktrees(repo: &Path) -> Vec<RepoWorktree> {
    let Ok(listed) = git(repo, &["worktree", "list", "--porcelain"]) else {
        return fallback(repo);
    };
    let mut found = Vec::new();
    for block in listed.split("\n\n") {
        let mut path = None;
        let mut branch = None;
        let mut detached = false;
        let mut bare = false;
        for line in block.lines() {
            if let Some(value) = line.strip_prefix("worktree ") {
                path = Some(PathBuf::from(value));
            } else if let Some(value) = line.strip_prefix("branch ") {
                branch = Some(
                    value
                        .strip_prefix("refs/heads/")
                        .unwrap_or(value)
                        .to_owned(),
                );
            } else if line == "detached" {
                detached = true;
            } else if line == "bare" {
                bare = true;
            }
        }
        if bare {
            continue;
        }
        let Some(path) = path else {
            continue;
        };
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        found.push(RepoWorktree {
            path,
            branch: if detached { None } else { branch },
            main: found.is_empty(),
        });
    }
    if found.is_empty() {
        fallback(repo)
    } else {
        found
    }
}

pub(crate) fn chosen(worktrees: &[RepoWorktree], requested: &[PathBuf]) -> Option<PathBuf> {
    requested.iter().find_map(|wanted| {
        let wanted = std::fs::canonicalize(wanted).unwrap_or_else(|_| wanted.clone());
        worktrees
            .iter()
            .find(|worktree| {
                std::fs::canonicalize(&worktree.path).unwrap_or_else(|_| worktree.path.clone())
                    == wanted
            })
            .map(|worktree| worktree.path.clone())
    })
}

fn fallback(repo: &Path) -> Vec<RepoWorktree> {
    let path = std::fs::canonicalize(repo).unwrap_or_else(|_| repo.to_path_buf());
    vec![RepoWorktree {
        path,
        branch: current_branch(repo),
        main: true,
    }]
}

fn folder_name(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || folder.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
