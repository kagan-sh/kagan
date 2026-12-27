use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use kg_core::{Approval, CoreEvent, Grid, WorkspaceSnapshot};
use kg_domain::{
    Environment, ExtraTerminal, Forks, PendingInteraction, Project, QueuedMessage, Thread,
    ThreadActivity, ThreadId, ThreadIndicator, ThreadRuntime, Visibility,
};
use kg_protocol::{CompactGrid, GridSnapshot, GridUpdate, WorkspaceDelta, WorkspaceState};

use super::types::{GridEntry, RemoteHostClient, RemoteInner, RemoteState, read_lock, write_lock};

impl GridEntry {
    fn new(compact: CompactGrid) -> Self {
        Self {
            grid: Arc::new(compact.to_grid()),
            compact,
            dirty: false,
        }
    }
}

impl RemoteState {
    pub(super) fn new() -> Self {
        Self {
            snapshot: Arc::new(WorkspaceSnapshot {
                generation: 0,
                projects: Vec::new(),
                environments: Vec::new(),
                threads: Vec::new(),
                sections: Vec::new(),
                saved_programs: Vec::new(),
            }),
            host_generation: 0,
            ui_revision: 0,
            thread_projects: HashMap::new(),
            pending: Vec::new(),
            sections: Vec::new(),
            saved_programs: Vec::new(),
            runtimes: HashMap::new(),
            queued: HashMap::new(),
            approvals: Vec::new(),
            grids: HashMap::new(),
        }
    }

    fn rebuild_snapshot(
        &mut self,
        generation: u64,
        projects: Vec<Project>,
        threads: Vec<Thread>,
        environments: Vec<Environment>,
    ) {
        self.host_generation = generation.max(self.host_generation);
        self.ui_revision = self.ui_revision.saturating_add(1).max(self.host_generation);
        self.thread_projects = threads
            .iter()
            .map(|thread| (thread.id.clone(), thread.project_id.clone()))
            .collect();
        let ids: BTreeSet<&ThreadId> = threads.iter().map(|thread| &thread.id).collect();
        self.runtimes.retain(|id, _| ids.contains(id));
        self.queued.retain(|id, _| ids.contains(id));
        self.grids.retain(|(id, _), _| ids.contains(id));
        self.snapshot = Arc::new(WorkspaceSnapshot {
            generation: self.ui_revision,
            projects,
            environments,
            threads,
            sections: self.sections.clone(),
            saved_programs: self.saved_programs.clone(),
        });
    }

    fn bump_ui_revision(&mut self) -> u64 {
        self.ui_revision = self.ui_revision.saturating_add(1);
        let mut snapshot = (*self.snapshot).clone();
        snapshot.generation = self.ui_revision;
        self.snapshot = Arc::new(snapshot);
        self.ui_revision
    }

    fn workspace_state(&self) -> WorkspaceState {
        WorkspaceState {
            generation: self.host_generation,
            projects: self.snapshot.projects.clone(),
            environments: self.snapshot.environments.clone(),
            threads: self.snapshot.threads.clone(),
            sections: self.sections.clone(),
            saved_programs: self.saved_programs.clone(),
        }
    }

    fn replace_workspace(&mut self, state: WorkspaceState) {
        self.sections = state.sections;
        self.saved_programs = state.saved_programs;
        self.rebuild_snapshot(
            state.generation,
            state.projects,
            state.threads,
            state.environments,
        );
    }

    fn set_runtime(&mut self, id: &ThreadId, runtime: ThreadRuntime) {
        let count = runtime.queued;
        self.runtimes.insert(id.clone(), runtime);
        let messages = self.queued.entry(id.clone()).or_default();
        if messages.len() > count {
            messages.truncate(count);
        }
        while messages.len() < count {
            messages.push(QueuedMessage {
                id: messages.len() as u64,
                text: String::new(),
                attachments: Vec::new(),
                origin: None,
            });
        }
    }
}

impl RemoteInner {
    pub(super) fn apply_snapshot(
        &self,
        generation: u64,
        projects: Vec<Project>,
        threads: Vec<Thread>,
        environments: Vec<Environment>,
        pending: Option<Vec<PendingInteraction>>,
    ) {
        let reconnected = self
            .reconnect_pending
            .swap(false, std::sync::atomic::Ordering::AcqRel);
        let revision = {
            let mut state = write_lock(&self.state);
            if reconnected {
                state.host_generation = 0;
            }
            state.rebuild_snapshot(generation, projects, threads, environments);
            if let Some(pending) = pending {
                state.pending = pending;
            }
            state.ui_revision
        };
        let _ = self.bus.publish(CoreEvent::WorkspaceChanged {
            generation: revision,
        });
        if reconnected {
            self.refresh_after_reconnect();
        }
    }

    pub(super) fn apply_pending(&self, pending: Vec<PendingInteraction>) {
        let revision = {
            let mut state = write_lock(&self.state);
            if state.pending == pending {
                state.ui_revision
            } else {
                state.pending = pending;
                state.bump_ui_revision()
            }
        };
        let _ = self.bus.publish(CoreEvent::WorkspaceChanged {
            generation: revision,
        });
    }

    pub(super) fn apply_workspace_state(&self, incoming: &WorkspaceState) {
        let revision = {
            let mut state = write_lock(&self.state);
            state.replace_workspace(incoming.clone());
            state.ui_revision
        };
        let _ = self.bus.publish(CoreEvent::WorkspaceChanged {
            generation: revision,
        });
    }

    pub(super) fn apply_workspace_delta(&self, delta: &WorkspaceDelta) {
        let revision = {
            let mut state = write_lock(&self.state);
            if delta.generation < state.host_generation {
                return;
            }
            let mut workspace = state.workspace_state();
            delta.apply_delta(&mut workspace);
            state.replace_workspace(workspace);
            state.ui_revision
        };
        let _ = self.bus.publish(CoreEvent::WorkspaceChanged {
            generation: revision,
        });
    }

    pub(super) fn apply_thread_runtime(&self, id: &ThreadId, runtime: ThreadRuntime) {
        let revision = {
            let mut state = write_lock(&self.state);
            state.set_runtime(id, runtime);
            state.bump_ui_revision()
        };
        let _ = self.bus.publish(CoreEvent::WorkspaceChanged {
            generation: revision,
        });
    }

    pub(super) fn apply_thread_runtimes(&self, runtimes: HashMap<ThreadId, ThreadRuntime>) {
        let revision = {
            let mut state = write_lock(&self.state);
            for (id, runtime) in runtimes {
                state.set_runtime(&id, runtime);
            }
            state.bump_ui_revision()
        };
        let _ = self.bus.publish(CoreEvent::WorkspaceChanged {
            generation: revision,
        });
    }

    pub(super) fn apply_approvals(&self, approvals: Vec<Approval>) {
        let revision = {
            let mut state = write_lock(&self.state);
            state.approvals = approvals;
            state.bump_ui_revision()
        };
        let _ = self.bus.publish(CoreEvent::WorkspaceChanged {
            generation: revision,
        });
    }

    pub(super) fn remove_approval(&self, id: &kg_domain::PendingInteractionId) {
        let revision = {
            let mut state = write_lock(&self.state);
            let before = state.approvals.len();
            state.approvals.retain(|approval| &approval.id != id);
            if state.approvals.len() == before {
                return;
            }
            state.bump_ui_revision()
        };
        let _ = self.bus.publish(CoreEvent::WorkspaceChanged {
            generation: revision,
        });
    }

    pub(super) fn apply_grid_snapshot(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
        snapshot: &GridSnapshot,
    ) {
        self.store_grid(thread_id, terminal, CompactGrid::from_snapshot(snapshot));
    }

    pub(super) fn apply_compact_grid(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
        compact: &CompactGrid,
    ) {
        self.store_grid(thread_id, terminal, compact.clone());
    }

    pub(super) fn apply_grid_update(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
        update: &GridUpdate,
    ) {
        {
            let mut state = write_lock(&self.state);
            let entry = state
                .grids
                .entry((thread_id.clone(), terminal))
                .or_insert_with(|| GridEntry::new(CompactGrid::default()));
            entry.compact.apply(update);
            entry.grid = Arc::new(entry.compact.to_grid());
            entry.dirty = false;
        }
        let _ = self.bus.publish(CoreEvent::ScreenDirty {
            thread_id: thread_id.clone(),
            extra: terminal,
        });
    }

    fn store_grid(&self, thread_id: &ThreadId, terminal: Option<u32>, compact: CompactGrid) {
        {
            let mut state = write_lock(&self.state);
            state
                .grids
                .insert((thread_id.clone(), terminal), GridEntry::new(compact));
        }
        let _ = self.bus.publish(CoreEvent::ScreenDirty {
            thread_id: thread_id.clone(),
            extra: terminal,
        });
    }

    pub(super) fn grid(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<Arc<Grid>> {
        let (grid, dirty) = {
            let state = read_lock(&self.state);
            match state.grids.get(&(thread_id.clone(), terminal)) {
                Some(entry) => (Some(Arc::clone(&entry.grid)), entry.dirty),
                None => (None, true),
            }
        };
        if dirty && terminal.is_none() {
            self.fetch_grid(thread_id, None);
        }
        grid
    }

    pub(super) fn mark_grids_dirty(&self, thread_id: &ThreadId, terminal: Option<u32>) {
        let mut state = write_lock(&self.state);
        for ((id, number), entry) in &mut state.grids {
            if id != thread_id {
                continue;
            }
            if terminal.is_none() || *number == terminal {
                entry.dirty = true;
            }
        }
    }

    pub(super) fn mark_all_grids_dirty(&self) {
        let mut state = write_lock(&self.state);
        for entry in state.grids.values_mut() {
            entry.dirty = true;
        }
    }

    fn refresh_after_reconnect(&self) {
        let mut keys: Vec<ThreadId> = Vec::new();
        {
            let mut state = write_lock(&self.state);
            for ((thread_id, terminal), entry) in &mut state.grids {
                if terminal.is_none() {
                    entry.dirty = true;
                    if !keys.contains(thread_id) {
                        keys.push(thread_id.clone());
                    }
                }
            }
        }
        for thread_id in keys {
            self.fetch_grid(&thread_id, None);
            let _ = self.bus.publish(CoreEvent::ScreenDirty {
                thread_id,
                extra: None,
            });
        }
    }
}

impl RemoteHostClient {
    pub(super) fn inner(&self) -> &RemoteInner {
        &self.handle.inner
    }

    pub fn apply_thread_runtime(&self, id: &ThreadId, runtime: ThreadRuntime) {
        self.inner().apply_thread_runtime(id, runtime);
    }

    pub fn apply_thread_runtimes(&self, runtimes: HashMap<ThreadId, ThreadRuntime>) {
        self.inner().apply_thread_runtimes(runtimes);
    }

    pub fn apply_approvals(&self, approvals: Vec<Approval>) {
        self.inner().apply_approvals(approvals);
    }

    #[must_use]
    pub fn approvals(&self) -> Vec<Approval> {
        read_lock(&self.inner().state).approvals.clone()
    }

    #[must_use]
    pub fn grid(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<Arc<Grid>> {
        self.inner().grid(thread_id, terminal)
    }

    pub fn apply_compact_grid(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
        compact: &CompactGrid,
    ) {
        self.inner()
            .apply_compact_grid(thread_id, terminal, compact);
    }

    pub fn apply_grid_update(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
        update: &GridUpdate,
    ) {
        self.inner().apply_grid_update(thread_id, terminal, update);
    }
}

pub(super) fn indicator(state: &RemoteState, thread: &Thread, asked: bool) -> ThreadIndicator {
    let runtime = state.runtimes.get(&thread.id);
    if !asked && runtime.is_some_and(|runtime| runtime.resting) {
        return ThreadIndicator::Idle;
    }
    ThreadIndicator::of(
        thread,
        ThreadActivity {
            busy: runtime.map_or(thread.status.live(), |runtime| runtime.busy),
            ended: runtime.is_some_and(|runtime| runtime.ended),
            asked,
        },
    )
}

pub(super) fn runtime_extras(runtime: &ThreadRuntime) -> Vec<ExtraTerminal> {
    runtime
        .extras
        .iter()
        .map(|number| ExtraTerminal {
            number: *number,
            title: None,
        })
        .collect()
}

pub(super) fn forks_from_count(count: usize) -> Forks {
    if count == 0 {
        Forks::None
    } else {
        Forks::Session {
            before: (0..count as u64).collect(),
        }
    }
}

pub(super) fn visible_needs(state: &RemoteState, thread: &Thread, asked: bool) -> bool {
    thread.archived_at.is_none()
        && thread.visibility == Visibility::Visible
        && indicator(state, thread, asked) == ThreadIndicator::Needs
}
