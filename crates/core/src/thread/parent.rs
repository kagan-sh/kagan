use gpui_kit::{AsyncApp, WeakEntity};
use kg_domain::{MAX_THREAD_HIERARCHY_DEPTH, OpError, OpResult, Thread, ThreadId};

use crate::Workspace;
use crate::host::database::{Database, Result};
use crate::workspace::missing;

use super::thread;

pub(super) async fn set_parent(
    this: &WeakEntity<Workspace>,
    database: Database,
    id: ThreadId,
    parent_thread_id: Option<ThreadId>,
    cx: &mut AsyncApp,
) -> Result<OpResult> {
    let lookup = id.clone();
    let lookup_parent = parent_thread_id.clone();
    let (record, parent, threads) = database
        .call(move |store| {
            Ok((
                store.thread(&lookup)?,
                lookup_parent
                    .as_ref()
                    .map(|parent| store.thread(parent))
                    .transpose()?,
                store.all_threads()?,
            ))
        })
        .await?;
    let record = record.ok_or_else(|| missing("thread", &id))?;
    if record.archived_at.is_some() {
        return Err(OpError::Invalid(
            "restore the thread before changing its parent".into(),
        ));
    }
    let section = match &parent_thread_id {
        Some(parent_id) => {
            let parent = parent
                .flatten()
                .ok_or_else(|| missing("thread", parent_id))?;
            if parent.archived_at.is_some() {
                return Err(OpError::Invalid("the parent thread is archived".into()));
            }
            if parent.project_id != record.project_id {
                return Err(OpError::Invalid(
                    "move the thread to that project first".into(),
                ));
            }
            if parent_id == &id {
                return Err(OpError::Invalid("a thread cannot be its own parent".into()));
            }
            let depth = attach_depth(&threads, &id, parent_id)?;
            if depth + subtree_depth(&threads, &id) > MAX_THREAD_HIERARCHY_DEPTH {
                return Err(OpError::Invalid(format!(
                    "child thread depth exceeds the limit of {MAX_THREAD_HIERARCHY_DEPTH}"
                )));
            }
            None
        }
        None => record
            .parent_thread_id
            .as_ref()
            .and_then(|old| threads.iter().find(|thread| &thread.id == old))
            .and_then(|old| old.section_id.clone()),
    };
    let stored = id.clone();
    let stored_parent = parent_thread_id.clone();
    database
        .call(move |store| {
            store.set_thread_parent(&stored, stored_parent.as_ref(), section.as_ref())
        })
        .await?;
    Workspace::refresh(this, cx).await?;
    Ok(OpResult::Thread(
        thread(this, &id, cx)?.read_with(cx, |thread, _| thread.record.clone()),
    ))
}

fn attach_depth(
    threads: &[Thread],
    id: &ThreadId,
    parent_id: &ThreadId,
) -> std::result::Result<usize, OpError> {
    let mut depth = 1;
    let mut current = parent_id;
    loop {
        if current == id {
            return Err(OpError::Invalid("thread hierarchy cycle detected".into()));
        }
        let next = threads
            .iter()
            .find(|thread| &thread.id == current)
            .and_then(|thread| thread.parent_thread_id.as_ref());
        let Some(next) = next else {
            return Ok(depth);
        };
        depth += 1;
        current = next;
    }
}

fn subtree_depth(threads: &[Thread], id: &ThreadId) -> usize {
    threads
        .iter()
        .filter(|thread| thread.parent_thread_id.as_ref() == Some(id))
        .map(|thread| subtree_depth(threads, &thread.id))
        .max()
        .map_or(1, |below| below + 1)
}
