use std::collections::{BTreeMap, HashMap};

use kg_domain::{
    Grid, HostProjection, PendingInteraction, QueuedMessage, Sidebar, Thread, ThreadId,
    ThreadIndicator,
};
use kg_protocol::{
    CompactGrid, CompactRow, GridCell, GridSnapshot, GridUpdate, GridWeight, WorkspaceDelta,
};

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
        self.host
            .projects
            .retain(|item| !delta.removed_projects.contains(&item.id));
        self.host
            .environments
            .retain(|item| !delta.removed_environments.contains(&item.id));
        self.host
            .threads
            .retain(|item| !delta.removed_threads.contains(&item.id));
        self.host
            .sections
            .retain(|item| !delta.removed_sections.contains(&item.id));
        self.host
            .saved_programs
            .retain(|item| !delta.removed_saved_programs.contains(&item.name));
        upsert(
            &mut self.host.projects,
            delta.upserted_projects.clone(),
            |item| item.id.clone(),
        );
        upsert(
            &mut self.host.environments,
            delta.upserted_environments.clone(),
            |item| item.id.clone(),
        );
        upsert(
            &mut self.host.threads,
            delta.upserted_threads.clone(),
            |item| item.id.clone(),
        );
        upsert(
            &mut self.host.sections,
            delta.upserted_sections.clone(),
            |item| item.id.clone(),
        );
        upsert(
            &mut self.host.saved_programs,
            delta.upserted_saved_programs.clone(),
            |item| item.name.clone(),
        );
        self.host.generation = delta.generation;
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

    pub(crate) fn apply_grid_update(
        &mut self,
        update: &GridUpdate,
    ) -> Option<(ThreadId, Option<u32>, u64, bool)> {
        let thread_id = update.thread_id.clone()?;
        let terminal = update.terminal;
        let grid = self.grids.entry((thread_id.clone(), terminal)).or_default();
        let full = update.row_count.is_some() && update.meta.is_some();
        if !full && update.version < grid.meta.version {
            return None;
        }
        grid.apply(update);
        Some((thread_id, terminal, grid.meta.version, full))
    }
}

fn upsert<T, K: PartialEq>(items: &mut Vec<T>, incoming: Vec<T>, key: impl Fn(&T) -> K) {
    for item in incoming {
        let item_key = key(&item);
        if let Some(existing) = items.iter_mut().find(|existing| key(existing) == item_key) {
            *existing = item;
        } else {
            items.push(item);
        }
    }
}

fn compact_to_grid(compact: &CompactGrid) -> Grid {
    let snapshot = GridSnapshot {
        lines: compact.rows.iter().map(compact_cells).collect(),
        cursor: compact.meta.cursor,
        app_cursor: compact.meta.app_cursor,
        bracketed_paste: compact.meta.bracketed_paste,
        mouse: compact.meta.mouse,
        selection: compact.meta.selection.clone(),
        wrapped: compact.meta.wrapped.clone(),
        hyperlinks: compact.meta.hyperlinks.clone(),
        display_offset: compact.meta.display_offset,
        history_size: compact.meta.history_size,
        version: compact.meta.version,
    };
    Grid::from(snapshot)
}

fn compact_cells(row: &CompactRow) -> Vec<GridCell> {
    row.spans
        .iter()
        .flat_map(|span| {
            let weight = match span {
                span if span.bold => GridWeight::Bold,
                span if span.dim => GridWeight::Dim,
                _ => GridWeight::Normal,
            };
            let (fg, bg) = if span.inverse {
                (span.bg, span.fg)
            } else {
                (span.fg, span.bg)
            };
            span.text.chars().enumerate().map(move |(index, c)| {
                let zerowidth = span
                    .zerowidth
                    .iter()
                    .find_map(|(offset, chars)| (*offset == index).then(|| chars.clone()))
                    .unwrap_or_default();
                GridCell {
                    c,
                    zerowidth,
                    fg,
                    bg,
                    weight,
                    italic: span.italic,
                    underline: span.underline,
                    strikeout: span.strikeout,
                }
            })
        })
        .collect()
}
