use gpui::{App, AsyncApp, Context, Entity, WeakEntity};
use kg_domain::{EventKind, Link, OpResult, ThreadId, Timestamp};

use crate::common::closed;
use crate::host::database::{Database, Result};
use crate::host::program::ProgramEnvironment;
use crate::runtime::{Runtime, RuntimeTask};
use crate::{PluginRequest, Requester, Thread, Workspace};

use super::Hold;
use super::clock;

pub(crate) struct WorkspaceHandle {
    this: WeakEntity<Workspace>,
    cx: AsyncApp,
}

impl WorkspaceHandle {
    pub(crate) fn new(this: &WeakEntity<Workspace>, cx: &AsyncApp) -> Self {
        Self {
            this: this.clone(),
            cx: cx.clone(),
        }
    }

    pub(crate) fn update<R>(
        &self,
        update: impl FnOnce(&mut Workspace, &mut Context<Workspace>) -> R,
    ) -> Result<R> {
        let mut cx = self.cx.clone();
        self.this.update(&mut cx, update).map_err(closed)
    }

    pub(crate) fn read<R>(&self, read: impl FnOnce(&Workspace, &App) -> R) -> Result<R> {
        self.this.read_with(&self.cx, read).map_err(closed)
    }

    pub(crate) fn database(&self) -> Result<Database> {
        let mut cx = self.cx.clone();
        clock::database(&self.this, &mut cx)
    }

    pub(crate) fn runtime(&self) -> Result<Runtime> {
        let mut cx = self.cx.clone();
        clock::runtime(&self.this, &mut cx)
    }

    pub(crate) fn time(&self) -> Result<Timestamp> {
        let mut cx = self.cx.clone();
        clock::time(&self.this, &mut cx)
    }

    pub(crate) fn thread(&self, id: &ThreadId) -> Result<Entity<Thread>> {
        let mut cx = self.cx.clone();
        clock::thread(&self.this, id, &mut cx)
    }

    pub(crate) fn read_thread<R>(
        &self,
        id: &ThreadId,
        read: impl FnOnce(&Thread) -> R,
    ) -> Result<R> {
        let thread = self.thread(id)?;
        Ok(thread.read_with(&self.cx, |thread, _| read(thread)))
    }

    pub(crate) async fn refresh(&self) -> Result<()> {
        let mut cx = self.cx.clone();
        Workspace::refresh(&self.this, &mut cx).await
    }

    pub(crate) async fn hold(&self, which: Hold) {
        let mut cx = self.cx.clone();
        super::hold(&self.this, which, &mut cx).await;
    }

    pub(crate) async fn approve(
        &self,
        thread_id: Option<ThreadId>,
        requester: Option<Requester>,
        question: String,
        verb: &str,
    ) -> Result<()> {
        let mut cx = self.cx.clone();
        super::approve(thread_id, requester, question, verb, &mut cx).await
    }

    pub(crate) async fn run<R, Fut>(
        &self,
        work: impl FnOnce(WeakEntity<Workspace>, AsyncApp) -> Fut,
    ) -> R
    where
        Fut: std::future::Future<Output = R>,
    {
        work(self.this.clone(), self.cx.clone()).await
    }
    pub(crate) fn read_entity<T, R>(
        &self,
        entity: &Entity<T>,
        read: impl FnOnce(&T, &App) -> R,
    ) -> R
    where
        T: 'static,
    {
        entity.read_with(&self.cx, read)
    }

    pub(crate) fn read_weak<T, R>(
        &self,
        entity: &WeakEntity<T>,
        read: impl FnOnce(&T, &App) -> R,
    ) -> Result<R>
    where
        T: 'static,
    {
        entity.read_with(&self.cx, read).map_err(closed)
    }

    pub(crate) fn update_entity<T, R>(
        &self,
        entity: &Entity<T>,
        update: impl FnOnce(&mut T, &mut Context<T>) -> R,
    ) -> R
    where
        T: 'static,
    {
        let mut cx = self.cx.clone();
        entity.update(&mut cx, update)
    }

    pub(crate) fn spawn<R, Fut>(
        &self,
        work: impl FnOnce(WorkspaceHandle) -> Fut + 'static,
    ) -> RuntimeTask<R>
    where
        Fut: std::future::Future<Output = R> + 'static,
        R: 'static,
    {
        let this = self.this.clone();
        let task = self
            .cx
            .spawn(async move |cx| work(WorkspaceHandle::new(&this, cx)).await);
        RuntimeTask::from_gpui(task)
    }

    pub(crate) fn changed(&self) -> Result<()> {
        let mut cx = self.cx.clone();
        super::changed(&self.this, &mut cx)
    }

    pub(crate) fn link(&self, id: &ThreadId) -> Result<Link> {
        let mut cx = self.cx.clone();
        super::link(&self.this, id, &mut cx)
    }

    pub(crate) fn thread_folder(&self, thread: &Entity<Thread>) -> Result<std::path::PathBuf> {
        let mut cx = self.cx.clone();
        super::thread_folder(&self.this, thread, &mut cx)
    }

    #[cfg(any(test, feature = "test"))]
    pub(crate) fn program_environment(&self) -> Option<ProgramEnvironment> {
        self.read(|workspace, _| workspace.program_environment.clone())
            .ok()
            .flatten()
    }

    #[cfg(not(any(test, feature = "test")))]
    pub(crate) fn program_environment(&self) -> Option<ProgramEnvironment> {
        let _ = self;
        None
    }

    pub(crate) fn program_home(&self) -> Option<std::path::PathBuf> {
        self.read(|workspace, _| workspace.home_set(crate::host::program::home_variable()))
            .ok()
            .flatten()
    }

    pub(crate) fn wake_watch(&self) -> Result<()> {
        self.update(|workspace, _| workspace.watch.wake()).map(drop)
    }

    pub(crate) async fn events(&self, id: ThreadId, kinds: Vec<EventKind>) -> Result<()> {
        let mut cx = self.cx.clone();
        Workspace::events(&self.this, id, kinds, &mut cx).await
    }

    pub(crate) async fn events_at(
        &self,
        id: ThreadId,
        at: Timestamp,
        kinds: Vec<EventKind>,
    ) -> Result<Vec<u64>> {
        let mut cx = self.cx.clone();
        Workspace::events_at(&self.this, id, at, kinds, &mut cx).await
    }

    pub(crate) async fn forward(&self, request: PluginRequest) -> Result<OpResult> {
        let mut cx = self.cx.clone();
        super::forward(&self.this, request, &mut cx).await
    }

    pub(crate) async fn raise(
        &self,
        thread: &Entity<Thread>,
        question: super::Question,
        answer: async_channel::Sender<super::Reply>,
        for_a_person: bool,
    ) -> Result<super::Raised> {
        let mut cx = self.cx.clone();
        super::raise(&self.this, thread, question, answer, for_a_person, &mut cx).await
    }

    pub(crate) async fn withdraw(&self, raised: super::Raised) -> Result<()> {
        let mut cx = self.cx.clone();
        super::withdraw(&self.this, raised, &mut cx).await
    }

    pub(crate) fn subscribe(
        &self,
        mut on_event: impl FnMut(&crate::WorkspaceEvent) + 'static,
    ) -> Result<gpui::Subscription> {
        let workspace = self
            .this
            .upgrade()
            .ok_or_else(|| closed("workspace closed"))?;
        let mut cx = self.cx.clone();
        Ok(cx.subscribe(&workspace, move |_, event, _| on_event(event)))
    }

    pub(crate) fn observe_thread(
        &self,
        thread: &Entity<Thread>,
        mut on_notify: impl FnMut(&Thread) + 'static,
    ) -> gpui::Subscription {
        let cx = self.cx.clone();
        cx.update(|app| {
            app.observe(thread, move |thread, app| {
                on_notify(thread.read(app));
            })
        })
    }
}
