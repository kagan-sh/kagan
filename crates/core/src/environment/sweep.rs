use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use kg_domain::{
    Environment, EnvironmentProvider as Provider, EnvironmentStatus, ProjectId, Timestamp,
};

use super::checkout::{Removing, Retirement};
use crate::host::database::Result;
use crate::workspace::{Workspace, WorkspaceHandle};

pub(super) const GRACE: i64 = crate::workspace::GRACE;

enum Next {
    Skip,
    Save,
    Retire(Removing),
}

fn advance(
    workspace: &mut Workspace,
    handle: &WorkspaceHandle,
    environment: &mut Environment,
    in_use: bool,
    at: Timestamp,
) -> Next {
    if workspace
        .removing_projects
        .contains(&environment.project_id)
    {
        return Next::Skip;
    }
    match environment.retire_at {
        Some(_) if in_use => environment.retire_at = None,
        None if in_use => return Next::Skip,
        None => environment.retire_at = Some(Timestamp(at.0.saturating_add(GRACE))),
        Some(retire) if retire <= at => {
            if !workspace.removing.insert(environment.id.clone()) {
                return Next::Skip;
            }
            environment.status = EnvironmentStatus::Destroyed;
            return Next::Retire(Removing::hold(handle, environment.id.clone()));
        }
        Some(_) => return Next::Skip,
    }
    Next::Save
}

pub(crate) async fn sweep(handle: &WorkspaceHandle) -> Result<(bool, Vec<Retirement>)> {
    let database = handle.database()?;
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
    let at = handle.time()?;
    let mut changed = false;
    let archived_before = at.0.saturating_sub(GRACE);
    let in_use: HashSet<&kg_domain::EnvironmentId> = records
        .iter()
        .filter(|thread| thread.archived_at.is_none())
        .filter_map(|thread| thread.environment_id.as_ref())
        .collect();
    let (retiring, dropped) =
        handle.update(|workspace, cx| workspace.release_archived(&records, archived_before, cx))?;
    for id in retiring {
        crate::thread::retire(handle, &id).await?;
        changed = true;
    }
    let mut retirements = Vec::new();
    for (mut environment, project) in environments {
        if environment.status != EnvironmentStatus::Ready || !environment.provider.managed() {
            continue;
        }
        if environment.provider == Provider::Personal {
            if environment.retire_at.take().is_some() {
                let removed = handle.update(|workspace, _| {
                    workspace
                        .removing_projects
                        .contains(&environment.project_id)
                })?;
                if !removed {
                    database.put_environment(environment).await?;
                    changed = true;
                }
            }
            continue;
        }
        let in_use = in_use.contains(&environment.id);
        let next = handle
            .update(|workspace, _| advance(workspace, handle, &mut environment, in_use, at))?;
        let claim = match next {
            Next::Skip => continue,
            Next::Save => None,
            Next::Retire(claim) => Some(claim),
        };
        let environment = database.put_environment(environment).await?;
        changed = true;
        if let Some(claim) = claim {
            retirements.push(Retirement::claimed(environment, project, claim));
        }
    }
    if dropped {
        database
            .call(move |store| store.delete_archived_screens(archived_before))
            .await?;
    }
    Ok((changed, retirements))
}

pub(crate) async fn leftovers(handle: &WorkspaceHandle) -> Result<Vec<Retirement>> {
    let (database, removing) =
        handle.update(|workspace, _| (workspace.database.clone(), workspace.removing.clone()))?;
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
                        destroyed.push(Retirement::new(environment, project.path.clone()));
                    }
                }
            }
            Ok(destroyed)
        })
        .await?;
    let runtime = handle.runtime()?;
    Ok(runtime
        .spawn_blocking(move || {
            destroyed
                .into_iter()
                .filter(|retirement| retirement.environment.path.exists())
                .collect()
        })
        .await)
}
