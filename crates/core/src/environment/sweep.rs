use std::collections::BTreeMap;
use std::path::PathBuf;

use kg_domain::{Environment, EnvironmentProvider as Provider, EnvironmentStatus, ProjectId};

use super::checkout::Retirement;
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

pub(super) const GRACE: i64 = 10_000;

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
    let (retiring, dropped, removing_projects) = handle.update(|workspace, cx| {
        let (retiring, dropped) = workspace.release_archived(&records, archived_before, cx);
        (retiring, dropped, workspace.removing_projects.clone())
    })?;
    for id in retiring {
        crate::thread::retire(handle, &id).await?;
        changed = true;
    }
    let mut retirements = Vec::new();
    for (mut environment, project) in environments {
        if environment.status != EnvironmentStatus::Ready
            || !environment.provider.managed()
            || removing_projects.contains(&environment.project_id)
        {
            continue;
        }
        if environment.provider == Provider::Personal {
            if environment.retire_at.take().is_some() {
                database.put_environment(environment).await?;
                changed = true;
            }
            continue;
        }
        let in_use = records.iter().any(|thread| {
            thread.environment_id.as_ref() == Some(&environment.id) && thread.archived_at.is_none()
        });
        let mut claimed = false;
        match environment.retire_at {
            Some(_) if in_use => environment.retire_at = None,
            None if in_use => continue,
            None => environment.retire_at = Some(kg_domain::Timestamp(at.0.saturating_add(GRACE))),
            Some(retire) if retire <= at => {
                if !handle.update(|workspace, _| {
                    !workspace
                        .removing_projects
                        .contains(&environment.project_id)
                        && workspace.removing.insert(environment.id.clone())
                })? {
                    continue;
                }
                claimed = true;
                environment.status = EnvironmentStatus::Destroyed;
            }
            Some(_) => continue,
        }
        let environment_id = environment.id.clone();
        let environment = match database.put_environment(environment).await {
            Ok(environment) => environment,
            Err(error) => {
                if claimed {
                    let _ = handle.update(|workspace, _| {
                        workspace.removing.remove(&environment_id);
                    });
                }
                return Err(error);
            }
        };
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
