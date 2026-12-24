use std::ffi::OsString;
use std::path::Path;

use kg_domain::{Environment, EnvironmentProvider as Provider, OpError};

use crate::environment::types::Provisioned;
use crate::host::database::Result;

use super::script;

pub(crate) enum ProvisionMiss {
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

impl ProvisionMiss {
    pub(crate) fn into_error(self) -> OpError {
        match self {
            Self::Discard(error) => error,
            Self::Keep(kept) => {
                let (_, error) = *kept;
                error
            }
        }
    }
}

pub(crate) fn provision(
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
                .clone()
                .ok_or_else(|| OpError::Invalid("worktree has no branch".into()))?;
            if !kg_domain::valid_branch(&requested) {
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
            let base = environment
                .base_branch
                .clone()
                .unwrap_or_else(|| "HEAD".into());
            let branch = unique_branch(project, &requested)?;
            environment.branch = Some(branch.clone());
            if let Some(parent) = environment.path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if let Err(error) = git(
                project,
                &["worktree", "add", "-b", &branch, "--no-track"],
                Some(&environment.path),
                Some(&base),
            ) {
                abandon_worktree(project, &environment.path, &branch);
                return Err(error.into());
            }
            return settle_setup(project, environment, variables, consent);
        }
    }
    crate::environment::types::make_ready(&mut environment)?;
    Ok(Provisioned {
        environment,
        notices: Vec::new(),
    })
}

// Points the environment at its canonical folder and marks it ready; on failure it is unchanged.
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

pub(crate) fn git(
    project: &Path,
    args: &[&str],
    path: Option<&Path>,
    trailing: Option<&str>,
) -> Result<()> {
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
    let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
    crate::host::git::git(project, &refs).map(|_| ())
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
pub(crate) fn branch_free(project: &Path, name: &str) -> Result<bool> {
    let output =
        crate::host::git::git_captured(project, &["rev-parse", "--verify", "--quiet", name], None)?;
    match output.code {
        0 => Ok(false),
        // `--quiet` exits 1 only when no rev answers to the name.
        1 => Ok(true),
        _ => Err(crate::host::git::failed(&output)),
    }
}

pub(crate) fn abandon_worktree(project: &Path, path: &Path, branch: &str) {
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
