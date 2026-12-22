use std::collections::BTreeMap;
use std::path::PathBuf;

use gpui::{AsyncApp, WeakEntity};
use kg_domain::{Environment, EnvironmentProvider as Provider, EnvironmentStatus, ProjectId};

use super::checkout::Retirement;
use crate::Workspace;
use crate::common::closed;
use crate::host::database::Result;
use crate::workspace::time;

pub(super) const GRACE: i64 = 10_000;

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
