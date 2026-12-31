use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use kg_domain::{
    Grid, HostProjection, PendingInteraction, QueuedMessage, Sidebar, Thread, ThreadId,
    ThreadIndicator,
};
use kg_protocol::{CompactGrid, GridSnapshot, GridUpdate, WorkspaceDelta, WorkspaceState};
use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrefsSnapshot {
    values: BTreeMap<String, Value>,
}

impl PrefsSnapshot {
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn set(&mut self, key: String, value: Value) {
        self.values.insert(key, value);
    }

    pub fn clear(&mut self) {
        self.values.clear();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CachedGrid {
    compact: CompactGrid,
    grid: Arc<Grid>,
}

impl CachedGrid {
    pub(crate) fn new(compact: CompactGrid) -> Self {
        let grid = Arc::new(compact.to_grid());
        Self { compact, grid }
    }

    fn rebuild(&mut self) {
        self.grid = Arc::new(self.compact.to_grid());
    }
}

impl Default for CachedGrid {
    fn default() -> Self {
        Self::new(CompactGrid::default())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConnectionState {
    #[default]
    Disconnected,
    Connected,
    Reconnecting,
}

pub(crate) const fn connection_tag(state: ConnectionState) -> u8 {
    match state {
        ConnectionState::Disconnected => 0,
        ConnectionState::Connected => 1,
        ConnectionState::Reconnecting => 2,
    }
}

pub(crate) const fn connection_from_tag(tag: u8) -> ConnectionState {
    match tag {
        1 => ConnectionState::Connected,
        2 => ConnectionState::Reconnecting,
        _ => ConnectionState::Disconnected,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClientState {
    pub host: Arc<HostProjection>,
    pub prefs: PrefsSnapshot,
    pub(crate) grids: BTreeMap<(ThreadId, Option<u32>), CachedGrid>,
}

impl ClientState {
    #[must_use]
    pub fn grid_keys(&self) -> Vec<(ThreadId, Option<u32>)> {
        self.grids.keys().cloned().collect()
    }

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
        self.grids
            .get(&(thread_id.clone(), terminal))
            .map(|entry| &entry.compact)
    }

    #[must_use]
    pub fn terminal_version(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<u64> {
        self.terminal_compact(thread_id, terminal)
            .map(|grid| grid.meta.version)
    }

    #[must_use]
    pub fn terminal_grid_arc(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
    ) -> Option<Arc<Grid>> {
        self.grids
            .get(&(thread_id.clone(), terminal))
            .map(|entry| Arc::clone(&entry.grid))
    }

    #[must_use]
    pub fn terminal_grid(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<Grid> {
        self.terminal_grid_arc(thread_id, terminal)
            .map(|grid| (*grid).clone())
    }

    pub(crate) fn apply_delta(&mut self, delta: &WorkspaceDelta) -> bool {
        if delta.generation < self.host.generation {
            return false;
        }
        let host = Arc::make_mut(&mut self.host);
        let mut state = WorkspaceState {
            generation: host.generation,
            projects: std::mem::take(&mut host.projects),
            environments: std::mem::take(&mut host.environments),
            threads: std::mem::take(&mut host.threads),
            sections: std::mem::take(&mut host.sections),
            saved_programs: std::mem::take(&mut host.saved_programs),
            thread_runtimes: std::mem::take(&mut host.thread_runtimes),
            queued: std::mem::take(&mut host.queued),
        };
        delta.apply_delta(&mut state);
        host.generation = state.generation;
        host.projects = state.projects;
        host.environments = state.environments;
        host.threads = state.threads;
        host.sections = state.sections;
        host.saved_programs = state.saved_programs;
        host.thread_runtimes = state.thread_runtimes;
        host.queued = state.queued;
        true
    }

    pub(crate) fn apply_pending(&mut self, pending: Vec<PendingInteraction>) {
        let host = Arc::make_mut(&mut self.host);
        host.pending_interactions = pending
            .iter()
            .filter(|item| !item.thread_id.0.is_empty())
            .cloned()
            .collect();
        host.standalone_approvals = pending
            .iter()
            .filter(|item| item.thread_id.0.is_empty())
            .cloned()
            .collect();
        host.pending = pending;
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
        self.grids
            .insert((thread_id.clone(), terminal), CachedGrid::new(grid));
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
            let Some(entry) = self.grids.get_mut(&key) else {
                return GridApply::NeedFull {
                    thread_id,
                    terminal,
                };
            };
            if update.version < entry.compact.meta.version {
                return GridApply::Ignored;
            }
            entry.compact.apply(update);
            entry.rebuild();
            return GridApply::Applied {
                thread_id,
                terminal,
                version: entry.compact.meta.version,
                full,
            };
        }
        let entry = self.grids.entry(key).or_default();
        entry.compact.apply(update);
        entry.rebuild();
        let version = entry.compact.meta.version;
        GridApply::Applied {
            thread_id,
            terminal,
            version,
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
