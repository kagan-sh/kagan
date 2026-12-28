use std::collections::BTreeSet;

use kg_domain::ThreadId;
use kg_store::Store;
use tokio::sync::OwnedMutexGuard;

use crate::common::missing;
use crate::host::database::Result;
use crate::workspace::WorkspaceHandle;

pub(crate) fn resume_threads(store: &Store) -> kg_store::Result<BTreeSet<ThreadId>> {
    Ok(store.resting_threads()?.into_iter().collect())
}

pub(crate) fn set_resume_threads(store: &Store, ids: &BTreeSet<ThreadId>) -> kg_store::Result<()> {
    store.set_resting_threads(&ids.iter().cloned().collect::<Vec<_>>())
}

pub(crate) fn remember_resume(store: &Store, ids: &[ThreadId]) -> kg_store::Result<()> {
    for id in ids {
        store.set_thread_resting(id, true)?;
    }
    Ok(())
}

pub(crate) fn forget_resume(store: &Store, ids: &[ThreadId]) -> kg_store::Result<()> {
    for id in ids {
        store.set_thread_resting(id, false)?;
    }
    Ok(())
}

pub(crate) fn is_resting(handle: &WorkspaceHandle, id: &ThreadId) -> Result<bool> {
    handle.read(|workspace, _| workspace.is_resting(id))
}

pub(crate) async fn gate(handle: &WorkspaceHandle, id: &ThreadId) -> Result<OwnedMutexGuard<()>> {
    let gate = handle
        .update(|workspace, _| workspace.threads.get(id).map(|thread| thread.wake.clone()))?
        .ok_or_else(|| missing("thread", id))?;
    Ok(gate.lock_owned().await)
}

pub(crate) async fn clear(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    clear_many(handle, std::slice::from_ref(id)).await
}

pub(crate) async fn clear_many(handle: &WorkspaceHandle, ids: &[ThreadId]) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let (was, quitting) = handle.update(|workspace, _| {
        let quitting = workspace.quitting;
        let mut was = false;
        for id in ids {
            if let Some(thread) = workspace.threads.get_mut(id) {
                was |= std::mem::take(&mut thread.resting);
            }
        }
        (was, quitting)
    })?;
    if !quitting {
        let database = handle.database()?;
        let ids = ids.to_vec();
        database
            .call(move |store| forget_resume(store, &ids))
            .await?;
    }
    if was {
        handle.changed()?;
    }
    Ok(())
}

pub(crate) async fn mark(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    handle.update(|workspace, cx| workspace.mark_resting(id, cx))?;
    let database = handle.database()?;
    let ids = vec![id.clone()];
    database
        .call(move |store| remember_resume(store, &ids))
        .await?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wake {
    AlreadyRunning,
    Started,
}

pub(crate) async fn start_again_cleared(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    let result = crate::thread::start_again(handle, id.clone()).await;
    clear(handle, id).await?;
    result?;
    Ok(())
}

pub(crate) async fn wake(handle: &WorkspaceHandle, id: &ThreadId) -> Result<Wake> {
    let _gate = gate(handle, id).await?;
    if !is_resting(handle, id)? {
        return Ok(Wake::AlreadyRunning);
    }
    start_again_cleared(handle, id).await?;
    Ok(Wake::Started)
}
