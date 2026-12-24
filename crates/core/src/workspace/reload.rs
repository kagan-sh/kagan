use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use kg_domain::SavedProgram;
use tokio::sync::oneshot;

use crate::common::closed;
use crate::host::database::{Database, Result};
use crate::runtime::Runtime;
use crate::workspace::screens::restore_unshown;
use crate::workspace::{Workspace, WorkspaceHandle};

use super::state::{Loaded, apply};

const STALE_SETTLE: Duration = Duration::from_millis(100);

pub(crate) async fn refresh(handle: &WorkspaceHandle) -> Result<()> {
    let (reply, wait) = oneshot::channel();
    let start = handle.update(|workspace, _| {
        workspace.refresh.calls += 1;
        let call = workspace.refresh.calls;
        workspace.refresh.waiters.push((call, reply));
        if workspace.refresh.running {
            false
        } else {
            workspace.refresh.running = true;
            true
        }
    })?;
    if start {
        handle
            .spawn(|handle| async move { refresh_loop(&handle).await })
            .detach();
    }
    wait.await.map_err(|_| closed("workspace closed"))?
}

async fn refresh_loop(handle: &WorkspaceHandle) {
    if let Err(error) = run_refreshes(handle).await {
        let _ = handle.update(|workspace, _| {
            workspace.refresh.running = false;
            for (_, waiter) in workspace.refresh.waiters.drain(..) {
                let _ = waiter.send(Err(error.clone()));
            }
        });
    }
}

async fn run_refreshes(handle: &WorkspaceHandle) -> Result<()> {
    let mut retried = false;
    loop {
        let (target, generation) = handle
            .update(|workspace, _| (workspace.refresh.calls, workspace.refresh.generation))?;
        let database = handle.database()?;
        let runtime = handle.runtime()?;
        let loaded = load(&database, &runtime, handle).await?;
        let applied = handle.update(|workspace, cx| {
            if workspace.refresh.generation != generation {
                return None;
            }
            Some(apply(workspace, loaded, cx))
        })?;
        let Some(unshown) = applied else {
            if !retried {
                retried = true;
                continue;
            }
            handle.update(|workspace, _| reply(workspace, target))?;
            runtime.timer(STALE_SETTLE).await;
            continue;
        };
        retried = false;
        restore_unshown(handle, unshown).await?;
        let done = handle.update(|workspace, _| {
            reply(workspace, target);
            if workspace.refresh.waiters.is_empty() {
                workspace.refresh.running = false;
                true
            } else {
                false
            }
        })?;
        if done {
            return Ok(());
        }
    }
}

async fn load(database: &Database, runtime: &Runtime, handle: &WorkspaceHandle) -> Result<Loaded> {
    let (projects, environments, threads, sections, endings, screens, forks) = database
        .call(|store| {
            Ok((
                store.projects()?,
                store.all_environments()?,
                store.all_threads()?,
                store.sections()?,
                store.endings()?,
                store.screens()?,
                store.forks_all()?,
            ))
        })
        .await?;
    handle.hold(crate::workspace::Hold::Refresh).await;
    let (saved, icons) = saved_icons(database, runtime).await?;
    Ok(Loaded {
        projects,
        environments,
        threads,
        sections,
        endings,
        screens,
        forks,
        saved,
        icons,
    })
}

fn reply(workspace: &mut Workspace, target: u64) {
    let mut index = 0;
    while index < workspace.refresh.waiters.len() {
        if workspace.refresh.waiters[index].0 <= target {
            let (_, waiter) = workspace.refresh.waiters.swap_remove(index);
            let _ = waiter.send(Ok(()));
        } else {
            index += 1;
        }
    }
}

async fn saved_icons(
    database: &Database,
    runtime: &Runtime,
) -> Result<(Vec<SavedProgram>, BTreeMap<PathBuf, Arc<[u8]>>)> {
    let saved = database.call(|store| store.saved_programs()).await?;
    let icon_paths: Vec<PathBuf> = saved
        .iter()
        .filter_map(|program| program.icon.clone())
        .collect();
    let icons = runtime
        .spawn_blocking(move || {
            let mut map = BTreeMap::new();
            for path in icon_paths {
                if let Ok((canonical, bytes)) = crate::host::disk::read_validated_icon(&path) {
                    let bytes: Arc<[u8]> = Arc::from(bytes.into_boxed_slice());
                    map.insert(canonical.clone(), bytes.clone());
                    map.insert(path, bytes);
                }
            }
            map
        })
        .await;
    Ok((saved, icons))
}

impl WorkspaceHandle {
    pub(crate) async fn refresh(&self) -> Result<()> {
        refresh(self).await
    }
}
