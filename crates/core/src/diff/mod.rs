use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kg_domain::{
    DiffFile, DiffFileView, DiffList, DiffOp, DiffQuery, DiffStatus, OpError, OpResult,
    RepoChanges, RepoNote,
};

use crate::host::database::{Database, Result};
use crate::runtime::Runtime;

mod git;
mod patch;
mod repos;
mod snapshot;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;

pub(crate) use repos::Discovery as RepoDiscovery;
pub(crate) use snapshot::resolve_base;

use git::{git, git_text};
pub(crate) use patch::parse_commits;
use patch::{commits, diff_file, diff_list};
use snapshot::{DiffError, Snapshot, ends, snapshot_key};

pub(super) const PATCH_LIMIT: usize = 1024 * 1024;
pub(super) const FILE_LIMIT: u64 = 1024 * 1024;

// Scopes kept at once. Past this the cache starts over, since git can rebuild every diff.
const MAX_ENTRIES: usize = 64;
// Bytes of cached file views kept across every scope. A scope of wide files is a patch view of
// each one, so the entry count alone does not bound the memory; past this it starts over too.
const MAX_BYTES: usize = 16 * 1024 * 1024;

struct Entry {
    left: String,
    right: String,
    list: Option<DiffList>,
    files: HashMap<String, DiffFileView>,
    bytes: usize,
}

pub(crate) struct Cache {
    inner: Mutex<CacheInner>,
    discoveries: repos::Discoveries,
}

#[derive(Default)]
struct CacheInner {
    entries: HashMap<String, Entry>,
    bytes: usize,
}

impl Cache {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(CacheInner::default()),
            discoveries: repos::Discoveries::new(),
        })
    }

    pub(crate) fn discover(&self, folder: &Path) -> RepoDiscovery {
        self.discoveries.discover(folder)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.inner.lock().map_or(0, |inner| inner.entries.len())
    }
}

pub(crate) async fn run(
    database: Database,
    cache: Arc<Cache>,
    op: DiffOp,
    runtime: &Runtime,
) -> Result<OpResult> {
    let (root, hint, op) = locate(database, op).await?;
    runtime
        .spawn_blocking(move || match op {
            DiffOp::List { query } => {
                changed(&cache, &root, hint.as_deref(), &query).map(OpResult::Diff)
            }
            DiffOp::Show { query, path } => {
                let root = shown_root(&cache, &root, &query);
                file(&cache, &root, hint.as_deref(), &query, &path).map(OpResult::DiffFile)
            }
            DiffOp::Commits { .. } => commits(&root).map(OpResult::Commits),
            DiffOp::Open { .. }
            | DiffOp::Annotate { .. }
            | DiffOp::Annotations { .. }
            | DiffOp::Clear { .. } => Err(OpError::Invalid("this diff op needs the window".into())),
        })
        .await
}

async fn locate(database: Database, op: DiffOp) -> Result<(PathBuf, Option<String>, DiffOp)> {
    let thread_id = match &op {
        DiffOp::List { query } | DiffOp::Show { query, .. } => &query.thread_id,
        DiffOp::Commits { thread_id } => thread_id,
        DiffOp::Open { .. }
        | DiffOp::Annotate { .. }
        | DiffOp::Annotations { .. }
        | DiffOp::Clear { .. } => {
            return Err(OpError::Invalid("this diff op needs the window".into()));
        }
    };
    let environment = crate::thread::ready_environment(&database, thread_id).await?;
    Ok((environment.path, environment.base_branch, op))
}

fn cached<T>(
    cache: &Cache,
    key: &str,
    left: &str,
    right: &str,
    f: impl FnOnce(&mut Entry) -> T,
) -> T {
    let mut guard = kg_process::lock(&cache.inner);
    if guard.entries.len() >= MAX_ENTRIES && !guard.entries.contains_key(key) {
        guard.entries.clear();
        guard.bytes = 0;
    }
    let (answer, before, after) = {
        let entry = guard
            .entries
            .entry(key.to_owned())
            .or_insert_with(|| Entry {
                left: left.to_owned(),
                right: right.to_owned(),
                list: None,
                files: HashMap::new(),
                bytes: 0,
            });
        if entry.left != left || entry.right != right {
            left.clone_into(&mut entry.left);
            right.clone_into(&mut entry.right);
            entry.list = None;
            entry.files.clear();
        }
        let before = entry.bytes;
        let answer = f(entry);
        entry.bytes = entry.files.values().map(view_bytes).sum();
        (answer, before, entry.bytes)
    };
    guard.bytes = guard.bytes - before + after;
    if guard.bytes > MAX_BYTES {
        guard.entries.clear();
        guard.bytes = 0;
    }
    answer
}

fn view_bytes(view: &DiffFileView) -> usize {
    view.file.as_ref().map_or(0, String::len)
        + view
            .hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .map(|line| line.text.len())
            .sum::<usize>()
}

fn changed(cache: &Cache, root: &Path, hint: Option<&str>, query: &DiffQuery) -> Result<DiffList> {
    let discovery = cache.discover(root);
    if discovery.self_repo {
        return files(cache, root, hint, query).map_err(OpError::from);
    }
    if discovery.repos.is_empty() {
        return Ok(DiffList {
            files: Vec::new(),
            added: 0,
            removed: 0,
            base: None,
            repository: false,
            repos: Vec::new(),
        });
    }
    let mut sections = Vec::new();
    for repo in discovery.repos {
        if let Some(section) = repo_changes(cache, root, repo, hint, query) {
            sections.push(section);
        }
    }
    if sections.is_empty() {
        return Ok(DiffList {
            files: Vec::new(),
            added: 0,
            removed: 0,
            base: None,
            repository: false,
            repos: Vec::new(),
        });
    }
    Ok(DiffList {
        files: Vec::new(),
        added: 0,
        removed: 0,
        base: None,
        repository: true,
        repos: sections,
    })
}

fn repo_changes(
    cache: &Cache,
    root: &Path,
    repo: repos::DiscoveredRepo,
    hint: Option<&str>,
    query: &DiffQuery,
) -> Option<RepoChanges> {
    let worktrees = repo.worktrees;
    let worktree = repos::chosen(&worktrees, &query.worktrees)
        .or_else(|| repos::default_worktree(&worktrees, &repo.path))
        .unwrap_or_else(|| repo.path.clone());
    if !repo.path.is_dir() || !worktree.is_dir() {
        cache.discoveries.invalidate(root);
        return None;
    }
    let (files, added, removed, base, note) = match files(cache, &worktree, hint, query) {
        Ok(listed) => (
            listed.files,
            listed.added,
            listed.removed,
            listed.base,
            None,
        ),
        Err(_) if !worktree.is_dir() => {
            cache.discoveries.invalidate(root);
            return None;
        }
        Err(error) => (Vec::new(), 0, 0, None, Some(repo_note(error))),
    };
    Some(RepoChanges {
        name: repo.name,
        worktree,
        worktrees,
        files,
        added,
        removed,
        base,
        note,
    })
}

fn repo_note(error: DiffError) -> RepoNote {
    match error {
        DiffError::NoBase => RepoNote::NoBase,
        DiffError::Failed(error) => RepoNote::Failed(error.to_string()),
    }
}

fn shown_root(cache: &Cache, root: &Path, query: &DiffQuery) -> PathBuf {
    let discovery = cache.discover(root);
    if discovery.self_repo {
        return root.to_path_buf();
    }
    discovery
        .repos
        .into_iter()
        .find_map(|repo| repos::chosen(&repo.worktrees, &query.worktrees))
        .unwrap_or_else(|| root.to_path_buf())
}

fn files(
    cache: &Cache,
    root: &Path,
    hint: Option<&str>,
    query: &DiffQuery,
) -> std::result::Result<DiffList, DiffError> {
    let (left, right, base) = ends(root, hint, query)?;
    listed(cache, root, &cache_key(root, query), &left, &right, base).map_err(DiffError::from)
}

fn listed(
    cache: &Cache,
    root: &Path,
    key: &str,
    left: &Snapshot,
    right: &Snapshot,
    base: Option<String>,
) -> Result<DiffList> {
    let left_key = snapshot_key(left);
    let right_key = snapshot_key(right);
    if let Some(hit) = cached(cache, key, &left_key, &right_key, |entry| {
        entry.list.clone()
    }) {
        return Ok(hit);
    }
    let mut list = diff_list(root, &left.tree, &right.tree, base)?;
    for (path, skipped) in &right.skipped {
        list.files.retain(|file| &file.path != path);
        if left.skipped.get(path) == Some(skipped) {
            continue;
        }
        let existed = left.skipped.contains_key(path)
            || git(
                root,
                &["cat-file", "-e", &format!("{}:{path}", left.tree)],
                None,
            )?
            .code
                == 0;
        list.files.push(DiffFile {
            path: path.clone(),
            old_path: None,
            added: 0,
            removed: 0,
            binary: skipped.binary,
            status: if existed {
                DiffStatus::Modified
            } else {
                DiffStatus::Added
            },
        });
    }
    for (path, skipped) in &left.skipped {
        if !right.skipped.contains_key(path) && !list.files.iter().any(|file| &file.path == path) {
            list.files.push(DiffFile {
                path: path.clone(),
                old_path: None,
                added: 0,
                removed: 0,
                binary: skipped.binary,
                status: DiffStatus::Deleted,
            });
        }
    }
    list.files.sort_by(|left, right| left.path.cmp(&right.path));
    list.added = list
        .files
        .iter()
        .map(|file| file.added)
        .fold(0, u32::saturating_add);
    list.removed = list
        .files
        .iter()
        .map(|file| file.removed)
        .fold(0, u32::saturating_add);
    cached(cache, key, &left_key, &right_key, |entry| {
        entry.list = Some(list.clone());
    });
    Ok(list)
}

fn file(
    cache: &Cache,
    root: &Path,
    hint: Option<&str>,
    query: &DiffQuery,
    path: &str,
) -> Result<DiffFileView> {
    if Path::new(path).is_absolute()
        || Path::new(path)
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return Err(OpError::Invalid(
            "the diff path must be inside the repository".into(),
        ));
    }
    if !crate::host::git::is_repository(root) {
        return Ok(DiffFileView::empty(path));
    }
    let (left, right, base) = ends(root, hint, query)?;
    if let Some(skipped) = right.skipped.get(path).or_else(|| left.skipped.get(path)) {
        let revision = file_revision(root, &left, &right, path, path)?;
        return Ok(DiffFileView {
            revision,
            binary: skipped.binary,
            too_large: skipped.too_large,
            ..DiffFileView::empty(path)
        });
    }
    let key = cache_key(root, query);
    let left_key = snapshot_key(&left);
    let right_key = snapshot_key(&right);
    if let Some(hit) = cached(cache, &key, &left_key, &right_key, |entry| {
        entry.files.get(path).cloned()
    }) {
        return Ok(hit);
    }
    let list = listed(cache, root, &key, &left, &right, base)?;
    let old = list
        .files
        .iter()
        .find(|file| file.path == path)
        .and_then(|file| file.old_path.as_deref());
    let revision = file_revision(root, &left, &right, old.unwrap_or(path), path)?;
    let mut view = diff_file(root, &left.tree, &right.tree, path, old)?;
    view.revision = revision;
    cached(cache, &key, &left_key, &right_key, |entry| {
        entry.files.insert(path.to_owned(), view.clone());
    });
    Ok(view)
}

fn file_revision(
    root: &Path,
    left: &Snapshot,
    right: &Snapshot,
    old: &str,
    path: &str,
) -> Result<String> {
    fn side(root: &Path, snapshot: &Snapshot, path: &str) -> Result<String> {
        if let Some(skipped) = snapshot.skipped.get(path) {
            return Ok(format!("skipped:{}:{}", skipped.object, skipped.bytes));
        }
        git_text(
            root,
            &["--literal-pathspecs", "ls-tree", &snapshot.tree, "--", path],
            None,
        )
    }
    Ok(format!(
        "{}\n{}",
        side(root, left, old)?,
        side(root, right, path)?
    ))
}
fn cache_key(root: &Path, query: &DiffQuery) -> String {
    format!(
        "{}|{:?}|{}|{}|{}",
        root.display(),
        query.scope,
        query.base.as_deref().unwrap_or(""),
        query.rev.as_deref().unwrap_or(""),
        query.thread_id
    )
}
