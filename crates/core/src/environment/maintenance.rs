use std::path::{Path, PathBuf};

use kg_domain::{
    Environment, EnvironmentId, EnvironmentProvider as Provider, EnvironmentStatus, EventKind,
    NoticeSeverity, OpError,
};

use crate::common::missing;
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

use super::sweep::GRACE;
use super::{REMOVE_LIMIT, git, git_within, personal, script};

pub(crate) struct Retirement {
    pub(crate) environment: Environment,
    pub(crate) project: PathBuf,
    pub(super) claim: Option<Removing>,
}

impl Retirement {
    pub(crate) fn new(environment: Environment, project: PathBuf) -> Self {
        Self {
            environment,
            project,
            claim: None,
        }
    }

    pub(super) fn claimed(environment: Environment, project: PathBuf, claim: Removing) -> Self {
        Self {
            environment,
            project,
            claim: Some(claim),
        }
    }
}

pub(crate) struct Removing {
    handle: WorkspaceHandle,
    ids: Vec<EnvironmentId>,
}

impl Removing {
    pub(crate) fn take(handle: &WorkspaceHandle, id: EnvironmentId) -> Result<Self> {
        Self::take_all(handle, [id])
    }

    pub(crate) fn take_all(
        handle: &WorkspaceHandle,
        ids: impl IntoIterator<Item = EnvironmentId>,
    ) -> Result<Self> {
        let ids: Vec<_> = ids.into_iter().collect();
        Self::try_take_all(handle, ids)?
            .ok_or_else(|| OpError::Invalid("environment is busy; try again later".into()))
    }

    fn try_take(handle: &WorkspaceHandle, id: EnvironmentId) -> Result<Option<Self>> {
        Self::try_take_all(handle, vec![id])
    }

    fn try_take_all(handle: &WorkspaceHandle, ids: Vec<EnvironmentId>) -> Result<Option<Self>> {
        let claimed = handle.update(|workspace, _| {
            if ids.iter().any(|id| workspace.removing.contains(id)) {
                return false;
            }
            workspace.removing.extend(ids.iter().cloned());
            true
        })?;
        Ok(claimed.then(|| Self::hold_all(handle, ids)))
    }

    pub(crate) fn hold(handle: &WorkspaceHandle, id: EnvironmentId) -> Self {
        Self::hold_all(handle, vec![id])
    }

    fn hold_all(handle: &WorkspaceHandle, ids: Vec<EnvironmentId>) -> Self {
        Self {
            handle: handle.clone(),
            ids,
        }
    }
}

impl Drop for Removing {
    fn drop(&mut self) {
        let _ = self.handle.update(|workspace, _| {
            for id in &self.ids {
                workspace.removing.remove(id);
            }
        });
    }
}

// Called once at startup for unreleased saved screens; later sweeps delete only what they release.
pub(crate) async fn drop_expired_screens(handle: &WorkspaceHandle) -> Result<()> {
    let database = handle.database()?;
    let archived_before = handle.time()?.0.saturating_sub(GRACE);
    database
        .call(move |store| store.delete_archived_screens(archived_before))
        .await
}

pub(crate) async fn remove_again(
    handle: &WorkspaceHandle,
    id: EnvironmentId,
) -> Result<kg_domain::OpResult> {
    let _removing = Removing::take(handle, id.clone())?;
    let database = handle.database()?;
    let lookup = id.clone();
    let found = database
        .call(move |store| {
            let environment = store.environment(&lookup)?;
            let project = environment
                .as_ref()
                .map(|environment| store.project(&environment.project_id))
                .transpose()?;
            Ok((environment, project.flatten()))
        })
        .await?;
    let Some(mut environment) = found.0 else {
        return Err(missing("environment", &id));
    };
    let Some(project) = found.1 else {
        return Err(missing("project", &environment.project_id));
    };
    if environment.provider != Provider::Worktree
        || environment.status != EnvironmentStatus::Error
        || environment.error.is_none()
    {
        if environment.provider == Provider::Worktree
            && (environment.status == EnvironmentStatus::Destroyed || !environment.path.exists())
        {
            return Ok(kg_domain::OpResult::Done);
        }
        return Err(OpError::Invalid(
            "this worktree is not waiting to be removed".into(),
        ));
    }
    environment.status = EnvironmentStatus::Destroyed;
    environment.retire_at = None;
    let environment = database.put_environment(environment).await?;
    let (outcome, refusal) = remove_folder(
        handle,
        Retirement::new(environment.clone(), project.path),
        RETRY,
    )
    .await;
    let result = finish_removal(handle, environment, outcome, refusal.as_deref()).await?;
    handle.refresh().await?;
    if let Some(reason) = refusal {
        return Err(OpError::Failed(reason));
    }
    Ok(result)
}

pub(crate) fn remove(handle: &WorkspaceHandle, retirements: Vec<Retirement>) -> Result<()> {
    for mut retirement in retirements {
        let environment = retirement.environment.clone();
        let removing = match retirement.claim.take() {
            Some(claim) => claim,
            None => match Removing::try_take(handle, environment.id.clone())? {
                Some(claim) => claim,
                None => continue,
            },
        };
        handle
            .spawn(move |handle| async move {
                handle.hold(crate::workspace::Hold::Removal).await;
                let (outcome, refusal) = remove_folder(&handle, retirement, RETRY).await;
                let submitted = handle.update(|workspace, _| {
                    workspace.submit(crate::workspace::Request::RemovalDone {
                        environment,
                        outcome,
                        refusal,
                    })
                });
                if let Ok(submitted) = submitted
                    && let Err(error) = submitted.await
                {
                    crate::log::error(format_args!("could not record a folder removal: {error}"));
                }
                drop(removing);
                if let Err(error) = handle.refresh().await {
                    crate::log::error(format_args!(
                        "could not refresh after a folder removal: {error}"
                    ));
                }
            })
            .detach();
    }
    Ok(())
}

pub(crate) async fn remove_folder(
    handle: &WorkspaceHandle,
    retirement: Retirement,
    next: &str,
) -> (Result<()>, Option<String>) {
    let Retirement {
        environment,
        project,
        ..
    } = retirement;
    let next = next.to_owned();
    let data_dir = match handle.update(|workspace, _| workspace.data_dir.clone()) {
        Ok(data_dir) => data_dir,
        Err(error) => {
            let refusal = error.to_string();
            return (Err(error), Some(refusal));
        }
    };
    let Environment {
        id,
        project_id,
        provider,
        path,
        base_branch: base,
        ..
    } = environment;
    // A variables file that cannot be read must not block a removal, so the teardown runs without them.
    let variables = crate::host::variables::for_project(&data_dir, &project_id).unwrap_or_default();
    let consent = {
        let key = script::consent_key(&project_id);
        match handle.database() {
            Ok(database) => database
                .call(move |store| store.setting(&key))
                .await
                .ok()
                .flatten()
                .and_then(|value| serde_json::from_value(value).ok()),
            Err(_) => None,
        }
    };
    let (outcome, refusal, notices) = crate::blocking::off_thread(move || {
        let mut notices = Vec::new();
        let outcome = match provider {
            Provider::Personal if path.exists() => personal::remove(&path).map_err(OpError::from),
            Provider::Worktree if path.exists() => {
                // A teardown failure still attempts removal, and never with --force.
                if let Ok(found) =
                    script::teardown(&path, base.as_deref(), consent.as_ref(), &variables)
                {
                    notices = found;
                }
                if registered(&project, &path) {
                    match remove_worktree(&project, &path) {
                        Err(error) if stale(&error) => forgotten(&project, &path, &mut notices),
                        outcome => outcome,
                    }
                } else {
                    forgotten(&project, &path, &mut notices)
                }
            }
            Provider::Project | Provider::Personal | Provider::Worktree => Ok(()),
        };
        let refusal = outcome
            .as_ref()
            .err()
            .map(|error| removal_refusal(&path, error, &next));
        (outcome, refusal, notices)
    })
    .await;
    if !notices.is_empty() {
        tell_removal(handle, &id, notices).await;
    }
    (outcome, refusal)
}

fn remove_worktree(project: &Path, path: &Path) -> Result<()> {
    if !path.join(".git").exists() {
        git(project, &["worktree", "repair"], None, None)?;
    }
    let remove = || {
        git_within(
            project,
            &["worktree", "remove"],
            Some(path),
            None,
            REMOVE_LIMIT,
        )
    };
    match remove() {
        Err(error) if dirty(&error) => {
            let missing =
                crate::host::git::git_within(path, &["ls-files", "-d", "-z"], REMOVE_LIMIT)?;
            if missing.is_empty() {
                return Err(error);
            }
            let _ = crate::host::git::git_within(path, &["checkout-index", "-a"], REMOVE_LIMIT);
            match remove() {
                Err(error) => {
                    if let Ok(changed) =
                        crate::host::git::git_within(path, &["ls-files", "-m", "-z"], REMOVE_LIMIT)
                    {
                        let changed: std::collections::BTreeSet<_> =
                            changed.split_terminator('\0').collect();
                        for name in missing
                            .split_terminator('\0')
                            .filter(|name| !changed.contains(name))
                        {
                            let _ = std::fs::remove_file(path.join(name));
                        }
                    }
                    Err(error)
                }
                other => other,
            }
        }
        other => other,
    }
}

fn dirty(error: &OpError) -> bool {
    error.to_string().contains("modified or untracked")
}

fn is_missing(line: &str) -> bool {
    line.starts_with(" D ")
}

// When git cannot say, the folder counts as registered, so `git worktree remove` answers as it did.
fn registered(project: &Path, folder: &Path) -> bool {
    let Ok(listed) = crate::host::git::git(project, &["worktree", "list", "--porcelain"]) else {
        return true;
    };
    let folder = canonical(folder);
    listed
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .any(|line| canonical(Path::new(line)) == folder)
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

// A record that outlives its folder fails remove while list still names it; prune drops it.
fn stale(error: &OpError) -> bool {
    error.to_string().contains(NOT_A_WORKTREE)
}

// Git's record is gone and the folder stayed, so the folder is all that is left. It goes only when
// every entry is a tool's dot-directory (git's own `.git` pointer aside); anything else stays, and the
// thread is told which folder it kept, so the removal finishes instead of retrying forever.
fn forgotten(project: &Path, folder: &Path, notices: &mut Vec<String>) -> Result<()> {
    // Best effort: a stale record that prune cannot drop does not keep the folder.
    let _ = git(project, &["worktree", "prune"], None, None);
    let entries = std::fs::read_dir(folder)
        .map_err(OpError::from)?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(OpError::from)?;
    if entries.iter().all(is_tool_leftover) {
        std::fs::remove_dir_all(folder).map_err(OpError::from)?;
    } else {
        notices.push(format!(
            "kept {}: git no longer lists it as a worktree, and it holds files",
            folder.display()
        ));
    }
    Ok(())
}

fn is_tool_leftover(entry: &std::fs::DirEntry) -> bool {
    let name = entry.file_name();
    let kind = entry.file_type();
    if name == ".git" {
        return kind.as_ref().is_ok_and(std::fs::FileType::is_file);
    }
    name.to_string_lossy().starts_with('.') && kind.as_ref().is_ok_and(std::fs::FileType::is_dir)
}

async fn tell_removal(handle: &WorkspaceHandle, id: &EnvironmentId, notices: Vec<String>) {
    let Ok(database) = handle.database() else {
        return;
    };
    let lookup = id.clone();
    let Ok(thread) = database
        .call(move |store| {
            Ok(store
                .all_threads()?
                .into_iter()
                .find(|thread| thread.environment_id.as_ref() == Some(&lookup))
                .map(|thread| thread.id))
        })
        .await
    else {
        return;
    };
    let Some(thread) = thread else {
        return;
    };
    let kinds = notices
        .into_iter()
        .map(|text| EventKind::Notice {
            severity: NoticeSeverity::Warning,
            text,
        })
        .collect();
    if let Err(error) = handle.events(thread, kinds).await {
        crate::log::error(format_args!("could not record the removal notice: {error}"));
    }
}

pub(crate) async fn finish_removal(
    handle: &WorkspaceHandle,
    mut environment: Environment,
    outcome: Result<()>,
    refusal: Option<&str>,
) -> Result<kg_domain::OpResult> {
    let id = environment.id.clone();
    let database = handle.database()?;
    if let Err(error) = &outcome {
        let reason = refusal.map_or_else(|| error.to_string(), str::to_owned);
        let notice = reason.clone();
        tell_removal(handle, &id, vec![notice]).await;
        database
            .call(move |store| {
                let Some(current) = store.environment(&id)? else {
                    return Ok(());
                };
                if current.status != EnvironmentStatus::Destroyed {
                    return Ok(());
                }
                environment.status = EnvironmentStatus::Error;
                environment.retire_at = None;
                environment.error = Some(reason);
                store.put_environment(&environment)
            })
            .await?;
    } else if environment.error.is_some() {
        database
            .call(move |store| {
                let Some(mut current) = store.environment(&id)? else {
                    return Ok(());
                };
                current.status = EnvironmentStatus::Destroyed;
                current.error = None;
                current.retire_at = None;
                store.put_environment(&current)
            })
            .await?;
    } else if environment.provider == Provider::Personal {
        // Its folder is gone, so the record goes too.
        database
            .call(move |store| store.delete_environment(&id))
            .await?;
    }
    Ok(kg_domain::OpResult::Done)
}

const NAMED_FILES: usize = 5;
const RETRY: &str = "Commit, delete, or git-ignore them, then remove the worktree again.";
const NOT_A_WORKTREE: &str = "is not a working tree";

fn removal_refusal(root: &Path, error: &OpError, next: &str) -> String {
    let raw = error.to_string();
    if !raw.contains("modified or untracked") {
        return raw;
    }
    let names =
        crate::host::git::git_within(root, &["status", "--porcelain", "-uall"], REMOVE_LIMIT)
            .ok()
            .map(|text| {
                text.lines()
                    .filter(|line| !is_missing(line))
                    .filter_map(|line| {
                        let rest = line.get(3..)?.trim();
                        let path = rest
                            .rsplit_once(" -> ")
                            .map_or(rest, |(_, path)| path)
                            .trim()
                            .trim_matches('"');
                        (!path.is_empty()).then(|| path.to_owned())
                    })
                    .collect::<Vec<_>>()
            });
    let Some(names) = names.as_deref().filter(|names| !names.is_empty()) else {
        return format!("The worktree still has files git would keep. {next}");
    };
    let mut listed = names
        .iter()
        .take(NAMED_FILES)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let extra = names.len().saturating_sub(NAMED_FILES);
    if extra > 0 {
        listed = format!("{listed}, and {extra} more");
    }
    format!("The worktree still has files git would keep: {listed}. {next}")
}

#[cfg(test)]
mod tests {
    use super::stale;

    #[test]
    fn stale_names_a_worktree_git_no_longer_lists() {
        assert!(stale(&kg_domain::OpError::Failed(
            "fatal: '/tmp/notes' is not a working tree".into()
        )));
        assert!(!stale(&kg_domain::OpError::Failed(
            "fatal: '/tmp/notes' is not a git repository".into()
        )));
        assert!(!stale(&kg_domain::OpError::Invalid("no".into())));
    }
}
