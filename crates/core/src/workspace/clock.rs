#[cfg(any(test, feature = "test"))]
use gpui::App;
use gpui::{AsyncApp, Entity, WeakEntity};
use kg_domain::{OpError, ThreadId};
#[cfg(any(test, feature = "test"))]
use std::time::Duration;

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

#[cfg(any(test, feature = "test"))]
pub fn use_codex_source(cx: &mut App, codex_home: Option<std::path::PathBuf>, codex_url: String) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| {
        workspace.usage.use_source(codex_home, codex_url);
    });
}

#[cfg(any(test, feature = "test"))]
pub fn use_claude_path(cx: &mut App, path: Option<std::ffi::OsString>) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_claude_path(path));
}

#[cfg(any(test, feature = "test"))]
pub fn use_claude_timeout(cx: &mut App, timeout: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| {
        workspace.usage.use_claude_timeout(timeout);
    });
}

#[cfg(any(test, feature = "test"))]
pub fn use_codex_timeout(cx: &mut App, timeout: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_timeout(timeout));
}

#[cfg(any(test, feature = "test"))]
pub fn use_agy_path(
    cx: &mut App,
    path: Option<std::ffi::OsString>,
    home: Option<std::path::PathBuf>,
) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_agy_path(path, home));
}

#[cfg(any(test, feature = "test"))]
pub fn use_agy_timeout(cx: &mut App, timeout: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.use_agy_timeout(timeout));
}

#[cfg(any(test, feature = "test"))]
pub fn advance_usage_clock(cx: &mut App, by: Duration) {
    let workspace = Workspace::global(cx);
    workspace.update(cx, |workspace, _| workspace.usage.advance(by));
}
