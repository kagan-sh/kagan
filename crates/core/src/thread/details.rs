use std::path::Path;

use gpui_kit::{AppContext as _, AsyncApp};
use kg_domain::{
    BaseBranch, DiffCommit, GitDetails, OpError, OpResult, ThreadDetails, ThreadId, ThreadRepo,
};

use crate::diff::Cache;
use crate::host::database::{Database, Result};
use crate::host::git::{current_branch, git};
use crate::workspace::missing;

const COMMITS: &str = "5";

/// Reads a thread's details off the window's thread. Nothing here fetches or writes to the repository.
pub(crate) async fn read(
    database: Database,
    cache: std::sync::Arc<Cache>,
    id: ThreadId,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let lookup = id.clone();
    let (thread, environment) = database
        .call(move |store| {
            let Some(thread) = store.thread(&lookup)? else {
                return Ok((None, None));
            };
            let environment = match &thread.environment_id {
                Some(id) => store.environment(id)?,
                None => None,
            };
            Ok((Some(thread), environment))
        })
        .await?;
    let thread = thread.ok_or_else(|| missing("thread", &id))?;
    let environment =
        environment.ok_or_else(|| OpError::Invalid("the thread has no folder".into()))?;
    let folder = environment.path;
    let hint = environment.base_branch;
    let root = folder.clone();
    let (git, repos) = cx
        .background_spawn(async move {
            let discovery = cache.discover(&root);
            if discovery.self_repo {
                (Some(git_details(&root, hint.as_deref())), Vec::new())
            } else {
                let repos = discovery
                    .repos
                    .into_iter()
                    .map(|repo| {
                        let branch = repo
                            .worktrees
                            .iter()
                            .find(|worktree| worktree.path == repo.path)
                            .or_else(|| repo.worktrees.first())
                            .and_then(|worktree| worktree.branch.clone());
                        ThreadRepo {
                            name: repo.name,
                            branch,
                        }
                    })
                    .collect();
                (None, repos)
            }
        })
        .await;
    Ok(OpResult::Details(ThreadDetails {
        folder,
        environment: environment.provider,
        program: thread.provider,
        git,
        repos,
    }))
}

fn safe_range(name: &str) -> Option<String> {
    (!name.starts_with('-')).then(|| format!("{name}...HEAD"))
}

#[cfg(test)]
#[path = "details_test.rs"]
mod tests;

fn git_details(root: &Path, hint: Option<&str>) -> GitDetails {
    let base = crate::diff::resolve_base(root, None, hint)
        .ok()
        .and_then(|name| {
            let range = safe_range(&name)?;
            let counts = git(
                root,
                &[
                    "rev-list",
                    "--left-right",
                    "--count",
                    "--end-of-options",
                    &range,
                    "--",
                ],
            )
            .ok()?;
            let mut counts = counts.split_whitespace().map(str::parse::<u32>);
            let (Some(Ok(behind)), Some(Ok(ahead))) = (counts.next(), counts.next()) else {
                return None;
            };
            Some(BaseBranch {
                name,
                ahead,
                behind,
            })
        });
    let commits = git(root, &["log", "-n", COMMITS, "--format=%h%x09%s"]).map_or_default(|text| {
        text.lines()
            .filter_map(|line| {
                let (rev, summary) = line.split_once('\t')?;
                Some(DiffCommit {
                    rev: rev.to_owned(),
                    summary: summary.to_owned(),
                })
            })
            .collect()
    });
    GitDetails {
        branch: current_branch(root),
        base,
        commits,
    }
}
