use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, AppContext as _, AsyncApp, Context, Entity, WeakEntity};
use kg_domain::{
    EnvironmentId, ProjectId, SavedProgram, ThreadActivity, ThreadId, ThreadIndicator,
};

use super::handle::{database, time};
use crate::common::closed;
use crate::host::database::Result;
use crate::workspace::screens::remember;
use crate::{Environment, Project, Thread, bus::WorkspaceSnapshot};
use kg_store::ScreenRow;

use super::{News, Workspace, WorkspaceEvent};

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
    pub fn thread_indicators(&self, cx: &App) -> HashMap<ThreadId, ThreadIndicator> {
        let asked: HashSet<&ThreadId> = self
            .pending
            .values()
            .filter_map(|waiting| match &waiting.kind {
                super::WaitingKind::Thread(id) => Some(id),
                super::WaitingKind::Standalone(_) => None,
            })
            .collect();
        let ended: HashSet<&ThreadId> = self
            .runs
            .iter()
            .filter(|(_, run)| run.end.as_ref().is_some_and(crate::end::End::shows_mark))
            .map(|(id, _)| id)
            .collect();
        self.threads
            .iter()
            .map(|(id, thread)| {
                let thread = thread.read(cx);
                let indicator = ThreadIndicator::of(
                    thread.record(),
                    ThreadActivity {
                        busy: thread.busy(),
                        ended: ended.contains(id),
                        asked: asked.contains(id),
                    },
                );
                (id.clone(), indicator)
            })
            .collect()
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
        let asked = (!self.pending.is_empty()).then(|| self.asked_threads());
        self.threads
            .values()
            .filter(|thread| {
                let record = thread.read(cx).record();
                record.archived_at.is_none()
                    && record.visibility == kg_domain::Visibility::Visible
                    && self.thread_indicator_with(
                        record,
                        asked
                            .as_ref()
                            .is_some_and(|asked| asked.contains(&record.id)),
                        cx,
                    ) == ThreadIndicator::Needs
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
    pub(crate) fn release_archived(
        &mut self,
        records: &[kg_domain::Thread],
        archived_before: i64,
        cx: &mut Context<Self>,
    ) -> (Vec<ThreadId>, bool) {
        let mut retiring = Vec::new();
        let mut dropped = false;
        for record in records {
            if record
                .archived_at
                .is_none_or(|archived| archived.0 > archived_before)
            {
                continue;
            }
            if let Some(run) = self.runs.get_mut(&record.id) {
                let ended = matches!(run.shown, Some(crate::thread::Shown::Ended(_)));
                dropped |= ended;
                if run.release() {
                    cx.emit(WorkspaceEvent::Changed);
                    self.touch();
                } else if ended {
                    self.touch();
                }
            }
            if let Some(thread) = self.threads.get(&record.id)
                && thread.read(cx).running()
            {
                retiring.push(record.id.clone());
            }
        }
        (retiring, dropped)
    }
    #[cfg(test)]
    pub(crate) fn refresh_generation(&self) -> u64 {
        self.refresh.generation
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
        let database = database(this, cx)?;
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
            } else {
                workspace.invalidate_snapshot();
            }
            // A thread's own clock is its log's, so a watcher reading `updatedAt` sees a stall.
            if let Some(thread) = workspace.threads.get(&thread_id) {
                thread.update(cx, |thread, _| {
                    thread.record.updated_at = thread.record.updated_at.max(at);
                });
            }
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
            (workspace.tell_parent)(workspace, &thread_id, News::Events(&events), cx);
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

#[cfg(any(test, feature = "test"))]
impl Workspace {
    fn pretend_turn(
        &mut self,
        id: &ThreadId,
        signal: crate::thread::turn_state::Signal,
        cx: &mut Context<Self>,
    ) {
        if let Some(thread) = self.threads.get(id) {
            let now = self.runtime.now();
            thread.update(cx, |thread, cx| {
                thread.turn.apply(signal, now);
                thread.busy = thread.turn.open();
                cx.notify();
            });
        }
    }

    pub fn pretend_chat(&mut self, id: &ThreadId, cx: &mut Context<Self>) {
        self.run_mut(id).acp = Some(crate::thread::fake::connect(&self.runtime));
        self.pretend_turn(id, crate::thread::turn_state::Signal::Prompt, cx);
        self.watch.wake();
    }

    pub fn pretend_idle_chat(&mut self, id: &ThreadId, cx: &mut Context<Self>) {
        self.run_mut(id).acp = Some(crate::thread::fake::connect(&self.runtime));
        self.pretend_turn(id, crate::thread::turn_state::Signal::PromptDone, cx);
        let id = id.clone();
        cx.spawn(async move |this, cx| {
            let handle = crate::workspace::WorkspaceHandle::new(&this, cx);
            crate::thread::queue::drain(&handle, &id).await;
        })
        .detach();
        self.watch.wake();
    }
}

pub(super) struct Loaded {
    pub(super) projects: Vec<kg_domain::Project>,
    pub(super) environments: Vec<kg_domain::Environment>,
    pub(super) threads: Vec<kg_domain::Thread>,
    pub(super) sections: Vec<kg_domain::Section>,
    pub(super) endings: Vec<(ThreadId, Vec<kg_domain::EventKind>)>,
    pub(super) screens: Vec<ScreenRow>,
    pub(super) forks: HashMap<ThreadId, kg_domain::Forks>,
    pub(super) saved: Vec<SavedProgram>,
    pub(super) icons: BTreeMap<PathBuf, Arc<[u8]>>,
}

pub(super) fn apply(
    workspace: &mut Workspace,
    loaded: Loaded,
    cx: &mut Context<Workspace>,
) -> Vec<ScreenRow> {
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
