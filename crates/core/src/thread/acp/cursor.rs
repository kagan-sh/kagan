use gpui::{AsyncApp, WeakEntity};
use kg_domain::{Cursor, EventKind, Role, ThreadId};

use super::client::Replay;
use super::map;
use crate::host::database::Result;
use crate::workspace::clock::closed;
use crate::workspace::core::Workspace;

pub(super) async fn align(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    replay: &Replay,
    cx: &mut AsyncApp,
) -> Result<()> {
    if replay.cursors.is_empty() {
        return Ok(());
    }
    let database = crate::workspace::clock::database(this, cx)?;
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
    this.update(cx, |workspace, _| {
        if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
            for (message, seq) in placed {
                acp.placed.insert(message, seq);
            }
        }
    })
    .map_err(closed)?;
    Workspace::refresh(this, cx).await
}

pub(super) async fn cursor_event(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cursor: map::Cursor,
    cx: &mut AsyncApp,
) -> Result<()> {
    let placed = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get(id)
                .and_then(|run| run.acp.as_ref())
                .and_then(|acp| acp.placed.get(&cursor.message).copied())
        })
        .map_err(closed)?;
    if let Some(seq) = placed {
        return place_cursor(this, id, seq, &cursor, cx).await;
    }
    let thread = crate::thread::lookup::thread(this, id, cx)?;
    if !thread.read_with(cx, |thread, _| thread.turn.open()) {
        return Ok(());
    }
    let prompted = this
        .update(cx, |workspace, _| {
            workspace
                .runs
                .get_mut(id)
                .and_then(|run| run.acp.as_mut())
                .and_then(|acp| acp.prompted.take())
        })
        .map_err(closed)?;
    match prompted {
        Some(seq) => {
            this.update(cx, |workspace, _| {
                if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
                    acp.placed.insert(cursor.message.clone(), seq);
                }
            })
            .map_err(closed)?;
            place_cursor(this, id, seq, &cursor, cx).await
        }
        None => this
            .update(cx, |workspace, _| {
                if let Some(acp) = workspace.runs.get_mut(id).and_then(|run| run.acp.as_mut()) {
                    acp.unplaced = Some(cursor);
                }
            })
            .map_err(closed),
    }
}

pub(super) async fn place_cursor(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    seq: u64,
    cursor: &map::Cursor,
    cx: &mut AsyncApp,
) -> Result<()> {
    let database = crate::workspace::clock::database(this, cx)?;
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
    Workspace::refresh(this, cx).await
}
