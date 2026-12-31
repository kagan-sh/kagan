use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kg_domain::{
    ApprovalDetail, EnvironmentId, EnvironmentProvider, EnvironmentStatus, PendingInteraction,
    PendingInteractionId, ProjectId, QueuedMessage, SavedProgram, ThreadActivity, ThreadId,
    ThreadIndicator, Timestamp,
};

use crate::workspace::WorkspaceCx;
use crate::workspace::screens::remember;
use crate::{Environment, Project, Thread, bus::WorkspaceSnapshot};
use kg_store::ScreenRow;

use super::Workspace;

pub(crate) const GRACE: i64 = 10_000;
const ARCHIVE_PURGE_MS: i64 = 60_000;

impl Workspace {
    pub(crate) fn sweep_due(&self, at: Timestamp) -> bool {
        let archived_before = at.0.saturating_sub(GRACE);
        if self.threads.values().any(|thread| {
            thread
                .record
                .archived_at
                .is_some_and(|archived| archived.0 <= archived_before)
                && (thread.running()
                    || self.runs.get(&thread.record.id).is_some_and(|run| {
                        matches!(run.shown, Some(crate::thread::Shown::Ended(_)))
                            || !self.extras(&thread.record.id).is_empty()
                    }))
        }) {
            return true;
        }
        let in_use: HashSet<&EnvironmentId> = self
            .threads
            .values()
            .filter(|thread| thread.record.archived_at.is_none())
            .filter_map(|thread| thread.record.environment_id.as_ref())
            .collect();
        self.environments.values().any(|environment| {
            let record = environment.record();
            if record.status != EnvironmentStatus::Ready || !record.provider.managed() {
                return false;
            }
            if self.removing_projects.contains(&record.project_id) {
                return false;
            }
            if record.provider == EnvironmentProvider::Personal {
                return record.retire_at.is_some();
            }
            if in_use.contains(&record.id) {
                record.retire_at.is_some()
            } else {
                record.retire_at.is_none_or(|retire| retire.0 <= at.0)
            }
        })
    }

    pub(crate) fn replace_environment(
        &mut self,
        record: kg_domain::Environment,
        cx: &mut WorkspaceCx,
    ) -> bool {
        let Some(environment) = self.environments.get_mut(&record.id) else {
            return false;
        };
        if environment.record == record {
            return true;
        }
        environment.record = record;
        self.changed(cx);
        true
    }

    pub(crate) fn replace_project(
        &mut self,
        record: kg_domain::Project,
        cx: &mut WorkspaceCx,
    ) -> bool {
        let Some(project) = self.projects.get_mut(&record.id) else {
            return false;
        };
        if project.record == record {
            return true;
        }
        project.record = record;
        self.changed(cx);
        true
    }

    pub(crate) fn replace_projects(
        &mut self,
        records: Vec<kg_domain::Project>,
        cx: &mut WorkspaceCx,
    ) {
        self.sync_projects(records);
        self.changed(cx);
    }

    fn sync_projects(&mut self, records: Vec<kg_domain::Project>) {
        sync_map(
            &mut self.projects,
            records,
            |record: &kg_domain::Project| &record.id,
            |project, record| {
                if project.record == record {
                    return false;
                }
                project.record = record;
                true
            },
            |record| Project { record },
        );
    }

    pub(crate) fn archive_purge_due(&self, at: Timestamp) -> bool {
        self.archived_purge_at
            .is_none_or(|last| at.0.saturating_sub(last.0) >= ARCHIVE_PURGE_MS)
    }

    pub(crate) fn mark_archive_purge(&mut self, at: Timestamp) {
        self.archived_purge_at = Some(at);
    }
}

impl Workspace {
    #[must_use]
    pub fn sections(&self) -> &[kg_domain::Section] {
        &self.sections
    }
    #[must_use]
    pub fn snapshot(&self) -> Arc<WorkspaceSnapshot> {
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
                .map(|project| project.record().clone())
                .collect(),
            environments: self
                .environments
                .values()
                .map(|environment| environment.record().clone())
                .collect(),
            threads: self
                .threads
                .values()
                .map(|thread| thread.record().clone())
                .collect(),
            sections: self.sections.clone(),
            saved_programs: self.saved_programs.clone(),
        });
        *cached = Some(Arc::clone(&snapshot));
        snapshot
    }
    #[must_use]
    pub fn sidebar(&self) -> kg_domain::Sidebar {
        kg_domain::Sidebar::new(
            self.projects
                .values()
                .map(|project| project.record().clone())
                .collect(),
            self.sections.clone(),
            self.threads
                .values()
                .map(|thread| thread.record().clone())
                .collect(),
        )
    }
    #[must_use]
    pub fn project(&self, id: &ProjectId) -> Option<&Project> {
        self.projects.get(id)
    }
    #[must_use]
    pub fn thread(&self, id: &ThreadId) -> Option<&Thread> {
        self.threads.get(id)
    }
    #[must_use]
    pub fn is_resting(&self, id: &ThreadId) -> bool {
        self.threads.get(id).is_some_and(|thread| thread.resting)
    }
    #[must_use]
    pub fn thread_indicator(&self, thread: &kg_domain::Thread) -> ThreadIndicator {
        let asked = self.pending.values().any(
            |waiting| matches!(&waiting.kind, super::WaitingKind::Thread(id) if id == &thread.id),
        );
        self.thread_indicator_with(thread, asked)
    }
    #[must_use]
    pub fn thread_busy(&self, id: &ThreadId) -> bool {
        self.threads
            .get(id)
            .is_some_and(|thread| thread.busy() || thread.turn.open())
            || self.runs.get(id).is_some_and(|run| run.queue.draining())
    }

    #[must_use]
    pub fn thread_runtime(&self, id: &ThreadId) -> Option<kg_domain::ThreadRuntime> {
        let thread = self.threads.get(id)?;
        let forks = match thread.forks() {
            kg_domain::Forks::None => 0,
            kg_domain::Forks::Session { before } => before.len(),
        };
        Some(kg_domain::ThreadRuntime {
            busy: thread.busy(),
            resting: thread.resting,
            ended: self.program_ended(id),
            recovery: self.recovery_line(id),
            end_line: self.end_line(id),
            stopped_line: self.stopped_line(id),
            queued: self.queued(id).len(),
            extras: self
                .extras(id)
                .into_iter()
                .map(|extra| extra.number)
                .collect(),
            forks,
        })
    }
    #[must_use]
    pub fn thread_runtimes(&self) -> BTreeMap<ThreadId, kg_domain::ThreadRuntime> {
        self.threads
            .keys()
            .filter_map(|id| self.thread_runtime(id).map(|runtime| (id.clone(), runtime)))
            .collect()
    }
    #[must_use]
    pub fn queued_messages(&self) -> BTreeMap<ThreadId, Vec<QueuedMessage>> {
        self.runs
            .iter()
            .filter(|(id, _)| self.threads.contains_key(*id))
            .filter_map(|(id, run)| {
                let rows = run.queue.rows();
                (!rows.is_empty()).then(|| (id.clone(), rows.to_vec()))
            })
            .collect()
    }
    #[must_use]
    pub fn thread_pending_interactions(&self) -> Vec<PendingInteraction> {
        let mut interactions: Vec<_> = self
            .pending
            .values()
            .filter_map(|waiting| match &waiting.kind {
                super::WaitingKind::Thread(thread_id) => self
                    .threads
                    .get(thread_id)
                    .is_some_and(|thread| thread.record.archived_at.is_none())
                    .then(|| waiting.interaction.clone()),
                super::WaitingKind::Standalone(_) => None,
            })
            .collect();
        interactions.sort_by(|left, right| {
            left.created_at
                .0
                .cmp(&right.created_at.0)
                .then_with(|| left.id.0.cmp(&right.id.0))
        });
        interactions
    }
    #[must_use]
    pub fn standalone_pending_approvals(&self) -> Vec<PendingInteraction> {
        let mut approvals: Vec<_> = self
            .pending
            .values()
            .filter_map(|waiting| match &waiting.kind {
                super::WaitingKind::Standalone(_) => Some(waiting.interaction.clone()),
                super::WaitingKind::Thread(_) => None,
            })
            .collect();
        approvals.sort_by(|left, right| {
            left.created_at
                .0
                .cmp(&right.created_at.0)
                .then_with(|| left.id.0.cmp(&right.id.0))
        });
        approvals
    }
    #[must_use]
    pub fn interaction_title(
        &self,
        thread_id: Option<&ThreadId>,
        id: &PendingInteractionId,
    ) -> Option<String> {
        let waiting = self.pending.get(id)?;
        match (thread_id, &waiting.kind) {
            (Some(thread), super::WaitingKind::Thread(waiting_thread))
                if thread == waiting_thread =>
            {
                Some(waiting.interaction.title.clone())
            }
            (None, super::WaitingKind::Standalone(_)) => Some(waiting.interaction.title.clone()),
            _ => None,
        }
    }
    #[must_use]
    pub fn interaction_detail(
        &self,
        thread_id: Option<&ThreadId>,
        id: &PendingInteractionId,
    ) -> Option<ApprovalDetail> {
        let waiting = self.pending.get(id)?;
        match (thread_id, &waiting.kind) {
            (Some(thread), super::WaitingKind::Thread(waiting_thread))
                if thread == waiting_thread =>
            {
                waiting.interaction.detail.clone()
            }
            (None, super::WaitingKind::Standalone(_)) => waiting.interaction.detail.clone(),
            _ => None,
        }
    }
    fn recovery_line(&self, id: &ThreadId) -> Option<String> {
        if !self.recovery(id) {
            return None;
        }
        self.screen_note(id)
            .map(str::to_owned)
            .or_else(|| self.end_line(id))
    }
    #[must_use]
    pub fn thread_indicators(&self) -> HashMap<ThreadId, ThreadIndicator> {
        let asked: HashSet<&ThreadId> = self
            .pending
            .values()
            .filter_map(|waiting| match &waiting.kind {
                super::WaitingKind::Thread(id) => Some(id),
                super::WaitingKind::Standalone(_) => None,
            })
            .collect();
        self.threads
            .iter()
            .map(|(id, thread)| {
                (
                    id.clone(),
                    self.thread_indicator_with(thread.record(), asked.contains(id)),
                )
            })
            .collect()
    }
    #[must_use]
    pub fn thread_indicator_with(
        &self,
        thread: &kg_domain::Thread,
        asked: bool,
    ) -> ThreadIndicator {
        if !asked && self.is_resting(&thread.id) {
            return ThreadIndicator::Idle;
        }
        ThreadIndicator::of(
            thread,
            ThreadActivity {
                busy: self.thread(&thread.id).is_some_and(crate::Thread::busy),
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
    pub fn needs_count(&self) -> usize {
        let asked = (!self.pending.is_empty()).then(|| self.asked_threads());
        self.threads
            .values()
            .filter(|thread| {
                let record = thread.record();
                record.archived_at.is_none()
                    && record.visibility == kg_domain::Visibility::Visible
                    && self.thread_indicator_with(
                        record,
                        asked
                            .as_ref()
                            .is_some_and(|asked| asked.contains(&record.id)),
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
    #[must_use]
    pub fn thread_records(&self) -> Vec<kg_domain::Thread> {
        self.threads
            .values()
            .map(|thread| thread.record().clone())
            .collect()
    }
    /// Whether the archived delete is removing threads and shrinking the file.
    #[must_use]
    pub fn freeing_space(&self) -> bool {
        self.freeing_space
    }
    #[cfg(any(test, feature = "test"))]
    pub fn pretend_forks(&mut self, id: &ThreadId, forks: kg_domain::Forks, cx: &mut WorkspaceCx) {
        let _ = cx;
        self.touch();
        if let Some(thread) = self.threads.get_mut(id) {
            thread.forks = forks;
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
    pub fn environment(&self, id: &EnvironmentId) -> Option<&Environment> {
        self.environments.get(id)
    }
    /// The folders kagan works in: each project's, and each environment's.
    #[must_use]
    pub fn folders(&self) -> Vec<PathBuf> {
        self.projects
            .values()
            .map(|project| project.record().path.clone())
            .chain(
                self.environments
                    .values()
                    .map(|environment| environment.record().path.clone()),
            )
            .collect()
    }
    pub(crate) fn touch(&mut self) {
        self.refresh.generation += 1;
        self.invalidate_snapshot();
    }
    pub(crate) fn mark_resting(&mut self, id: &ThreadId, cx: &mut WorkspaceCx) {
        let marked = self.threads.get_mut(id).is_some_and(|thread| {
            let marked = !thread.resting;
            thread.resting = true;
            marked
        });
        if marked {
            self.changed(cx);
        }
    }
    pub(crate) fn release_archived(
        &mut self,
        records: &[kg_domain::Thread],
        archived_before: i64,
        cx: &mut WorkspaceCx,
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
            let mut released = false;
            if let Some(run) = self.runs.get_mut(&record.id) {
                let ended = matches!(run.shown, Some(crate::thread::Shown::Ended(_)));
                dropped |= ended;
                released = run.release();
                if !released && ended {
                    self.touch();
                }
            }
            if released {
                self.changed(cx);
            }
            if let Some(thread) = self.threads.get(&record.id)
                && thread.running()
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

    #[cfg(test)]
    pub(crate) fn refresh_calls(&self) -> u64 {
        self.refresh.calls
    }
}

#[cfg(any(test, feature = "test"))]
impl Workspace {
    fn pretend_turn(&mut self, id: &ThreadId, signal: crate::thread::turn_state::Signal) {
        if let Some(thread) = self.threads.get_mut(id) {
            let now = self.runtime.now();
            thread.turn.apply(signal, now);
            thread.busy = thread.turn.open();
        }
    }

    pub fn pretend_chat(&mut self, id: &ThreadId, cx: &mut WorkspaceCx) {
        self.run_mut(id).acp = Some(crate::thread::fake::connect(&self.runtime));
        self.pretend_turn(id, crate::thread::turn_state::Signal::Prompt);
        self.watch.wake();
        self.changed(cx);
    }

    pub fn pretend_idle_chat(&mut self, id: &ThreadId, cx: &mut WorkspaceCx) {
        self.run_mut(id).acp = Some(crate::thread::fake::connect(&self.runtime));
        self.pretend_turn(id, crate::thread::turn_state::Signal::PromptDone);
        let id = id.clone();
        cx.spawn(move |handle| async move {
            crate::thread::queue::drain(&handle, &id).await;
        });
        self.watch.wake();
        self.changed(cx);
    }

    pub fn pretend_resting(&mut self, id: &ThreadId, cx: &mut WorkspaceCx) {
        if let Some(thread) = self.threads.get_mut(id) {
            thread.record.status = kg_domain::ThreadStatus::Idle;
            thread.resting = true;
        }
        self.changed(cx);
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
    pub(super) icon_stamps: BTreeMap<PathBuf, (std::time::SystemTime, u64)>,
}

pub(super) fn apply(
    workspace: &mut Workspace,
    loaded: Loaded,
    cx: &mut WorkspaceCx,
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
        icon_stamps,
    } = loaded;
    workspace.sections = sections;
    workspace.saved_programs = saved;
    workspace.saved_icons = icons;
    workspace.saved_icon_stamps = icon_stamps;
    workspace.sync_projects(projects);
    sync_map(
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
    );
    sync_map(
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
    );
    for (id, thread) in &mut workspace.threads {
        let forks = forks.get(id).cloned().unwrap_or_default();
        thread.forks = forks;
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
    workspace.emit_changed(cx);
    unshown
}

fn sync_map<K, R, E>(
    map: &mut BTreeMap<K, E>,
    records: Vec<R>,
    id_of: impl Fn(&R) -> &K,
    update: impl Fn(&mut E, R) -> bool,
    create: impl Fn(R) -> E,
) where
    K: Ord + Clone + std::hash::Hash,
{
    {
        let ids: HashSet<&K> = records.iter().map(&id_of).collect();
        map.retain(|id, _| ids.contains(id));
    }
    for record in records {
        if let Some(entity) = map.get_mut(id_of(&record)) {
            update(entity, record);
        } else {
            let id = id_of(&record).clone();
            map.insert(id, create(record));
        }
    }
}
