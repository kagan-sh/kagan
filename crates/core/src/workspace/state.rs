use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, AppContext as _, AsyncApp, Context, Entity, WeakEntity};
use kg_domain::{
    EnvironmentId, ProjectId, SavedProgram, ThreadActivity, ThreadId, ThreadIndicator,
};
use kg_store::ScreenRow;
use tokio::sync::oneshot;

use crate::host::database::{Database, Result};
use crate::runtime::Runtime;
use crate::workspace::clock::{closed, time};
use crate::workspace::screens::{remember, restore_unshown};
use crate::{Environment, Project, Thread, bus::WorkspaceSnapshot};

use super::{Workspace, WorkspaceEvent};

const STALE_SETTLE: Duration = Duration::from_millis(100);

#[derive(Default)]
pub(crate) struct Refresh {
    pub(crate) generation: u64,
    running: bool,
    calls: u64,
    waiters: Vec<(u64, oneshot::Sender<Result<()>>)>,
    #[cfg(any(test, feature = "test"))]
    pub(crate) hold_reached: BTreeMap<super::Hold, async_channel::Sender<()>>,
}

impl Workspace {
    #[must_use]
    pub fn sections(&self) -> &[kg_domain::Section] {
        &self.sections
    }
    #[must_use]
    pub fn snapshot(&self, cx: &App) -> Arc<WorkspaceSnapshot> {
        let generation = self.snapshot_generation;
        let mut cached = kg_process::lock(&self.snapshot);
        if let Some(hit) = cached.as_ref().filter(|s| s.generation == generation) {
            return Arc::clone(hit);
        }
        let snapshot = Arc::new(WorkspaceSnapshot {
            generation,
            projects: self
                .projects
                .values()
                .map(|project| project.read(cx).record().clone())
                .collect(),
            environments: self
                .environments
                .values()
                .map(|environment| environment.read(cx).record().clone())
                .collect(),
            threads: self
                .threads
                .values()
                .map(|thread| thread.read(cx).record().clone())
                .collect(),
            sections: self.sections.clone(),
            saved_programs: self.saved_programs.clone(),
        });
        *cached = Some(Arc::clone(&snapshot));
        snapshot
    }
    #[must_use]
    pub fn sidebar(&self, cx: &App) -> kg_domain::Sidebar {
        kg_domain::Sidebar::new(
            self.projects
                .values()
                .map(|project| project.read(cx).record().clone())
                .collect(),
            self.sections.clone(),
            self.threads
                .values()
                .map(|thread| thread.read(cx).record().clone())
                .collect(),
        )
    }
    #[must_use]
    pub fn project(&self, id: &ProjectId) -> Option<&Entity<Project>> {
        self.projects.get(id)
    }
    #[must_use]
    pub fn thread(&self, id: &ThreadId) -> Option<&Entity<Thread>> {
        self.threads.get(id)
    }
    #[must_use]
    pub fn thread_indicator(&self, thread: &kg_domain::Thread, cx: &App) -> ThreadIndicator {
        let asked = self.pending.values().any(
            |waiting| matches!(&waiting.kind, super::WaitingKind::Thread(id) if id == &thread.id),
        );
        self.thread_indicator_with(thread, asked, cx)
    }
    #[must_use]
    pub fn thread_indicator_with(
        &self,
        thread: &kg_domain::Thread,
        asked: bool,
        cx: &App,
    ) -> ThreadIndicator {
        ThreadIndicator::of(
            thread,
            ThreadActivity {
                busy: self
                    .thread(&thread.id)
                    .is_some_and(|thread| thread.read(cx).busy()),
                ended: self.program_ended(&thread.id),
                asked,
            },
        )
    }
    #[must_use]
    pub fn asked_threads(&self) -> BTreeSet<&ThreadId> {
        self.pending
            .values()
            .filter_map(|waiting| match &waiting.kind {
                super::WaitingKind::Thread(id) => Some(id),
                super::WaitingKind::Standalone(_) => None,
            })
            .collect()
    }
    #[must_use]
    pub fn needs_count(&self, cx: &App) -> usize {
        if self.pending.is_empty() {
            return self
                .threads
                .values()
                .filter(|thread| {
                    let record = thread.read(cx).record();
                    record.archived_at.is_none()
                        && record.visibility == kg_domain::Visibility::Visible
                        && self.thread_indicator_with(record, false, cx) == ThreadIndicator::Needs
                })
                .count();
        }
        let asked = self.asked_threads();
        self.threads
            .values()
            .filter(|thread| {
                let record = thread.read(cx).record();
                record.archived_at.is_none()
                    && record.visibility == kg_domain::Visibility::Visible
                    && self.thread_indicator_with(record, asked.contains(&record.id), cx)
                        == ThreadIndicator::Needs
            })
            .count()
    }
    pub fn active_pending_interactions(
        &self,
    ) -> impl Future<Output = Option<Vec<kg_domain::PendingInteraction>>> + use<> {
        let database = self.database.clone();
        async move {
            database
                .call(|store| store.active_pending_interactions())
                .await
                .ok()
        }
    }
    pub fn thread_entities(&self) -> impl Iterator<Item = &Entity<Thread>> {
        self.threads.values()
    }
    #[must_use]
    pub fn thread_records(&self, cx: &App) -> Vec<kg_domain::Thread> {
        self.threads
            .values()
            .map(|thread| thread.read(cx).record().clone())
            .collect()
    }
    /// Whether the archived delete is removing threads and shrinking the file.
    #[must_use]
    pub fn freeing_space(&self) -> bool {
        self.freeing_space
    }
    #[cfg(any(test, feature = "test"))]
    pub fn pretend_forks(&mut self, id: &ThreadId, forks: kg_domain::Forks, cx: &mut App) {
        self.touch();
        if let Some(thread) = self.threads.get(id) {
            thread.update(cx, |thread, cx| {
                thread.forks = forks;
                cx.notify();
            });
        }
    }
    #[must_use]
    pub fn saved_programs(&self) -> &[SavedProgram] {
        &self.saved_programs
    }
    #[must_use]
    pub fn is_saved_acp(&self, line: &str) -> bool {
        let line = line.trim();
        self.saved_programs
            .iter()
            .any(|saved| saved.acp && saved.line.trim() == line)
    }
    #[must_use]
    pub fn saved_icon_for_line(&self, line: &str) -> Option<Arc<[u8]>> {
        let line = line.trim();
        self.saved_programs
            .iter()
            .filter(|saved| saved.line.trim() == line)
            .filter_map(|saved| saved.icon.as_ref())
            .find_map(|path| self.saved_icon(path))
    }
    #[must_use]
    pub fn saved_icon(&self, path: &Path) -> Option<Arc<[u8]>> {
        self.saved_icons.get(path).cloned()
    }
    #[must_use]
    pub fn environment(&self, id: &EnvironmentId) -> Option<&Entity<Environment>> {
        self.environments.get(id)
    }
    /// The folders kagan works in: each project's, and each environment's.
    #[must_use]
    pub fn folders(&self, cx: &App) -> Vec<PathBuf> {
        self.projects
            .values()
            .map(|project| project.read(cx).record().path.clone())
            .chain(
                self.environments
                    .values()
                    .map(|environment| environment.read(cx).record().path.clone()),
            )
            .collect()
    }
    pub(crate) fn touch(&mut self) {
        self.refresh.generation += 1;
        self.invalidate_snapshot();
    }
    #[cfg(test)]
    pub(crate) fn refresh_generation(&self) -> u64 {
        self.refresh.generation
    }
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
            restore_unshown(this, unshown, cx).await?;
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
    pub(crate) async fn events(
        this: &WeakEntity<Self>,
        id: ThreadId,
        kinds: Vec<kg_domain::EventKind>,
        cx: &mut AsyncApp,
    ) -> Result<()> {
        let at = time(this, cx)?;
        Self::events_at(this, id, at, kinds, cx).await.map(|_| ())
    }
    pub(crate) async fn events_at(
        this: &WeakEntity<Self>,
        id: ThreadId,
        at: kg_domain::Timestamp,
        kinds: Vec<kg_domain::EventKind>,
        cx: &mut AsyncApp,
    ) -> Result<Vec<u64>> {
        let database = crate::workspace::database(this, cx)?;
        let started = kinds
            .iter()
            .any(|kind| matches!(kind, kg_domain::EventKind::Started));
        let thread_id = id.clone();
        let (project_id, events) = database
            .call(move |store| {
                let project_id =
                    store
                        .thread_project_id(&id)?
                        .ok_or(kg_store::Error::NotFound {
                            what: "thread",
                            id: id.to_string(),
                        })?;
                let events = store.append_events(&id, at, kinds)?;
                if started {
                    store.delete_screen(&id)?;
                }
                Ok((project_id, events))
            })
            .await?;
        let seqs: Vec<u64> = events.iter().map(|event| event.seq).collect();
        let structural = events.iter().any(|event| {
            matches!(
                event.kind,
                kg_domain::EventKind::Created
                    | kg_domain::EventKind::Started
                    | kg_domain::EventKind::Stopped
                    | kg_domain::EventKind::Idle
                    | kg_domain::EventKind::Waiting
                    | kg_domain::EventKind::Exited { .. }
                    | kg_domain::EventKind::Failed { .. }
                    | kg_domain::EventKind::Archived
                    | kg_domain::EventKind::Unarchived
                    | kg_domain::EventKind::Deleted
                    | kg_domain::EventKind::TurnStarted
                    | kg_domain::EventKind::TurnEnded { .. }
                    | kg_domain::EventKind::Rewound { .. }
                    | kg_domain::EventKind::Answered { .. }
            )
        });
        this.update(cx, |workspace, cx| {
            if structural {
                workspace.touch();
            }
            // A thread's own clock is its log's, so a watcher reading `updatedAt` sees a stall.
            if let Some(thread) = workspace.threads.get(&thread_id) {
                thread.update(cx, |thread, _| {
                    thread.record.updated_at = thread.record.updated_at.max(at);
                });
            }
            workspace.invalidate_snapshot();
            let run = events
                .iter()
                .rev()
                .find(|event| matches!(event.kind, kg_domain::EventKind::Started))
                .map(|event| event.seq);
            if let Some(seq) = run {
                workspace.run_mut(&thread_id).begin(seq);
            }
            if let Some(end) = crate::end::End::from_newest_events(&events) {
                workspace.run_mut(&thread_id).end = Some(end);
            }
            crate::thread::notify::after(workspace, &thread_id, &events, cx);
            for event in events {
                cx.emit(WorkspaceEvent::Event {
                    event: Box::new(event),
                    project_id: project_id.clone(),
                });
            }
            if structural {
                cx.notify();
            }
        })
        .map_err(closed)?;
        Ok(seqs)
    }
}

struct Loaded {
    projects: Vec<kg_domain::Project>,
    environments: Vec<kg_domain::Environment>,
    threads: Vec<kg_domain::Thread>,
    sections: Vec<kg_domain::Section>,
    endings: Vec<(ThreadId, Vec<kg_domain::EventKind>)>,
    screens: Vec<ScreenRow>,
    forks: std::collections::HashMap<ThreadId, kg_domain::Forks>,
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
                if let Ok((canonical, bytes)) =
                    crate::host::saved_program::read_validated_icon(&path)
                {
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
