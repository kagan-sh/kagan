use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use kg_domain::{
    ApprovalDetail, EnvironmentId, InteractionOption, Op, OpError, OpResult, PendingInteractionId,
    ProjectId, ThreadId, ThreadIndicator,
};

use crate::host::database::Result;
use crate::runtime::RuntimeTask;
use crate::workspace::{Workspace, WorkspaceCx, WorkspaceHandle};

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

fn pumped<T>(task: RuntimeTask<T>) -> RuntimeTask<T> {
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
    #[doc = "# Panics\n\nPanics when the workspace has closed."]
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

#[doc = "# Panics\n\nPanics when the workspace fails to register after opening."]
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

pub(crate) fn update<R>(update: impl FnOnce(&mut Workspace, &mut WorkspaceCx) -> R) -> Result<R> {
    let workspace = current().ok_or_else(|| OpError::Failed("workspace is not open".into()))?;
    workspace.handle().update(update)
}

impl Workspace {
    #[doc = "# Panics\n\nPanics when no workspace is open."]
    #[must_use]
    pub fn global<C: ?Sized>(_cx: &C) -> TestWorkspace {
        match current() {
            Some(workspace) => workspace,
            None => panic!("a workspace global is open"),
        }
    }

    #[must_use]
    pub fn try_global<C: ?Sized>(_cx: &C) -> Option<TestWorkspace> {
        current()
    }

    pub fn dispatch<C: ?Sized>(op: Op, _cx: &mut C) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().dispatch(op)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn dispatch_with_origin<C: ?Sized>(
        op: Op,
        origin: kg_domain::MessageOrigin,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().dispatch_with_origin(op, origin)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn dispatch_for<C: ?Sized>(
        op: Op,
        requester: Option<crate::Requester>,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().dispatch_for(op, requester)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn rename_once<C: ?Sized>(
        id: ThreadId,
        title: String,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().rename_once(id, title)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn answer<C: ?Sized>(
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        Self::answer_fields(
            thread_id,
            interaction_id,
            option_id,
            std::collections::BTreeMap::new(),
            cx,
        )
    }

    pub fn answer_fields<C: ?Sized>(
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: std::collections::BTreeMap<String, serde_json::Value>,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().answer_fields(
                thread_id,
                interaction_id,
                option_id,
                fields,
            )),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn answer_standalone<C: ?Sized>(
        interaction_id: PendingInteractionId,
        option_id: String,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(
                workspace
                    .handle()
                    .answer_standalone(interaction_id, option_id),
            ),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn cancel_question<C: ?Sized>(
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        _cx: &mut C,
    ) -> RuntimeTask<Result<OpResult>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(
                workspace
                    .handle()
                    .cancel_question(thread_id, interaction_id),
            ),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    #[cfg(any(test, feature = "test"))]
    pub fn ask<C: ?Sized>(
        thread_id: &ThreadId,
        title: String,
        options: Vec<InteractionOption>,
        _cx: &mut C,
    ) -> RuntimeTask<Result<String>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().ask(thread_id, title, options)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn ask_for_person<C: ?Sized>(
        thread_id: Option<&ThreadId>,
        requester: Option<crate::Requester>,
        title: String,
        options: Vec<InteractionOption>,
        cx: &mut C,
    ) -> RuntimeTask<Result<String>> {
        Self::ask_for_person_detail(thread_id, requester, title, None, options, cx)
    }

    pub fn ask_for_person_detail<C: ?Sized>(
        thread_id: Option<&ThreadId>,
        requester: Option<crate::Requester>,
        title: String,
        detail: Option<ApprovalDetail>,
        options: Vec<InteractionOption>,
        _cx: &mut C,
    ) -> RuntimeTask<Result<String>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(
                workspace
                    .handle()
                    .ask_for_person_detail(thread_id, requester, title, detail, options),
            ),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn confirm<C: ?Sized>(
        thread_id: Option<&ThreadId>,
        requester: Option<crate::Requester>,
        question: String,
        detail: Option<ApprovalDetail>,
        verb: &str,
        role: crate::ConfirmRole,
        _cx: &mut C,
    ) -> RuntimeTask<Result<()>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(
                workspace
                    .handle()
                    .confirm(thread_id, requester, question, detail, verb, role),
            ),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn stop_for_quit<C: ?Sized>(_cx: &mut C) -> RuntimeTask<Result<()>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().stop_for_quit()),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn approve_setup<C: ?Sized>(
        project_id: ProjectId,
        hash: &str,
        run: bool,
        _cx: &mut C,
    ) -> RuntimeTask<Result<()>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().approve_setup(project_id, hash, run)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }

    pub fn refresh<C: ?Sized>(
        this: &WeakTestWorkspace,
        _cx: &mut C,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>> {
        let handle = this.handle();
        Box::pin(async move {
            let handle = handle.ok_or_else(|| crate::common::closed("workspace closed"))?;
            let result = handle.refresh().await;
            pump_events();
            result
        })
    }

    pub fn events<C: ?Sized>(
        this: &WeakTestWorkspace,
        id: ThreadId,
        kinds: Vec<kg_domain::EventKind>,
        _cx: &mut C,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>> {
        let handle = this.handle();
        Box::pin(async move {
            let handle = handle.ok_or_else(|| crate::common::closed("workspace closed"))?;
            let result = handle.events(id, kinds).await;
            pump_events();
            result
        })
    }

    #[cfg(any(test, feature = "test"))]
    pub fn thread_output<C: ?Sized>(
        id: &ThreadId,
        cap: usize,
        _cx: &mut C,
    ) -> RuntimeTask<Result<String>> {
        let workspace = current();
        match workspace {
            Some(workspace) => pumped(workspace.handle().thread_output(id, cap)),
            None => RuntimeTask::ready(Err(OpError::Failed("workspace is not open".into()))),
        }
    }
}

#[cfg(any(test, feature = "test"))]
pub fn use_codex_source<C: ?Sized>(
    _cx: &mut C,
    codex_home: Option<std::path::PathBuf>,
    codex_url: String,
) {
    let _ = update(|workspace, _| {
        workspace.usage.use_source(codex_home, codex_url);
    });
}

#[cfg(any(test, feature = "test"))]
pub fn use_claude_path<C: ?Sized>(cx: &mut C, path: Option<std::ffi::OsString>) {
    let _ = cx;
    let _ = update(|workspace, _| workspace.usage.use_claude_path(path));
}

#[cfg(any(test, feature = "test"))]
pub fn use_claude_timeout<C: ?Sized>(cx: &mut C, timeout: Duration) {
    let _ = cx;
    let _ = update(|workspace, _| {
        workspace.usage.use_claude_timeout(timeout);
    });
}

#[cfg(any(test, feature = "test"))]
pub fn use_codex_timeout<C: ?Sized>(cx: &mut C, timeout: Duration) {
    let _ = cx;
    let _ = update(|workspace, _| workspace.usage.use_timeout(timeout));
}

#[cfg(any(test, feature = "test"))]
pub fn use_agy_path<C: ?Sized>(
    cx: &mut C,
    path: Option<std::ffi::OsString>,
    home: Option<std::path::PathBuf>,
) {
    let _ = cx;
    let _ = update(|workspace, _| workspace.usage.use_agy_path(path, home));
}

#[cfg(any(test, feature = "test"))]
pub fn use_agy_timeout<C: ?Sized>(cx: &mut C, timeout: Duration) {
    let _ = cx;
    let _ = update(|workspace, _| workspace.usage.use_agy_timeout(timeout));
}

#[cfg(any(test, feature = "test"))]
pub fn advance_usage_clock<C: ?Sized>(cx: &mut C, by: Duration) {
    let _ = cx;
    let _ = update(|workspace, _| workspace.usage.advance(by));
}
