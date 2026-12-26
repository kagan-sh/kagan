use std::path::{Path, PathBuf};

use kg_domain::{
    Environment, EnvironmentId, EnvironmentStatus, OpError, Project, ProjectBranch, ProjectId,
    ProjectKind,
};

use super::Prepared;
use crate::host::database::{Database, Result};
use crate::host::git::{branch_moves, place_project_branch};
use crate::runtime::Runtime;
use crate::workspace::WorkspaceHandle;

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

    pub(super) fn try_take(handle: &WorkspaceHandle, id: EnvironmentId) -> Result<Option<Self>> {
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

pub(super) async fn project_on(
    database: &Database,
    runtime: &Runtime,
    project: &Project,
    requested: &ProjectBranch,
    new_name: Option<String>,
) -> Result<Prepared> {
    if project.kind != ProjectKind::Standard {
        return Err(OpError::Invalid(
            "Changing branches needs a standard project.".into(),
        ));
    }
    let path = canonical(project.path.clone(), runtime).await?;
    let moves = {
        let path = path.clone();
        let requested = requested.clone();
        runtime
            .spawn_blocking(move || branch_moves(&path, &requested))
            .await
    };
    if moves {
        let occupied = checkout_in_use(database, &project.id, &path).await?;
        let path = path.clone();
        let requested = requested.clone();
        runtime
            .spawn_blocking(move || {
                place_project_branch(&path, &requested, new_name.as_deref(), occupied)
            })
            .await?;
    }
    Ok(Prepared::Checkout(path))
}

async fn checkout_in_use(database: &Database, project: &ProjectId, path: &Path) -> Result<bool> {
    let project = project.clone();
    let path = path.to_path_buf();
    database
        .call(move |store| {
            let threads = store.threads(Some(&project), Some(false), None, None)?;
            let environments = store.environments(&project)?;
            Ok(threads.iter().any(|thread| {
                thread.environment_id.as_ref().is_some_and(|id| {
                    environments.iter().any(|environment| {
                        &environment.id == id
                            && environment.status != EnvironmentStatus::Destroyed
                            && same_folder(&environment.path, &path)
                    })
                })
            }))
        })
        .await
}

fn same_folder(left: &Path, right: &Path) -> bool {
    match (dunce::canonicalize(left), dunce::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

pub(super) async fn canonical(path: PathBuf, runtime: &Runtime) -> Result<PathBuf> {
    Ok(runtime
        .spawn_blocking(move || dunce::canonicalize(path))
        .await?)
}
