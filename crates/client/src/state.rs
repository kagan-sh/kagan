use std::collections::{BTreeMap, HashMap};

use kg_domain::{
    Grid, HostProjection, PendingInteraction, QueuedMessage, Sidebar, Thread, ThreadId,
    ThreadIndicator,
};
use kg_protocol::{CompactGrid, GridSnapshot, GridUpdate, WorkspaceDelta, WorkspaceState};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientState {
    pub host: HostProjection,
    pub grids: BTreeMap<(ThreadId, Option<u32>), CompactGrid>,
}

impl ClientState {
    #[must_use]
    pub fn sidebar(&self) -> Sidebar {
        self.host.sidebar()
    }

    #[must_use]
    pub fn thread_indicator(&self, thread: &Thread) -> ThreadIndicator {
        self.host.thread_indicator(thread)
    }

    #[must_use]
    pub fn thread_indicators(&self) -> HashMap<ThreadId, ThreadIndicator> {
        self.host.thread_indicators()
    }

    #[must_use]
    pub fn visible_needs(&self) -> Vec<ThreadId> {
        self.host.visible_needs()
    }

    #[must_use]
    pub fn needs_count(&self) -> usize {
        self.host.needs_count()
    }

    #[must_use]
    pub fn busy_threads(&self) -> usize {
        self.host.busy_threads()
    }

    #[must_use]
    pub fn thread(&self, id: &ThreadId) -> Option<&Thread> {
        self.host.thread(id)
    }

    #[must_use]
    pub fn queued(&self, id: &ThreadId) -> &[QueuedMessage] {
        self.host.queued.get(id).map_or(&[], Vec::as_slice)
    }

    #[must_use]
    pub fn terminal_compact(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
    ) -> Option<&CompactGrid> {
        self.grids.get(&(thread_id.clone(), terminal))
    }

    #[must_use]
    pub fn terminal_grid(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<Grid> {
        self.terminal_compact(thread_id, terminal)
            .map(compact_to_grid)
    }

    pub(crate) fn apply_delta(&mut self, delta: &WorkspaceDelta) -> bool {
        if delta.generation < self.host.generation {
            return false;
        }
        let mut state = WorkspaceState {
            generation: self.host.generation,
            projects: std::mem::take(&mut self.host.projects),
            environments: std::mem::take(&mut self.host.environments),
            threads: std::mem::take(&mut self.host.threads),
            sections: std::mem::take(&mut self.host.sections),
            saved_programs: std::mem::take(&mut self.host.saved_programs),
        };
        delta.apply_delta(&mut state);
        self.host.generation = state.generation;
        self.host.projects = state.projects;
        self.host.environments = state.environments;
        self.host.threads = state.threads;
        self.host.sections = state.sections;
        self.host.saved_programs = state.saved_programs;
        true
    }

    pub(crate) fn apply_pending(&mut self, pending: Vec<PendingInteraction>) {
        self.host.pending_interactions = pending
            .iter()
            .filter(|item| !item.thread_id.0.is_empty())
            .cloned()
            .collect();
        self.host.standalone_approvals = pending
            .iter()
            .filter(|item| item.thread_id.0.is_empty())
            .cloned()
            .collect();
        self.host.pending = pending;
    }

    pub(crate) fn apply_grid_snapshot(
        &mut self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
        snapshot: &GridSnapshot,
    ) -> u64 {
        let mut grid = CompactGrid::from_snapshot(snapshot);
        grid.terminal = terminal;
        let version = grid.meta.version;
        self.grids.insert((thread_id.clone(), terminal), grid);
        version
    }

    pub(crate) fn apply_grid_update(&mut self, update: &GridUpdate) -> GridApply {
        let Some(thread_id) = update.thread_id.clone() else {
            return GridApply::Ignored;
        };
        let terminal = update.terminal;
        let full = update.full;
        let key = (thread_id.clone(), terminal);
        if !full {
            let Some(grid) = self.grids.get_mut(&key) else {
                return GridApply::NeedFull {
                    thread_id,
                    terminal,
                };
            };
            if update.version < grid.meta.version {
                return GridApply::Ignored;
            }
            grid.apply(update);
            return GridApply::Applied {
                thread_id,
                terminal,
                version: grid.meta.version,
                full,
            };
        }
        let grid = self.grids.entry(key).or_default();
        grid.apply(update);
        GridApply::Applied {
            thread_id,
            terminal,
            version: grid.meta.version,
            full,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum GridApply {
    Applied {
        thread_id: ThreadId,
        terminal: Option<u32>,
        version: u64,
        full: bool,
    },
    NeedFull {
        thread_id: ThreadId,
        terminal: Option<u32>,
    },
    Ignored,
}

fn compact_to_grid(compact: &CompactGrid) -> Grid {
    compact.to_grid()
}
