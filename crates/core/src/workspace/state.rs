use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, AppContext as _, AsyncApp, Context, Entity, WeakEntity};
use kg_domain::{EnvironmentId, ProjectId, SavedProgram, ThreadId};

use crate::host::database::Result;
use crate::workspace::clock::{closed, time};
use crate::workspace::screens::{remember, restore_unshown};
use crate::{Environment, Project, Thread};

use super::{Workspace, WorkspaceEvent};

impl Workspace {
    #[must_use]
    pub fn sections(&self) -> &[kg_domain::Section] {
        &self.sections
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
    pub(crate) async fn refresh(this: &WeakEntity<Self>, cx: &mut AsyncApp) -> Result<()> {
        let (projects_before, environments_before, threads_before) = local_snapshot(this, cx)?;
        let database = crate::workspace::database(this, cx)?;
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
        let (saved, icons) = saved_icons(&database, cx).await?;
        let unshown = this
            .update(cx, |workspace, cx| {
                workspace.sections = sections;
                workspace.saved_programs = saved;
                workspace.saved_icons = icons;
                sync_entities(
                    &mut workspace.projects,
                    projects
                        .into_iter()
                        .map(|record| (record.id.clone(), record))
                        .collect(),
                    &projects_before,
                    |project: &Project| &project.record,
                    |project, record, _| project.record = record,
                    |record| Project { record },
                    cx,
                );
                sync_entities(
                    &mut workspace.environments,
                    environments
                        .into_iter()
                        .map(|record| (record.id.clone(), record))
                        .collect(),
                    &environments_before,
                    |environment: &Environment| &environment.record,
                    |environment, record, _| environment.record = record,
                    |record| Environment { record },
                    cx,
                );
                sync_entities(
                    &mut workspace.threads,
                    threads
                        .into_iter()
                        .map(|record| (record.id.clone(), record))
                        .collect(),
                    &threads_before,
                    |thread: &Thread| &thread.record,
                    |thread, record, _| thread.record = record,
                    Thread::new,
                    cx,
                );
                for (id, fork) in &forks {
                    if let Some(thread) = workspace.threads.get(id)
                        && thread.read(cx).forks != *fork
                    {
                        thread.update(cx, |thread, cx| {
                            thread.forks = fork.clone();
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
                        workspace.run_mut(&id).end = Some(end);
                    }
                }
                let unshown = remember(workspace, screens);
                cx.emit(WorkspaceEvent::Changed);
                cx.notify();
                unshown
            })
            .map_err(closed)?;
        restore_unshown(this, unshown, cx).await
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
                let project_id = store
                    .thread(&id)?
                    .ok_or(kg_store::Error::NotFound {
                        what: "thread",
                        id: id.to_string(),
                    })?
                    .project_id;
                let events = store.append_events(&id, at, kinds)?;
                if started {
                    store.delete_screen(&id)?;
                }
                Ok((project_id, events))
            })
            .await?;
        let seqs: Vec<u64> = events.iter().map(|event| event.seq).collect();
        this.update(cx, |workspace, cx| {
            // A thread's own clock is its log's, so a watcher reading `updatedAt` sees a stall.
            if let Some(thread) = workspace.threads.get(&thread_id) {
                thread.update(cx, |thread, _| {
                    thread.record.updated_at = thread.record.updated_at.max(at);
                });
            }
            let mut newest = Vec::new();
            let mut run = None;
            for event in &events {
                if matches!(event.kind, kg_domain::EventKind::Started) {
                    run = Some(event.seq);
                }
                if matches!(
                    event.kind,
                    kg_domain::EventKind::Stopped
                        | kg_domain::EventKind::Exited { .. }
                        | kg_domain::EventKind::Failed { .. }
                ) {
                    newest.push(event.kind.clone());
                }
            }
            newest.reverse();
            if let Some(seq) = run {
                workspace.run_mut(&thread_id).begin(seq);
            }
            if let Some(end) = crate::end::End::from_newest(&newest) {
                workspace.run_mut(&thread_id).end = Some(end);
            }
            crate::thread::notify::after(workspace, &thread_id, &events, cx);
            for event in events {
                cx.emit(WorkspaceEvent::Event {
                    event: Box::new(event),
                    project_id: project_id.clone(),
                });
            }
            cx.notify();
        })
        .map_err(closed)?;
        Ok(seqs)
    }
}

async fn saved_icons(
    database: &crate::host::database::Database,
    cx: &mut AsyncApp,
) -> Result<(Vec<SavedProgram>, BTreeMap<PathBuf, Arc<[u8]>>)> {
    let saved = database.call(|store| store.saved_programs()).await?;
    let icon_paths: Vec<PathBuf> = saved
        .iter()
        .filter_map(|program| program.icon.clone())
        .collect();
    let icons = cx
        .background_executor()
        .spawn(async move {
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

type Snapshot = (
    BTreeMap<ProjectId, kg_domain::Project>,
    BTreeMap<EnvironmentId, kg_domain::Environment>,
    BTreeMap<ThreadId, kg_domain::Thread>,
);

fn local_snapshot(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Result<Snapshot> {
    this.read_with(cx, |workspace, cx| {
        (
            workspace
                .projects
                .iter()
                .map(|(id, project)| (id.clone(), project.read(cx).record.clone()))
                .collect(),
            workspace
                .environments
                .iter()
                .map(|(id, environment)| (id.clone(), environment.read(cx).record.clone()))
                .collect(),
            workspace
                .threads
                .iter()
                .map(|(id, thread)| (id.clone(), thread.read(cx).record.clone()))
                .collect(),
        )
    })
    .map_err(closed)
}

fn sync_entities<K, R, E: 'static>(
    map: &mut BTreeMap<K, Entity<E>>,
    records: Vec<(K, R)>,
    before: &BTreeMap<K, R>,
    record_of: impl Fn(&E) -> &R,
    update: impl Fn(&mut E, R, &mut Context<E>),
    create: impl Fn(R) -> E,
    cx: &mut App,
) where
    K: Ord + Clone,
    R: PartialEq,
{
    let ids: BTreeSet<K> = records.iter().map(|(id, _)| id.clone()).collect();
    map.retain(|id, entity| {
        ids.contains(id)
            || before
                .get(id)
                .is_none_or(|old| record_of(entity.read(cx)) != old)
    });
    for (id, record) in records {
        if let Some(entity) = map.get(&id) {
            if before
                .get(&id)
                .is_some_and(|old| record_of(entity.read(cx)) == old)
            {
                entity.update(cx, |entity, cx| {
                    update(entity, record, cx);
                    cx.notify();
                });
            }
        } else if !before.contains_key(&id) {
            map.insert(id, cx.new(|_| create(record)));
        }
    }
}
