use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use kg_domain::{
    Environment, EnvironmentId, EnvironmentProvider as Provider, EnvironmentSpec,
    EnvironmentStatus, OpError, Project, ProjectId, ProjectKind,
};

use crate::common::id;
use crate::host::database::{Database, Result};
use crate::runtime::RuntimeTask;
use crate::workspace::WorkspaceHandle;

mod branch;
mod checkout;
mod commit;
mod folder;
mod maintenance;
mod personal;
mod prepared;
mod restore;
mod script;
mod sweep;

pub(crate) use branch::{branches, set_base, setup};
pub(crate) use checkout::{Removing, Retirement};
pub(crate) use commit::commit;
use folder::{reserve_path, slug};
pub(crate) use maintenance::{
    drop_expired_screens, finish_removal, remove, remove_again, remove_folder,
};
pub(crate) use personal::{describe, personal_folders};
pub(crate) use prepared::{Prepared, Provisioned};
pub(crate) use restore::restore;
pub(crate) use script::consent_key;
pub(crate) use script::pinned_setup;
#[cfg(all(test, unix))]
pub(crate) use script::run_script;
#[cfg(test)]
pub(crate) use script::{SetupEnd, become_ready, shell_from};
pub(crate) use sweep::{leftovers, sweep};

enum ProvisionMiss {
    Discard(OpError),
    Keep(Box<(Environment, OpError)>),
}

impl From<OpError> for ProvisionMiss {
    fn from(error: OpError) -> Self {
        Self::Discard(error)
    }
}

impl From<std::io::Error> for ProvisionMiss {
    fn from(error: std::io::Error) -> Self {
        Self::Discard(error.into())
    }
}

async fn setup_consent(
    database: &Database,
    project: &ProjectId,
) -> Option<kg_domain::SetupConsent> {
    let key = consent_key(project);
    database
        .call(move |store| store.setting(&key))
        .await
        .ok()
        .flatten()
        .and_then(|value| serde_json::from_value(value).ok())
}

impl ProvisionMiss {
    fn into_error(self) -> OpError {
        match self {
            Self::Discard(error) => error,
            Self::Keep(kept) => {
                let (_, error) = *kept;
                error
            }
        }
    }
}

pub(crate) async fn prepare(
    handle: &WorkspaceHandle,
    project: &Project,
    spec: EnvironmentSpec,
    branch: Option<String>,
    title: &str,
) -> Result<Prepared> {
    let (provider, base) = match spec {
        EnvironmentSpec::Reuse { environment_id } => return Ok(Prepared::Reuse(environment_id)),
        EnvironmentSpec::ProjectDefault => {
            let runtime = handle.runtime()?;
            return Ok(Prepared::Checkout(
                checkout::canonical(project.path.clone(), &runtime).await?,
            ));
        }
        EnvironmentSpec::ProjectOn { branch: requested } => {
            let database = handle.database()?;
            let runtime = handle.runtime()?;
            return checkout::project_on(&database, &runtime, project, &requested, branch).await;
        }
        EnvironmentSpec::Personal if project.kind == ProjectKind::Personal => {
            (Provider::Personal, None)
        }
        EnvironmentSpec::Personal => {
            return Err(OpError::Invalid(
                "personal environments need the personal project".into(),
            ));
        }
        EnvironmentSpec::Worktree { base_branch, .. } if project.kind == ProjectKind::Standard => {
            (Provider::Worktree, base_branch)
        }
        EnvironmentSpec::Worktree { .. } => {
            return Err(OpError::Invalid(
                "git worktrees need a standard project; a personal project uses a personal environment."
                    .into(),
            ));
        }
    };
    let (database, data_dir) =
        handle.update(|workspace, _| (workspace.database.clone(), workspace.data_dir.clone()))?;
    // The setup and teardown scripts get the same variables as a program in this project.
    let variables = crate::host::variables::for_project(&data_dir, &project.id)?;
    let consent = setup_consent(&database, &project.id).await;
    if provider == Provider::Worktree
        && let Some(existing) = reusable_setup(&database, &project.id).await?
    {
        return retry_setup(handle, &database, existing, &variables, consent).await;
    }
    let environment_id = EnvironmentId(id("env"));
    let branch = (provider == Provider::Worktree).then(|| branch.unwrap_or_else(|| id("kg")));
    let root = if let Some(branch) = &branch {
        data_dir
            .join("worktrees")
            .join(slug(&project.name, &project.id.0))
            .join(slug(branch, &environment_id.0))
    } else {
        data_dir
            .join("personal")
            .join(slug(title, &environment_id.0))
    };
    let environment = Environment {
        path: root,
        id: environment_id,
        project_id: project.id.clone(),
        status: EnvironmentStatus::Provisioning,
        provider,
        branch,
        base_branch: base,
        retire_at: None,
        error: None,
    };
    let environment = reserve_path(&database, environment).await?;
    handle.refresh().await?;
    let project_path = project.path.clone();
    let pending = environment.clone();
    let runtime = handle.runtime()?;
    match runtime
        .spawn_blocking(move || provision(&project_path, pending, &variables, consent.as_ref()))
        .await
    {
        Ok(done) => Ok(Prepared::Managed(done)),
        Err(ProvisionMiss::Keep(kept)) => {
            let (environment, error) = *kept;
            keep_failed(handle, &database, environment, error).await
        }
        Err(ProvisionMiss::Discard(error)) => {
            discard_failed(handle, &database, environment, error).await
        }
    }
}

// Saves an environment whose setup failed, so the person can retry it, and reports why.
async fn keep_failed(
    handle: &WorkspaceHandle,
    database: &Database,
    environment: Environment,
    error: OpError,
) -> Result<Prepared> {
    database.put_environment(environment).await?;
    handle.refresh().await?;
    Err(error)
}

// Drops an environment whose setup cannot be retried, and reports why.
async fn discard_failed(
    handle: &WorkspaceHandle,
    database: &Database,
    mut environment: Environment,
    error: OpError,
) -> Result<Prepared> {
    if environment.path.exists() {
        // The folder could not be removed, so keep the row for the next sweep.
        environment.status = EnvironmentStatus::Destroyed;
        environment.error = Some(error.to_string());
        database.put_environment(environment).await?;
    } else {
        database
            .call(move |store| store.delete_environment(&environment.id))
            .await?;
    }
    handle.refresh().await?;
    Err(error)
}

// A failed setup has no thread, so the next worktree start runs the script there again.
async fn reusable_setup(database: &Database, project: &ProjectId) -> Result<Option<Environment>> {
    let project = project.clone();
    database
        .call(move |store| {
            let threads = store.threads(Some(&project), None, None, None)?;
            let mut reuse = None;
            let mut stale = Vec::new();
            for environment in store.environments(&project)? {
                if environment.provider != Provider::Worktree
                    || environment.status != EnvironmentStatus::Error
                    || environment.error.is_some()
                {
                    continue;
                }
                let used = threads
                    .iter()
                    .any(|thread| thread.environment_id.as_ref() == Some(&environment.id));
                if used {
                    continue;
                }
                if environment.path.exists() && reuse.is_none() {
                    reuse = Some(environment);
                } else if !environment.path.exists() {
                    stale.push(environment.id);
                }
            }
            for id in stale {
                store.delete_environment(&id)?;
            }
            Ok(reuse)
        })
        .await
}

async fn retry_setup(
    handle: &WorkspaceHandle,
    database: &Database,
    existing: Environment,
    variables: &[(OsString, OsString)],
    consent: Option<kg_domain::SetupConsent>,
) -> Result<Prepared> {
    let variables = variables.to_vec();
    let leftover = existing.clone();
    let runtime = handle.runtime()?;
    match runtime
        .spawn_blocking(move || script::become_ready(existing, &variables, consent.as_ref()))
        .await
    {
        script::SetupEnd::Ready(done) => Ok(Prepared::Managed(done)),
        script::SetupEnd::Failed(kept) => {
            let (environment, error) = *kept;
            keep_failed(handle, database, environment, error).await
        }
        script::SetupEnd::Mismatch(error) => {
            let lookup = leftover.project_id.clone();
            let project = database.call(move |store| store.project(&lookup)).await?;
            let doomed = leftover.path.clone();
            let branch = leftover.branch.clone().unwrap_or_default();
            runtime
                .spawn_blocking(move || {
                    if let Some(project) = project {
                        abandon_worktree(&project.path, &doomed, &branch);
                    } else if doomed.exists()
                        && let Err(error) = std::fs::remove_dir_all(&doomed)
                    {
                        crate::log::error(format_args!(
                            "could not remove {}: {error}",
                            doomed.display()
                        ));
                    }
                })
                .await;
            discard_failed(handle, database, leftover, error).await
        }
    }
}

fn provision(
    project: &Path,
    mut environment: Environment,
    variables: &[(OsString, OsString)],
    consent: Option<&kg_domain::SetupConsent>,
) -> std::result::Result<Provisioned, ProvisionMiss> {
    match environment.provider {
        Provider::Project => {}
        Provider::Personal => std::fs::create_dir_all(&environment.path)?,
        Provider::Worktree => {
            if !crate::host::git::is_repository(project) {
                return Err(OpError::Invalid(format!(
                    "{} is not a git repository, so it has no worktree; run in the project folder instead (--environment project-default)",
                    project.display()
                ))
                .into());
            }
            let requested = environment
                .branch
                .as_deref()
                .ok_or_else(|| OpError::Invalid("worktree has no branch".into()))?;
            if !kg_domain::valid_branch(requested) {
                return Err(
                    OpError::Invalid(format!("branch name {requested} is not allowed")).into(),
                );
            }
            let branches = crate::host::git::branch_list(project)?;
            if let Some(base) = environment.base_branch.as_deref() {
                // A branch, or a commit when HEAD is detached.
                if !kg_domain::valid_branch(base) {
                    return Err(OpError::Invalid(format!(
                        "base {base} is not a branch or commit in this repository"
                    ))
                    .into());
                }
                let known = branches.names.iter().any(|name| name == base)
                    || crate::host::git::git(
                        project,
                        &[
                            "rev-parse",
                            "--verify",
                            "--quiet",
                            "--end-of-options",
                            &format!("{base}^{{commit}}"),
                        ],
                    )
                    .is_ok();
                if !known {
                    return Err(OpError::Invalid(format!(
                        "base {base} is not a branch or commit in this repository"
                    ))
                    .into());
                }
            } else {
                environment.base_branch = branches.current;
            }
            let base = environment.base_branch.as_deref().unwrap_or("HEAD");
            let branch = unique_branch(project, requested)?;
            if let Some(parent) = environment.path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if let Err(error) = git(
                project,
                &["worktree", "add", "-b", &branch, "--no-track"],
                Some(&environment.path),
                Some(base),
            ) {
                abandon_worktree(project, &environment.path, &branch);
                return Err(error.into());
            }
            environment.branch = Some(branch);
            return settle_setup(project, environment, variables, consent);
        }
    }
    script::make_ready(&mut environment)?;
    Ok(Provisioned {
        environment,
        notices: Vec::new(),
    })
}

fn settle_setup(
    project: &Path,
    environment: Environment,
    variables: &[(OsString, OsString)],
    consent: Option<&kg_domain::SetupConsent>,
) -> std::result::Result<Provisioned, ProvisionMiss> {
    let path = environment.path.clone();
    let branch = environment.branch.clone().unwrap_or_default();
    match script::become_ready(environment, variables, consent) {
        script::SetupEnd::Ready(done) => Ok(done),
        script::SetupEnd::Failed(kept) => Err(ProvisionMiss::Keep(kept)),
        script::SetupEnd::Mismatch(error) => {
            abandon_worktree(project, &path, &branch);
            Err(error.into())
        }
    }
}

const REMOVE_LIMIT: Duration = Duration::from_mins(10);

fn git_args(args: &[&str], path: Option<&Path>, trailing: Option<&str>) -> Vec<String> {
    let mut owned: Vec<String> = args.iter().copied().map(str::to_owned).collect();
    if path.is_some() || trailing.is_some() {
        owned.push("--".into());
    }
    if let Some(path) = path {
        owned.push(path.display().to_string());
    }
    if let Some(trailing) = trailing {
        owned.push(trailing.to_owned());
    }
    owned
}

fn git(project: &Path, args: &[&str], path: Option<&Path>, trailing: Option<&str>) -> Result<()> {
    run_git(project, args, path, trailing, crate::host::git::git)
}

fn git_within(
    project: &Path,
    args: &[&str],
    path: Option<&Path>,
    trailing: Option<&str>,
    limit: Duration,
) -> Result<()> {
    run_git(project, args, path, trailing, |project, args| {
        crate::host::git::git_within(project, args, limit)
    })
}

fn run_git(
    project: &Path,
    args: &[&str],
    path: Option<&Path>,
    trailing: Option<&str>,
    run: impl FnOnce(&Path, &[&str]) -> Result<String>,
) -> Result<()> {
    let owned = git_args(args, path, trailing);
    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
    run(project, &refs).map(|_| ())
}

fn unique_branch(project: &Path, name: &str) -> Result<String> {
    if branch_free(project, name)? {
        return Ok(name.to_owned());
    }
    for suffix in 2..100 {
        let candidate = format!("{name}-{suffix}");
        if kg_domain::valid_branch(&candidate) && branch_free(project, &candidate)? {
            return Ok(candidate);
        }
    }
    Err(OpError::Failed(format!("branch {name} is already used")))
}

// A name is only free when no branch, tag or pseudo-ref answers to it: git calls such a
// ref ambiguous, and the opencode CLI leaves a `.git/opencode` file behind.
fn branch_free(project: &Path, name: &str) -> Result<bool> {
    let output =
        crate::host::git::git_captured(project, &["rev-parse", "--verify", "--quiet", name], None)?;
    match output.code {
        0 => Ok(false),
        // `--quiet` exits 1 only when no rev answers to the name.
        1 => Ok(true),
        _ => Err(crate::host::git::failed(&output)),
    }
}

fn abandon_worktree(project: &Path, path: &Path, branch: &str) {
    if let Err(error) = git(
        project,
        &["worktree", "remove", "--force"],
        Some(path),
        None,
    ) {
        crate::log::error(format_args!(
            "could not remove worktree {}: {error}",
            path.display()
        ));
    }
    if path.exists()
        && let Err(error) = std::fs::remove_dir_all(path)
    {
        crate::log::error(format_args!("could not remove {}: {error}", path.display()));
    }
    if let Err(error) = git(project, &["branch", "-D"], None, Some(branch)) {
        crate::log::error(format_args!("could not delete branch {branch}: {error}"));
    }
}
#[cfg(test)]
mod tests;

impl WorkspaceHandle {
    /// The window's answer for a repository's setup script: run it for this content, or skip it.
    /// No Op carries this answer, so an agent cannot approve a script that runs as the person.
    pub fn approve_setup(
        &self,
        project_id: ProjectId,
        hash: &str,
        run: bool,
    ) -> RuntimeTask<Result<()>> {
        let database = match self.database() {
            Ok(database) => database,
            Err(error) => return RuntimeTask::ready(Err(error)),
        };
        let value = serde_json::json!({ "hash": hash, "run": run });
        self.spawn(move |_| async move {
            let key = consent_key(&project_id);
            database
                .call(move |store| store.set_setting(&key, &value))
                .await?;
            Ok(())
        })
    }
}
