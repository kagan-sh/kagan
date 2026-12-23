use gpui::{App, AsyncApp, Context, Entity, WeakEntity};
use kg_domain::{ThreadId, Timestamp};

use crate::common::closed;
use crate::host::database::{Database, Result};
use crate::runtime::Runtime;
use crate::{Requester, Thread, Workspace};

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
}
