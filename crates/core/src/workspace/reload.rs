use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::Hash;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, AppContext as _, AsyncApp, Context, Entity, WeakEntity};
use kg_domain::{SavedProgram, ThreadId};
use kg_store::ScreenRow;
use tokio::sync::oneshot;

use crate::common::closed;
use crate::host::database::{Database, Result};
use crate::runtime::Runtime;
use crate::workspace::screens::{remember, restore_unshown};
use crate::{Environment, Project, Thread};

use super::{Workspace, WorkspaceEvent};

const STALE_SETTLE: Duration = Duration::from_millis(100);

impl Workspace {
    pub(crate) async fn refresh(this: &WeakEntity<Self>, cx: &mut AsyncApp) -> Result<()> {
        let (reply, wait) = oneshot::channel();
        this.update(cx, |workspace, cx| {
            workspace.refresh.calls += 1;
            let call = workspace.refresh.calls;
            workspace.refresh.waiters.push((call, reply));
            if !workspace.refresh.running {
                workspace.refresh.running = true;
                cx.spawn(async move |this, cx| {
                    Self::refresh_loop(&this, cx).await;
                })
                .detach();
            }
        })
        .map_err(closed)?;
        wait.await.map_err(|_| closed("workspace closed"))?
    }
    async fn refresh_loop(this: &WeakEntity<Self>, cx: &mut AsyncApp) {
        if let Err(error) = Self::run_refreshes(this, cx).await {
            let _ = this.update(cx, |workspace, _| {
                workspace.refresh.running = false;
                for (_, waiter) in workspace.refresh.waiters.drain(..) {
                    let _ = waiter.send(Err(error.clone()));
                }
            });
        }
    }
    async fn run_refreshes(this: &WeakEntity<Self>, cx: &mut AsyncApp) -> Result<()> {
        let mut retried = false;
        loop {
            let (target, generation) = this
                .update(cx, |workspace, _| {
                    (workspace.refresh.calls, workspace.refresh.generation)
                })
                .map_err(closed)?;
            let database = crate::workspace::database(this, cx)?;
            let runtime = crate::workspace::runtime(this, cx)?;
            let loaded = load(&database, &runtime, this, cx).await?;
            let applied = this
                .update(cx, |workspace, cx| {
                    if workspace.refresh.generation != generation {
                        return None;
                    }
                    Some(apply(workspace, loaded, cx))
                })
                .map_err(closed)?;
            let Some(unshown) = applied else {
                if !retried {
                    retried = true;
                    continue;
                }
                this.update(cx, |workspace, _| reply(workspace, target))
                    .map_err(closed)?;
                runtime.timer(STALE_SETTLE).await;
                continue;
            };
            retried = false;
            let handle = super::WorkspaceHandle::new(this, cx);
            restore_unshown(&handle, unshown).await?;
            let done = this
                .update(cx, |workspace, _| {
                    reply(workspace, target);
                    if workspace.refresh.waiters.is_empty() {
                        workspace.refresh.running = false;
                        true
                    } else {
                        false
                    }
                })
                .map_err(closed)?;
            if done {
                return Ok(());
            }
        }
    }
}

struct Loaded {
    projects: Vec<kg_domain::Project>,
    environments: Vec<kg_domain::Environment>,
    threads: Vec<kg_domain::Thread>,
    sections: Vec<kg_domain::Section>,
    endings: Vec<(ThreadId, Vec<kg_domain::EventKind>)>,
    screens: Vec<ScreenRow>,
    forks: HashMap<ThreadId, kg_domain::Forks>,
    saved: Vec<SavedProgram>,
    icons: BTreeMap<PathBuf, Arc<[u8]>>,
}

async fn load(
    database: &Database,
    runtime: &Runtime,
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<Loaded> {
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
    crate::workspace::hold(this, crate::workspace::Hold::Refresh, cx).await;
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

fn apply(workspace: &mut Workspace, loaded: Loaded, cx: &mut Context<Workspace>) -> Vec<ScreenRow> {
    let Loaded {
        projects,
        environments,
        threads,
        sections,
        endings,
        screens,
        forks,
        saved,
        icons,
    } = loaded;
    workspace.sections = sections;
    workspace.saved_programs = saved;
    workspace.saved_icons = icons;
    sync_entities(
        &mut workspace.projects,
        projects,
        |record: &kg_domain::Project| &record.id,
        |project, record| {
            if project.record == record {
                return false;
            }
            project.record = record;
            true
        },
        |record| Project { record },
        cx,
    );
    sync_entities(
        &mut workspace.environments,
        environments,
        |record: &kg_domain::Environment| &record.id,
        |environment, record| {
            if environment.record == record {
                return false;
            }
            environment.record = record;
            true
        },
        |record| Environment { record },
        cx,
    );
    sync_entities(
        &mut workspace.threads,
        threads,
        |record: &kg_domain::Thread| &record.id,
        |thread, mut record| {
            record.updated_at = record.updated_at.max(thread.record.updated_at);
            if thread.record == record {
                return false;
            }
            thread.record = record;
            true
        },
        Thread::new,
        cx,
    );
    for (id, thread) in &workspace.threads {
        let forks = forks.get(id).cloned().unwrap_or_default();
        if thread.read(cx).forks != forks {
            thread.update(cx, |thread, cx| {
                thread.forks = forks;
                cx.notify();
            });
        }
    }
    for run in workspace.runs.values_mut() {
        run.end = None;
        run.loss = None;
    }
    for (id, kinds) in endings {
        if let Some(end) = crate::end::End::from_newest(&kinds) {
            workspace.runs.entry(id).or_default().end = Some(end);
        }
    }
    let unshown = remember(workspace, screens);
    workspace.invalidate_snapshot();
    cx.emit(WorkspaceEvent::Changed);
    cx.notify();
    unshown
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

fn sync_entities<K, R, E: 'static>(
    map: &mut BTreeMap<K, Entity<E>>,
    records: Vec<R>,
    id_of: impl Fn(&R) -> &K,
    update: impl Fn(&mut E, R) -> bool,
    create: impl Fn(R) -> E,
    cx: &mut App,
) where
    K: Ord + Hash + Clone,
{
    {
        let ids: HashSet<&K> = records.iter().map(&id_of).collect();
        map.retain(|id, _| ids.contains(id));
    }
    for record in records {
        if let Some(entity) = map.get(id_of(&record)) {
            entity.update(cx, |entity, cx| {
                if update(entity, record) {
                    cx.notify();
                }
            });
        } else {
            let id = id_of(&record).clone();
            map.insert(id, cx.new(|_| create(record)));
        }
    }
}
