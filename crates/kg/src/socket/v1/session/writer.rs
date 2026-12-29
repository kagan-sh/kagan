use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use async_channel::Receiver;
use kg_domain::ThreadId;
use kg_protocol::{
    Capabilities, CompactGrid, HostEvent, HostFrame, WorkspaceDelta, WorkspaceState, encode_line,
};
use tokio::sync::watch;

use crate::socket::v1::transport::Outgoing;

pub(super) trait WriterSession: Send + Sync + 'static {
    fn writer_closed(&self) -> bool;
    fn writer_capabilities(&self) -> &Capabilities;
    fn writer_next(&self) -> Option<WriteItem>;
    fn writer_disconnect(&self);
}

pub(super) enum WriteItem {
    Frame {
        line: String,
        workspace: Option<WorkspaceState>,
    },
    Workspace(WorkspaceState),
    Grid {
        thread_id: ThreadId,
        terminal: Option<u32>,
        grid: CompactGrid,
    },
    ForgetTerminal(ThreadId),
}

#[derive(Default)]
struct WriterState {
    last_workspace: Option<WorkspaceState>,
    last_grids: HashMap<(ThreadId, Option<u32>), CompactGrid>,
}

pub(super) fn spawn_writer<S: WriterSession>(
    session: Arc<S>,
    mut outgoing: Outgoing,
    wake: Receiver<()>,
    mut cancel: watch::Receiver<bool>,
) {
    super::super::transport::spawn_task(async move {
        let mut state = WriterState::default();
        loop {
            if session.writer_closed() {
                break;
            }
            let Some(item) = session.writer_next() else {
                let continue_waiting = tokio::select! {
                    biased;
                    changed = cancel.changed() => changed.is_ok() && !*cancel.borrow(),
                    result = wake.recv() => result.is_ok(),
                };
                if !continue_waiting {
                    break;
                }
                continue;
            };
            if write_item(
                session.as_ref(),
                &mut outgoing,
                &mut cancel,
                &mut state,
                item,
            )
            .await
            .is_err()
            {
                break;
            }
        }
        session.writer_disconnect();
    });
}

async fn write_item<S: WriterSession>(
    session: &S,
    outgoing: &mut Outgoing,
    cancel: &mut watch::Receiver<bool>,
    state: &mut WriterState,
    item: WriteItem,
) -> std::result::Result<(), ()> {
    match item {
        WriteItem::Frame { line, workspace } => {
            write_or_cancel(outgoing, &line, cancel).await?;
            if let Some(workspace) = workspace {
                state.last_workspace = Some(workspace);
            }
            Ok(())
        }
        WriteItem::Workspace(workspace) => {
            write_workspace(session, outgoing, cancel, state, workspace).await
        }
        WriteItem::Grid {
            thread_id,
            terminal,
            grid,
        } => write_grid(outgoing, cancel, state, thread_id, terminal, grid).await,
        WriteItem::ForgetTerminal(thread_id) => {
            state
                .last_grids
                .retain(|(thread, _), _| thread != &thread_id);
            Ok(())
        }
    }
}

async fn write_workspace<S: WriterSession>(
    session: &S,
    outgoing: &mut Outgoing,
    cancel: &mut watch::Receiver<bool>,
    state: &mut WriterState,
    workspace: WorkspaceState,
) -> std::result::Result<(), ()> {
    let frames = workspace_frames(
        session.writer_capabilities(),
        state.last_workspace.as_ref(),
        &workspace,
    );
    for frame in &frames {
        let mut line = encode_line(frame).map_err(|_| ())?;
        line.push('\n');
        write_or_cancel(outgoing, &line, cancel).await?;
    }
    if !frames.is_empty() {
        state.last_workspace = Some(workspace);
    }
    Ok(())
}

async fn write_grid(
    outgoing: &mut Outgoing,
    cancel: &mut watch::Receiver<bool>,
    state: &mut WriterState,
    thread_id: ThreadId,
    terminal: Option<u32>,
    grid: CompactGrid,
) -> std::result::Result<(), ()> {
    let key = (thread_id.clone(), terminal);
    let update = match state.last_grids.get(&key) {
        Some(previous) if !grid_reset(previous, &grid) => {
            CompactGrid::diff_for(thread_id, previous, &grid)
        }
        _ => CompactGrid::full_update(thread_id, &grid),
    };
    let frame = HostFrame::Event(HostEvent::GridUpdate(update));
    let mut line = encode_line(&frame).map_err(|_| ())?;
    line.push('\n');
    write_or_cancel(outgoing, &line, cancel).await?;
    state.last_grids.insert(key, grid);
    Ok(())
}

async fn write_or_cancel(
    outgoing: &mut Outgoing,
    line: &str,
    cancel: &mut watch::Receiver<bool>,
) -> std::result::Result<(), ()> {
    tokio::select! {
        biased;
        _ = cancel.changed() => Err(()),
        result = outgoing.write_line(line) => result.map_err(|_| ()),
    }
}

fn grid_reset(previous: &CompactGrid, current: &CompactGrid) -> bool {
    current.meta.version < previous.meta.version
        || (current.meta.version == previous.meta.version && current != previous)
}

fn workspace_frames(
    capabilities: &Capabilities,
    previous: Option<&WorkspaceState>,
    current: &WorkspaceState,
) -> Vec<HostFrame> {
    if let Some(previous) = previous {
        if previous.generation >= current.generation {
            return Vec::new();
        }
        if capabilities.workspace_deltas
            && current.generation == previous.generation.saturating_add(1)
        {
            return vec![HostFrame::Event(HostEvent::WorkspaceDelta(
                workspace_delta(Some(previous), current),
            ))];
        }
    }
    let reset = previous
        .is_some_and(|previous| current.generation != previous.generation.saturating_add(1));
    let mut frames = Vec::new();
    if reset {
        frames.push(HostFrame::Event(HostEvent::Resync {
            generation: current.generation,
        }));
    }
    frames.push(HostFrame::Event(HostEvent::WorkspaceChanged {
        generation: current.generation,
        projects: current.projects.clone(),
        threads: current.threads.clone(),
        environments: current.environments.clone(),
        sections: current.sections.clone(),
        saved_programs: current.saved_programs.clone(),
        thread_runtimes: current.thread_runtimes.clone(),
        queued: current.queued.clone(),
    }));
    frames
}

fn workspace_delta(previous: Option<&WorkspaceState>, current: &WorkspaceState) -> WorkspaceDelta {
    let default_state = WorkspaceState::default();
    let previous = previous.unwrap_or(&default_state);
    let mut delta = WorkspaceDelta {
        generation: current.generation,
        ..WorkspaceDelta::default()
    };
    diff(
        &previous.projects,
        &current.projects,
        &|item: &kg_domain::Project| item.id.clone(),
        &mut delta.upserted_projects,
        &mut delta.removed_projects,
    );
    diff(
        &previous.environments,
        &current.environments,
        &|item: &kg_domain::Environment| item.id.clone(),
        &mut delta.upserted_environments,
        &mut delta.removed_environments,
    );
    diff(
        &previous.threads,
        &current.threads,
        &|item: &kg_domain::Thread| item.id.clone(),
        &mut delta.upserted_threads,
        &mut delta.removed_threads,
    );
    diff(
        &previous.sections,
        &current.sections,
        &|item: &kg_domain::Section| item.id.clone(),
        &mut delta.upserted_sections,
        &mut delta.removed_sections,
    );
    diff(
        &previous.saved_programs,
        &current.saved_programs,
        &|item: &kg_domain::SavedProgram| item.name.clone(),
        &mut delta.upserted_saved_programs,
        &mut delta.removed_saved_programs,
    );
    diff_map(
        &previous.thread_runtimes,
        &current.thread_runtimes,
        &mut delta.upserted_thread_runtimes,
        &mut delta.removed_thread_runtimes,
    );
    diff_map(
        &previous.queued,
        &current.queued,
        &mut delta.upserted_queued,
        &mut delta.removed_queued,
    );
    delta
}

fn diff<T, K>(
    previous: &[T],
    current: &[T],
    key: &impl Fn(&T) -> K,
    upserted: &mut Vec<T>,
    removed: &mut Vec<K>,
) where
    T: Clone + PartialEq,
    K: Clone + Eq + std::hash::Hash,
{
    let previous_by_key: HashMap<K, &T> = previous.iter().map(|item| (key(item), item)).collect();
    for item in current {
        let item_key = key(item);
        match previous_by_key.get(&item_key) {
            Some(previous) if *previous == item => {}
            _ => upserted.push(item.clone()),
        }
    }
    let current_keys: HashSet<K> = current.iter().map(key).collect();
    for item in previous {
        let item_key = key(item);
        if !current_keys.contains(&item_key) {
            removed.push(item_key);
        }
    }
}

fn diff_map<T: Clone + PartialEq>(
    previous: &BTreeMap<kg_domain::ThreadId, T>,
    current: &BTreeMap<kg_domain::ThreadId, T>,
    upserted: &mut BTreeMap<kg_domain::ThreadId, T>,
    removed: &mut Vec<kg_domain::ThreadId>,
) {
    for (id, item) in current {
        if previous.get(id) != Some(item) {
            upserted.insert(id.clone(), item.clone());
        }
    }
    for id in previous.keys() {
        if !current.contains_key(id) {
            removed.push(id.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kg_protocol::{CompactRow, HostFrame, StyledSpan, decode_line};
    use tokio::io::{AsyncBufReadExt as _, BufReader};

    fn grid(version: u64, row0: &str, changed: &str) -> CompactGrid {
        let mut grid = CompactGrid::default();
        grid.meta.version = version;
        grid.rows = (0..60)
            .map(|row| CompactRow {
                spans: vec![StyledSpan {
                    text: if row == 0 {
                        row0.to_owned()
                    } else {
                        format!("{changed} row {row}")
                    },
                    ..StyledSpan::default()
                }],
            })
            .collect();
        grid
    }

    #[tokio::test]
    async fn writer_keeps_row_zero_when_a_late_frame_changes_other_rows() {
        let (client, server) = tokio::io::duplex(1 << 20);
        let mut outgoing = Outgoing::Plain(Box::pin(server));
        let (cancel, mut cancelled) = tokio::sync::watch::channel(false);
        let mut state = WriterState::default();
        let thread = ThreadId("thr".into());
        let first = grid(1, "ROW0-KEPT", "frame");
        let second = grid(2, "ROW0-KEPT", "after");
        super::write_grid(
            &mut outgoing,
            &mut cancelled,
            &mut state,
            thread.clone(),
            None,
            first,
        )
        .await
        .unwrap();
        super::write_grid(
            &mut outgoing,
            &mut cancelled,
            &mut state,
            thread.clone(),
            None,
            second,
        )
        .await
        .unwrap();
        super::write_or_cancel(&mut outgoing, "sentinel\n", &mut cancelled)
            .await
            .unwrap();
        drop(cancel);
        let mut reader = BufReader::new(client);
        let mut applied = CompactGrid::default();
        let mut line = String::new();
        reader.read_line(&mut line).await.unwrap();
        let HostFrame::Event(HostEvent::GridUpdate(update)) = decode_line(&line).unwrap() else {
            panic!("expected a grid update");
        };
        assert!(update.full);
        applied.apply(&update);
        line.clear();
        reader.read_line(&mut line).await.unwrap();
        let HostFrame::Event(HostEvent::GridUpdate(update)) = decode_line(&line).unwrap() else {
            panic!("expected a grid update");
        };
        assert!(!update.full);
        assert_eq!(update.rows.len(), 59, "row zero is already current");
        assert!(update.rows.iter().all(|diff| diff.row > 0));
        applied.apply(&update);
        let row0: String = applied.rows[0]
            .spans
            .iter()
            .map(|span| span.text.as_str())
            .collect();
        assert!(row0.contains("ROW0-KEPT"), "{row0}");
    }

    struct NoSession(Capabilities);

    impl WriterSession for NoSession {
        fn writer_closed(&self) -> bool {
            false
        }

        fn writer_capabilities(&self) -> &Capabilities {
            &self.0
        }

        fn writer_next(&self) -> Option<WriteItem> {
            None
        }

        fn writer_disconnect(&self) {}
    }

    #[tokio::test]
    async fn forgetting_a_terminal_drops_its_last_grid() {
        let mut state = WriterState::default();
        let thread = ThreadId("thr".into());
        let other = ThreadId("thr_other".into());
        let key = (thread.clone(), None);
        let kept = (other.clone(), None);
        state.last_grids.insert(key.clone(), CompactGrid::default());
        state
            .last_grids
            .insert(kept.clone(), CompactGrid::default());
        let session = NoSession(Capabilities::default());
        let mut outgoing = Outgoing::Plain(Box::pin(tokio::io::sink()));
        let (_cancel, mut cancelled) = tokio::sync::watch::channel(false);
        write_item(
            &session,
            &mut outgoing,
            &mut cancelled,
            &mut state,
            WriteItem::ForgetTerminal(thread),
        )
        .await
        .unwrap();
        assert!(!state.last_grids.contains_key(&key));
        assert!(state.last_grids.contains_key(&kept));
    }
}
