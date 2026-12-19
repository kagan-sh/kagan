use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use kg_domain::RepoWorktree;

use crate::host::git::{current_branch, git, is_repository};

#[cfg(test)]
#[path = "repos_test.rs"]
mod tests;

const DISCOVERY_TTL: Duration = Duration::from_secs(30);
pub(super) const MAX_DISCOVERIES: usize = 64;

pub(crate) struct FoundRepo {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
}

#[derive(Clone)]
pub(crate) struct DiscoveredRepo {
    pub(crate) name: String,
    pub(crate) path: PathBuf,
    pub(crate) worktrees: Vec<RepoWorktree>,
}

#[derive(Clone)]
pub(crate) struct Discovery {
    pub(crate) self_repo: bool,
    pub(crate) repos: Vec<DiscoveredRepo>,
}

struct CachedDiscovery {
    stamp: Option<SystemTime>,
    checked: Instant,
    discovery: Discovery,
}

pub(crate) struct Discoveries {
    entries: Mutex<HashMap<PathBuf, CachedDiscovery>>,
    #[cfg(test)]
    loads: std::sync::atomic::AtomicUsize,
}

impl Discoveries {
    pub(crate) fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            #[cfg(test)]
            loads: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    pub(crate) fn discover(&self, folder: &Path) -> Discovery {
        let stamp = std::fs::metadata(folder)
            .and_then(|meta| meta.modified())
            .ok();
        {
            let entries = self
                .entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(entry) = entries.get(folder)
                && entry.stamp == stamp
                && entry.checked.elapsed() < DISCOVERY_TTL
            {
                return entry.discovery.clone();
            }
        }
        let found = repositories(folder);
        let self_repo = found.len() == 1 && found[0].path == folder;
        let repos = if self_repo {
            Vec::new()
        } else {
            found
                .into_iter()
                .map(|repo| DiscoveredRepo {
                    worktrees: worktrees(&repo.path),
                    name: repo.name,
                    path: repo.path,
                })
                .collect()
        };
        let discovery = Discovery { self_repo, repos };
        #[cfg(test)]
        self.loads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if entries.len() >= MAX_DISCOVERIES && !entries.contains_key(folder) {
            entries.clear();
        }
        entries.insert(
            folder.to_path_buf(),
            CachedDiscovery {
                stamp,
                checked: Instant::now(),
                discovery: discovery.clone(),
            },
        );
        discovery
    }

    pub(crate) fn invalidate(&self, folder: &Path) {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(folder);
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    #[cfg(test)]
    pub(crate) fn loads(&self) -> usize {
        self.loads.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(crate) fn expire(&self) {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let past = DISCOVERY_TTL + Duration::from_secs(1);
        for entry in entries.values_mut() {
            entry.checked = Instant::now()
                .checked_sub(past)
                .unwrap_or_else(Instant::now);
        }
    }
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
            path: canonical(&path),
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
        found.push(RepoWorktree {
            path: canonical(&path),
            branch: if detached { None } else { branch },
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
        let wanted = canonical(wanted);
        worktrees
            .iter()
            .find(|worktree| canonical(&worktree.path) == wanted)
            .map(|worktree| worktree.path.clone())
    })
}

pub(crate) fn default_worktree(worktrees: &[RepoWorktree], repo: &Path) -> Option<PathBuf> {
    let wanted = canonical(repo);
    worktrees
        .iter()
        .find(|worktree| canonical(&worktree.path) == wanted)
        .or_else(|| worktrees.first())
        .map(|worktree| worktree.path.clone())
}

fn canonical(path: &Path) -> PathBuf {
    dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn fallback(repo: &Path) -> Vec<RepoWorktree> {
    vec![RepoWorktree {
        path: canonical(repo),
        branch: current_branch(repo),
    }]
}

fn folder_name(folder: &Path) -> String {
    folder.file_name().map_or_else(
        || folder.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
