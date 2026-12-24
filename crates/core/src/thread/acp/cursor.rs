use kg_domain::{Cursor, EventKind, Role, ThreadId};

use super::event::Replay;
use super::map;
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

pub(super) async fn align(handle: &WorkspaceHandle, id: &ThreadId, replay: &Replay) -> Result<()> {
    if replay.cursors.is_empty() {
        return Ok(());
    }
    let database = handle.database()?;
    let lookup = id.clone();
    let rows: Vec<(u64, String)> = database
        .call(move |store| {
            let events = store.events(
                &lookup,
                kg_store::SeqRange::ALL,
                None,
                kg_domain::Order::Asc,
                Some("message"),
            )?;
            Ok(events
                .into_iter()
                .filter_map(|event| match event.kind {
                    EventKind::Message {
                        role: Role::User,
                        text,
                        ..
                    } => Some((event.seq, text)),
                    _ => None,
                })
                .collect())
        })
        .await?;
    if replay.messages.len() > rows.len() {
        return Ok(());
    }
    let offset = rows.len() - replay.messages.len();
    let aligned =
        replay
            .messages
            .iter()
            .zip(rows.iter().skip(offset))
            .all(|((_, replayed), (_, stored))| {
                stored.trim().is_empty() || replayed.trim().contains(stored.trim())
            });
    if !aligned {
        return Ok(());
    }
    let mut by_seq: std::collections::BTreeMap<u64, Cursor> = std::collections::BTreeMap::new();
    let mut placed: Vec<(String, u64)> = Vec::new();
    for cursor in &replay.cursors {
        let Some(at) = replay
            .messages
            .iter()
            .position(|(id, _)| id.as_deref() == Some(cursor.message.as_str()))
        else {
            return Ok(());
        };
        let seq = rows[offset + at].0;
        placed.push((cursor.message.clone(), seq));
        if cursor.fork {
            by_seq.insert(seq, cursor.point.clone());
        } else {
            by_seq.remove(&seq);
        }
    }
    let points: Vec<(u64, Cursor)> = by_seq.into_iter().collect();
    let Some(conversation) = database.conversation(id).await? else {
        return Ok(());
    };
    let lookup = id.clone();
    database
        .call(move |store| store.replace_fork_points(&lookup, &conversation, &points))
        .await?;
    handle.update(|workspace, _| {
        if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
            for (message, seq) in placed {
                acp.placed.insert(message, seq);
            }
        }
    })?;
    handle.refresh().await
}

pub(super) async fn cursor_event(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    cursor: map::Cursor,
) -> Result<()> {
    let placed = handle.update(|workspace, _| {
        workspace
            .runs
            .get(id)
            .and_then(|run| run.acp.as_ref())
            .and_then(|acp| acp.placed.get(&cursor.message).copied())
    })?;
    if let Some(seq) = placed {
        return place_cursor(handle, id, seq, &cursor).await;
    }
    let thread = handle.thread(id)?;
    if !handle.read_entity(&thread, |thread, _| thread.turn.open()) {
        return Ok(());
    }
    let prompted = handle.update(|workspace, _| {
        workspace
            .runs
            .get_mut(id)
            .and_then(|run| run.acp.as_mut())
            .and_then(|acp| acp.prompted.take())
    })?;
    match prompted {
        Some(seq) => {
            handle.update(|workspace, _| {
                if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
                    acp.placed.insert(cursor.message.clone(), seq);
                }
            })?;
            place_cursor(handle, id, seq, &cursor).await
        }
        None => handle.update(|workspace, _| {
            if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
                acp.unplaced = Some(cursor);
            }
        }),
    }
}

pub(super) async fn place_cursor(
    handle: &WorkspaceHandle,
    id: &ThreadId,
    seq: u64,
    cursor: &map::Cursor,
) -> Result<()> {
    let database = handle.database()?;
    let Some(conversation) = database.conversation(id).await? else {
        return Ok(());
    };
    let lookup = id.clone();
    let point = cursor.point.clone();
    let fork = cursor.fork;
    database
        .call(move |store| {
            if fork {
                store.put_fork_point(&lookup, seq, &conversation, &point)
            } else {
                store.drop_fork_point(&lookup, seq)
            }
        })
        .await?;
    handle.refresh().await
}
