use std::{collections::HashMap, sync::Arc};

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
    }));
    frames
}

fn workspace_delta(previous: Option<&WorkspaceState>, current: &WorkspaceState) -> WorkspaceDelta {
    let default_state = WorkspaceState::default();
    let previous = previous.unwrap_or(&default_state);
    WorkspaceDelta {
        generation: current.generation,
        upserted_projects: current.projects.clone(),
        removed_projects: removed(&previous.projects, &current.projects, |item| {
            item.id.clone()
        }),
        upserted_environments: current.environments.clone(),
        removed_environments: removed(&previous.environments, &current.environments, |item| {
            item.id.clone()
        }),
        upserted_threads: current.threads.clone(),
        removed_threads: removed(&previous.threads, &current.threads, |item| item.id.clone()),
        upserted_sections: current.sections.clone(),
        removed_sections: removed(&previous.sections, &current.sections, |item| {
            item.id.clone()
        }),
        upserted_saved_programs: current.saved_programs.clone(),
        removed_saved_programs: removed(
            &previous.saved_programs,
            &current.saved_programs,
            |item| item.name.clone(),
        ),
    }
}

fn removed<T, K: Clone + PartialEq>(
    previous: &[T],
    current: &[T],
    key: impl Fn(&T) -> K,
) -> Vec<K> {
    previous
        .iter()
        .map(&key)
        .filter(|item| !current.iter().any(|next| key(next) == *item))
        .collect()
}
