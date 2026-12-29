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
const STALE_LIMIT: u8 = 3;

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
    let mut stale_loads = 0u8;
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
            stale_loads = stale_loads.saturating_add(1);
            if stale_loads >= STALE_LIMIT {
                handle.update(|workspace, _| {
                    workspace.refresh.running = false;
                    for (_, waiter) in workspace.refresh.waiters.drain(..) {
                        let _ = waiter.send(Ok(()));
                    }
                })?;
                return Ok(());
            }
            if stale_loads > 1 {
                runtime.timer(STALE_SETTLE).await;
            }
            continue;
        };
        stale_loads = 0;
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
    let (cached_icons, cached_stamps) = handle.read(|workspace, _| {
        (
            workspace.saved_icons.clone(),
            workspace.saved_icon_stamps.clone(),
        )
    })?;
    let (saved, icons, icon_stamps) =
        saved_icons(database, runtime, cached_icons, cached_stamps).await?;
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
        icon_stamps,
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

type IconStamps = BTreeMap<PathBuf, (std::time::SystemTime, u64)>;

fn icon_stamp(path: &std::path::Path) -> Option<(std::time::SystemTime, u64)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.modified().ok()?, metadata.len()))
}

async fn saved_icons(
    database: &Database,
    runtime: &Runtime,
    cached: BTreeMap<PathBuf, Arc<[u8]>>,
    stamps: IconStamps,
) -> Result<(Vec<SavedProgram>, BTreeMap<PathBuf, Arc<[u8]>>, IconStamps)> {
    let saved = database.call(|store| store.saved_programs()).await?;
    let icon_paths: std::collections::BTreeSet<PathBuf> = saved
        .iter()
        .filter_map(|program| program.icon.clone())
        .collect();
    let (icons, stamps) = runtime
        .spawn_blocking(move || {
            let mut map = BTreeMap::new();
            let mut next = IconStamps::new();
            for path in icon_paths {
                let stamp = icon_stamp(&path);
                if let Some(stamp) = stamp
                    && stamps.get(&path) == Some(&stamp)
                    && let Some(bytes) = cached.get(&path)
                {
                    map.insert(path.clone(), Arc::clone(bytes));
                    if let Ok(canonical) = dunce::canonicalize(&path) {
                        map.insert(canonical.clone(), Arc::clone(bytes));
                        if canonical != path
                            && let Some(stamp) = icon_stamp(&canonical)
                        {
                            next.insert(canonical, stamp);
                        }
                    }
                    next.insert(path, stamp);
                    continue;
                }
                if let Ok((canonical, bytes)) = crate::host::disk::read_validated_icon(&path) {
                    let bytes: Arc<[u8]> = Arc::from(bytes.into_boxed_slice());
                    map.insert(canonical.clone(), Arc::clone(&bytes));
                    map.insert(path.clone(), Arc::clone(&bytes));
                    if let Some(stamp) = stamp {
                        next.insert(path, stamp);
                    }
                    if let Some(stamp) = icon_stamp(&canonical) {
                        next.insert(canonical, stamp);
                    }
                }
            }
            (map, next)
        })
        .await;
    Ok((saved, icons, stamps))
}

pub(crate) async fn refresh_saved(handle: &WorkspaceHandle) -> Result<()> {
    let database = handle.database()?;
    let runtime = handle.runtime()?;
    let (cached_icons, cached_stamps) = handle.read(|workspace, _| {
        (
            workspace.saved_icons.clone(),
            workspace.saved_icon_stamps.clone(),
        )
    })?;
    let (saved, icons, stamps) =
        saved_icons(&database, &runtime, cached_icons, cached_stamps).await?;
    handle.update(|workspace, cx| {
        workspace.saved_programs = saved;
        workspace.saved_icons = icons;
        workspace.saved_icon_stamps = stamps;
        workspace.changed(cx);
    })?;
    Ok(())
}

impl WorkspaceHandle {
    pub(crate) async fn refresh(&self) -> Result<()> {
        refresh(self).await
    }
}
