use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use kg_domain::{EnvironmentId, ProjectId, ThreadId, ThreadIndicator};

use crate::host::database::Result;
use crate::runtime::RuntimeTask;
use crate::workspace::{Workspace, WorkspaceCx, WorkspaceHandle};

#[cfg(test)]
mod perf_test;
mod workspace;

static CURRENT: Mutex<Option<TestWorkspace>> = Mutex::new(None);

thread_local! {
    static EVENT_PUMP: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

pub fn set_event_pump(pump: Rc<dyn Fn()>) {
    EVENT_PUMP.with(|slot| *slot.borrow_mut() = Some(pump));
}

pub(crate) fn pump_events() {
    let pump = EVENT_PUMP.with(|slot| slot.borrow().clone());
    if let Some(pump) = pump {
        pump();
    }
}

pub(crate) fn pumped<T>(task: RuntimeTask<T>) -> RuntimeTask<T> {
    RuntimeTask::pumped(task, pump_events)
}

struct Controller {
    handle: WorkspaceHandle,
}

impl Drop for Controller {
    fn drop(&mut self) {
        self.handle.close();
    }
}

#[derive(Clone)]
pub struct TestWorkspace {
    ctrl: Arc<Controller>,
}

#[derive(Clone)]
pub struct WeakTestWorkspace(Weak<Controller>);

pub struct WorkspaceRead<'a> {
    guard: MutexGuard<'a, Workspace>,
}

impl std::fmt::Debug for TestWorkspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestWorkspace").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for WeakTestWorkspace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WeakTestWorkspace").finish_non_exhaustive()
    }
}

impl std::fmt::Debug for WorkspaceRead<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkspaceRead").finish_non_exhaustive()
    }
}

impl std::ops::Deref for WorkspaceRead<'_> {
    type Target = Workspace;

    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

impl WorkspaceRead<'_> {
    pub fn snapshot<C: ?Sized>(&self, _cx: &C) -> Arc<crate::bus::WorkspaceSnapshot> {
        self.guard.snapshot()
    }
    pub fn sidebar<C: ?Sized>(&self, _cx: &C) -> kg_domain::Sidebar {
        self.guard.sidebar()
    }
    pub fn thread_records<C: ?Sized>(&self, _cx: &C) -> Vec<kg_domain::Thread> {
        self.guard.thread_records()
    }
    pub fn needs_count<C: ?Sized>(&self, _cx: &C) -> usize {
        self.guard.needs_count()
    }
    pub fn thread_indicator<C: ?Sized>(
        &self,
        thread: &kg_domain::Thread,
        _cx: &C,
    ) -> ThreadIndicator {
        self.guard.thread_indicator(thread)
    }
    pub fn thread_indicator_with<C: ?Sized>(
        &self,
        thread: &kg_domain::Thread,
        asked: bool,
        _cx: &C,
    ) -> ThreadIndicator {
        self.guard.thread_indicator_with(thread, asked)
    }
    pub fn thread_indicators<C: ?Sized>(&self, _cx: &C) -> HashMap<ThreadId, ThreadIndicator> {
        self.guard.thread_indicators()
    }
    pub fn folders<C: ?Sized>(&self, _cx: &C) -> Vec<PathBuf> {
        self.guard.folders()
    }
    pub fn running_programs<C: ?Sized>(&self, _cx: &C) -> usize {
        self.guard.running_programs()
    }
    pub fn busy_threads<C: ?Sized>(&self, _cx: &C) -> usize {
        self.guard.busy_threads()
    }
    pub fn thread(&self, id: &ThreadId) -> Option<&crate::Thread> {
        self.guard.thread(id)
    }
    pub fn project(&self, id: &ProjectId) -> Option<&crate::Project> {
        self.guard.project(id)
    }
    pub fn environment(&self, id: &EnvironmentId) -> Option<&crate::Environment> {
        self.guard.environment(id)
    }
}

impl TestWorkspace {
    #[must_use]
    pub fn handle(&self) -> WorkspaceHandle {
        self.ctrl.handle.clone()
    }
    pub fn read<C: ?Sized>(&self, _cx: &C) -> WorkspaceRead<'_> {
        WorkspaceRead {
            guard: kg_process::lock(&self.ctrl.handle.shared.state),
        }
    }
    pub fn read_with<C: ?Sized, R>(&self, cx: &C, read: impl FnOnce(&Workspace, &C) -> R) -> R {
        let state = kg_process::lock(&self.ctrl.handle.shared.state);
        read(&state, cx)
    }
    /// # Panics
    ///
    /// Panics when the workspace has closed.
    pub fn update<C: ?Sized, R>(
        &self,
        _cx: &mut C,
        update: impl FnOnce(&mut Workspace, &mut WorkspaceCx) -> R,
    ) -> R {
        self.ctrl
            .handle
            .update(update)
            .unwrap_or_else(|error| panic!("workspace update failed: {error}"))
    }
    #[must_use]
    pub fn downgrade(&self) -> WeakTestWorkspace {
        WeakTestWorkspace(Arc::downgrade(&self.ctrl))
    }
    pub fn close(&self) {
        self.ctrl.handle.close();
    }
}

impl WeakTestWorkspace {
    #[must_use]
    pub fn upgrade(&self) -> Option<TestWorkspace> {
        self.0.upgrade().map(|ctrl| TestWorkspace { ctrl })
    }
    #[must_use]
    pub fn handle(&self) -> Option<WorkspaceHandle> {
        self.upgrade().map(|workspace| workspace.handle())
    }
}

/// # Panics
///
/// Panics when the workspace fails to register after opening.
pub fn open_test(
    data_dir: std::path::PathBuf,
    cli: std::path::PathBuf,
    socket: Option<std::ffi::OsString>,
    runtime: crate::runtime::Runtime,
    prepare: impl FnOnce(&mut Workspace) + Send + 'static,
) -> RuntimeTask<Result<TestWorkspace>> {
    let spawn = runtime.clone();
    spawn.spawn(async move {
        crate::lifecycle::open_test_with(data_dir, cli, socket, runtime, prepare, |handle| {
            let _ = register(handle.clone());
        })
        .await?;
        match current() {
            Some(workspace) => Ok(workspace),
            None => panic!("the opened workspace is registered"),
        }
    })
}

#[must_use]
pub fn register(handle: WorkspaceHandle) -> TestWorkspace {
    let workspace = TestWorkspace {
        ctrl: Arc::new(Controller { handle }),
    };
    *kg_process::lock(&CURRENT) = Some(workspace.clone());
    workspace
}

pub fn reset() {
    *kg_process::lock(&CURRENT) = None;
}

pub(crate) fn current() -> Option<TestWorkspace> {
    kg_process::lock(&CURRENT).clone()
}
