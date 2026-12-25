use std::collections::BTreeSet;

use kg_domain::{Link, ThreadId};
use kg_store::Store;
use serde_json::Value;
use tokio::sync::OwnedMutexGuard;

use crate::common::{closed, missing};
use crate::host::database::Result;
use crate::runtime::RuntimeTask;
use crate::workspace::WorkspaceHandle;

const RESUME_THREADS: &str = "resume-threads";

pub(crate) fn resume_threads(store: &Store) -> kg_store::Result<BTreeSet<ThreadId>> {
    let Some(value) = store.setting(RESUME_THREADS)? else {
        return Ok(BTreeSet::new());
    };
    let Some(ids) = value.as_array() else {
        return Ok(BTreeSet::new());
    };
    Ok(ids
        .iter()
        .filter_map(|id| id.as_str().map(|id| ThreadId(id.to_owned())))
        .collect())
}

pub(crate) fn set_resume_threads(store: &Store, ids: &BTreeSet<ThreadId>) -> kg_store::Result<()> {
    let value = Value::Array(ids.iter().map(|id| Value::String(id.0.clone())).collect());
    store.set_setting(RESUME_THREADS, &value)
}

pub(crate) fn remember_resume(store: &Store, ids: &[ThreadId]) -> kg_store::Result<()> {
    let mut remembered = resume_threads(store)?;
    remembered.extend(ids.iter().cloned());
    set_resume_threads(store, &remembered)
}

pub(crate) fn forget_resume(store: &Store, ids: &[ThreadId]) -> kg_store::Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut remembered = resume_threads(store)?;
    let before = remembered.len();
    for id in ids {
        remembered.remove(id);
    }
    if remembered.len() != before {
        set_resume_threads(store, &remembered)?;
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
    handle.update(|workspace, cx| {
        if let Some(thread) = workspace.threads.get_mut(id)
            && !thread.resting
        {
            thread.resting = true;
            workspace.touch();
            cx.emit(crate::WorkspaceEvent::Changed);
        }
    })?;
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

pub(crate) async fn wake_ready(
    handle: &WorkspaceHandle,
    id: &ThreadId,
) -> Result<OwnedMutexGuard<()>> {
    let order = handle.read_thread(id, |thread| thread.sends.clone())?;
    let guard = order.lock_owned().await;
    if wake(handle, id).await? == Wake::Started && handle.link(id)? == Link::Terminal {
        super::terminal::ready(handle, id).await?;
    }
    Ok(guard)
}

async fn wake_shown_now(handle: &WorkspaceHandle, id: &ThreadId) -> Result<()> {
    if is_resting(handle, id)? {
        let _order = wake_ready(handle, id).await?;
        Ok(())
    } else {
        wake(handle, id).await.map(|_| ())
    }
}

impl WorkspaceHandle {
    pub fn wake_shown(&self, id: &ThreadId) -> RuntimeTask<Result<()>> {
        let id = id.clone();
        let (done, waiting) = tokio::sync::oneshot::channel();
        self.spawn(move |handle| async move {
            let _ = done.send(wake_shown_now(&handle, &id).await);
        })
        .detach();
        self.spawn(move |_| async move { waiting.await.map_err(|_| closed("workspace closed"))? })
    }
}
