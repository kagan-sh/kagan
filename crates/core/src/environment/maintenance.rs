use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{
    Environment, EnvironmentId, EnvironmentProvider as Provider, EnvironmentStatus, EventKind,
    NoticeSeverity, OpError, ProjectId,
};

use crate::Workspace;
use crate::common::{closed, missing};
use crate::host::database::Result;
use crate::workspace::time;

use super::{git, personal, script};

const GRACE: i64 = 10_000;

pub(crate) struct Retirement {
    pub(crate) environment: Environment,
    pub(crate) project: PathBuf,
}

// Called once at startup for unreleased saved screens; later sweeps delete only what they release.
pub(crate) async fn drop_expired_screens(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<()> {
    let database = crate::workspace::database(this, cx)?;
    let archived_before = time(this, cx)?.0.saturating_sub(GRACE);
    database
        .call(move |store| store.delete_archived_screens(archived_before))
        .await
}

pub(crate) async fn sweep(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<(bool, Vec<Retirement>)> {
    let database = crate::workspace::database(this, cx)?;
    let (records, environments) = database
        .call(|store| {
            let paths: BTreeMap<ProjectId, PathBuf> = store
                .projects()?
                .into_iter()
                .map(|project| (project.id, project.path))
                .collect();
            let environments: Vec<(Environment, PathBuf)> = store
                .all_environments()?
                .into_iter()
                .filter_map(|env| paths.get(&env.project_id).cloned().map(|path| (env, path)))
                .collect();
            Ok((store.all_threads()?, environments))
        })
        .await?;
    let at = time(this, cx)?;
    let mut changed = false;
    let archived_before = at.0.saturating_sub(GRACE);
    let (retiring, dropped) = this
        .update(cx, |workspace, cx| {
            release_archived(workspace, &records, archived_before, cx)
        })
        .map_err(closed)?;
    for thread in retiring {
        crate::thread::retire(this, &thread, cx).await?;
        changed = true;
    }
    let mut retirements = Vec::new();
    for (mut environment, project) in environments {
        if environment.status != EnvironmentStatus::Ready || !environment.provider.managed() {
            continue;
        }
        if environment.provider == Provider::Personal {
            if environment.retire_at.take().is_some() {
                let saved = environment.clone();
                database
                    .call(move |store| store.put_environment(&saved))
                    .await?;
                changed = true;
            }
            continue;
        }
        let in_use = records.iter().any(|thread| {
            thread.environment_id.as_ref() == Some(&environment.id) && thread.archived_at.is_none()
        });
        match environment.retire_at {
            Some(_) if in_use => environment.retire_at = None,
            None if in_use => continue,
            None => environment.retire_at = Some(kg_domain::Timestamp(at.0.saturating_add(GRACE))),
            Some(retire) if retire <= at => environment.status = EnvironmentStatus::Destroyed,
            Some(_) => continue,
        }
        let saved = environment.clone();
        database
            .call(move |store| store.put_environment(&saved))
            .await?;
        changed = true;
        if environment.status == EnvironmentStatus::Destroyed {
            retirements.push(Retirement {
                environment,
                project,
            });
        }
    }
    if dropped {
        database
            .call(move |store| store.delete_archived_screens(archived_before))
            .await?;
    }
    Ok((changed, retirements))
}

fn release_archived(
    workspace: &mut Workspace,
    records: &[kg_domain::Thread],
    archived_before: i64,
    cx: &mut gpui::Context<Workspace>,
) -> (Vec<gpui::Entity<crate::Thread>>, bool) {
    let mut retiring = Vec::new();
    let mut dropped = false;
    for record in records {
        if record
            .archived_at
            .is_none_or(|archived| archived.0 > archived_before)
        {
            continue;
        }
        if let Some(run) = workspace.runs.get_mut(&record.id) {
            let ended = matches!(run.shown, Some(crate::thread::Shown::Ended(_)));
            dropped |= ended;
            if run.release() {
                cx.emit(crate::WorkspaceEvent::Changed);
                workspace.touch();
            } else if ended {
                workspace.touch();
            }
        }
        if let Some(thread) = workspace.threads.get(&record.id)
            && thread.read(cx).running()
        {
            retiring.push(thread.clone());
        }
    }
    (retiring, dropped)
}

pub(crate) async fn leftovers(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<Vec<Retirement>> {
    let (database, removing) = this
        .update(cx, |workspace, _| {
            (workspace.database.clone(), workspace.removing.clone())
        })
        .map_err(closed)?;
    let destroyed = database
        .call(move |store| {
            let threads = store.all_threads()?;
            let mut destroyed = Vec::new();
            for project in store.projects()? {
                for environment in store.environments(&project.id)? {
                    let kept = environment.provider == Provider::Personal
                        && threads
                            .iter()
                            .any(|thread| thread.environment_id.as_ref() == Some(&environment.id));
                    if environment.status == EnvironmentStatus::Destroyed
                        && !removing.contains(&environment.id)
                        && environment.provider.managed()
                        && !kept
                    {
                        destroyed.push(Retirement {
                            environment,
                            project: project.path.clone(),
                        });
                    }
                }
            }
            Ok(destroyed)
        })
        .await?;
    let runtime = crate::workspace::runtime(this, cx)?;
    Ok(runtime
        .spawn_blocking(move || {
            destroyed
                .into_iter()
                .filter(|retirement| retirement.environment.path.exists())
                .collect()
        })
        .await)
}

pub(crate) async fn remove_again(
    this: &WeakEntity<Workspace>,
    id: EnvironmentId,
    cx: &mut AsyncApp,
) -> Result<kg_domain::OpResult> {
    let database = crate::workspace::database(this, cx)?;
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
    let saved = environment.clone();
    database
        .call(move |store| store.put_environment(&saved))
        .await?;
    this.update(cx, |workspace, _| {
        workspace.removing.insert(id);
    })
    .map_err(closed)?;
    let outcome = remove_folder(
        this,
        Retirement {
            environment: environment.clone(),
            project: project.path,
        },
        cx,
    )
    .await;
    let refusal = outcome
        .as_ref()
        .err()
        .map(|error| removal_refusal(&environment.path, error, RETRY));
    let result = finish_removal(this, environment, outcome, cx).await?;
    Workspace::refresh(this, cx).await?;
    if let Some(reason) = refusal {
        return Err(OpError::Failed(reason));
    }
    Ok(result)
}

pub(crate) fn remove(
    this: &WeakEntity<Workspace>,
    retirements: Vec<Retirement>,
    cx: &mut AsyncApp,
) -> Result<()> {
    for retirement in retirements {
        let environment = retirement.environment.clone();
        this.update(cx, |workspace, cx| {
            workspace.removing.insert(environment.id.clone());
            cx.spawn(async move |this, cx| {
                crate::workspace::hold(&this, crate::workspace::Hold::Removal, cx).await;
                let outcome = remove_folder(&this, retirement, cx).await;
                let submitted = this
                    .update(cx, |workspace, _| {
                        workspace.submit(crate::workspace::Request::RemovalDone {
                            environment,
                            outcome,
                        })
                    })
                    .map_err(closed);
                if let Ok(submitted) = submitted
                    && let Err(error) = submitted.await
                {
                    crate::log::error(format_args!("could not record a folder removal: {error}"));
                }
                if let Err(error) = Workspace::refresh(&this, cx).await {
                    crate::log::error(format_args!(
                        "could not refresh after a folder removal: {error}"
                    ));
                }
            })
            .detach();
        })
        .map_err(closed)?;
    }
    Ok(())
}

pub(crate) async fn remove_folder(
    this: &WeakEntity<Workspace>,
    retirement: Retirement,
    cx: &mut AsyncApp,
) -> Result<()> {
    let Retirement {
        environment,
        project,
    } = retirement;
    let environment_id = environment.id.clone();
    let provider = environment.provider;
    let path = environment.path.clone();
    let data_dir = this
        .update(cx, |workspace, _| workspace.data_dir.clone())
        .map_err(closed)?;
    // A variables file that cannot be read must not block a removal, so the teardown runs without them.
    let variables =
        crate::host::variables::for_project(&data_dir, &environment.project_id).unwrap_or_default();
    let consent = {
        let key = script::consent_key(&environment.project_id);
        match this.update(cx, |workspace, _| workspace.database.clone()) {
            Ok(database) => database
                .call(move |store| store.setting(&key))
                .await
                .ok()
                .flatten()
                .and_then(|value| serde_json::from_value(value).ok()),
            Err(_) => None,
        }
    };
    let base = environment.base_branch.clone();
    let (outcome, notices) = crate::blocking::off_thread(move || {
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
                    match git(&project, &["worktree", "remove"], Some(&path), None) {
                        Err(error) if stale(&error) => forgotten(&project, &path, &mut notices),
                        outcome => outcome,
                    }
                } else {
                    forgotten(&project, &path, &mut notices)
                }
            }
            Provider::Project | Provider::Personal | Provider::Worktree => Ok(()),
        };
        (outcome, notices)
    })
    .await;
    if !notices.is_empty() {
        tell_removal(this, &environment_id, notices, cx).await;
    }
    outcome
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

async fn tell_removal(
    this: &WeakEntity<Workspace>,
    id: &EnvironmentId,
    notices: Vec<String>,
    cx: &mut AsyncApp,
) {
    let Ok(database) = this.update(cx, |workspace, _| workspace.database.clone()) else {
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
    if let Err(error) = Workspace::events(this, thread, kinds, cx).await {
        crate::log::error(format_args!("could not record the removal notice: {error}"));
    }
}

pub(crate) async fn finish_removal(
    this: &WeakEntity<Workspace>,
    mut environment: Environment,
    outcome: Result<()>,
    cx: &mut AsyncApp,
) -> Result<kg_domain::OpResult> {
    let id = environment.id.clone();
    this.update(cx, |workspace, _| {
        workspace.removing.remove(&id);
    })
    .map_err(closed)?;
    let database = crate::workspace::database(this, cx)?;
    if let Err(error) = &outcome {
        let reason = removal_refusal(&environment.path, error, RETRY);
        let notice = reason.clone();
        tell_removal(this, &id, vec![notice], cx).await;
        let lookup = id.clone();
        database
            .call(move |store| {
                let Some(current) = store.environment(&lookup)? else {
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
        let lookup = id.clone();
        database
            .call(move |store| {
                let Some(mut current) = store.environment(&lookup)? else {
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

pub(crate) fn removal_refusal(root: &Path, error: &OpError, next: &str) -> String {
    let raw = error.to_string();
    if !raw.contains("modified or untracked") {
        return raw;
    }
    let names = crate::host::git::git(root, &["status", "--porcelain", "-uall"])
        .ok()
        .map(|text| {
            text.lines()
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
