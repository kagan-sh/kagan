use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{OpError, ThreadId};

use crate::Thread;
use crate::common::{closed, missing};
use crate::host::database::{Database, Result};
use crate::runtime::Runtime;

use super::Workspace;

pub(crate) fn changed(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Result<()> {
    this.update(cx, |_, cx| {
        cx.emit(super::WorkspaceEvent::Changed);
        cx.notify();
    })
    .map_err(closed)
}
pub(crate) fn database(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Result<Database> {
    this.update(cx, |workspace, _| workspace.database.clone())
        .map_err(closed)
}
pub(crate) fn runtime(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Result<Runtime> {
    this.update(cx, |workspace, _| workspace.runtime.clone())
        .map_err(closed)
}

pub(crate) fn time(
    this: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) -> Result<kg_domain::Timestamp> {
    this.update(cx, |workspace, _| workspace.clock_now())
        .map_err(closed)
}

pub(crate) fn thread(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<Entity<Thread>> {
    this.update(cx, |workspace, _| workspace.threads.get(id).cloned())
        .map_err(closed)?
        .ok_or_else(|| missing("thread", id))
}

pub(crate) fn link(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<kg_domain::Link> {
    Ok(thread(this, id, cx)?.read_with(cx, |thread, _| thread.record.link))
}

pub(crate) fn thread_folder(
    this: &WeakEntity<Workspace>,
    thread: &Entity<Thread>,
    cx: &mut AsyncApp,
) -> Result<std::path::PathBuf> {
    let environment = thread.read_with(cx, |thread, _| thread.record.environment_id.clone());
    this.update(cx, |workspace, cx| {
        environment
            .as_ref()
            .and_then(|id| workspace.environments.get(id))
            .map(|environment| environment.read(cx).record.path.clone())
    })
    .map_err(closed)?
    .ok_or_else(|| OpError::Invalid("the thread has no folder".into()))
}

impl Workspace {
    pub fn clock_now(&self) -> kg_domain::Timestamp {
        let elapsed = self.runtime.now().duration_since(self.clock.1);
        let millis = i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX);
        kg_domain::Timestamp(self.clock.0.0.saturating_add(millis))
    }
}
