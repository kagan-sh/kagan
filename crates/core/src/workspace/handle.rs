use gpui::{App, AsyncApp, Context, Entity, WeakEntity};
use kg_domain::{EventKind, Link, OpError, OpResult, PluginKeymap, ThreadId, Timestamp};
use tokio::sync::oneshot;

use crate::common::{closed, id, missing};
use crate::host::database::{Database, Result};
use crate::host::program::ProgramEnvironment;
use crate::runtime::{Runtime, RuntimeTask};
use crate::{PluginRequest, Requester, Thread, Workspace};

use super::{
    ConfirmRole, Hold, News, Question, Raised, Reply, Waiting, WaitingKind, WorkspaceEvent,
    take_reply,
};

pub(crate) struct WorkspaceCx<'a, 'b> {
    cx: &'a mut Context<'b, Workspace>,
}

impl<'a, 'b> WorkspaceCx<'a, 'b> {
    pub(crate) fn new(cx: &'a mut Context<'b, Workspace>) -> Self {
        Self { cx }
    }

    pub(crate) fn emit(&mut self, event: WorkspaceEvent) {
        self.cx.emit(event);
    }

    pub(crate) fn thread<R>(
        &self,
        workspace: &Workspace,
        id: &ThreadId,
        read: impl FnOnce(&Thread) -> R,
    ) -> Option<R> {
        let thread = workspace.threads.get(id)?;
        let app: &App = self.cx;
        Some(read(thread.read(app)))
    }

    pub(crate) fn thread_mut<R>(
        &mut self,
        workspace: &Workspace,
        id: &ThreadId,
        update: impl FnOnce(&mut Thread, &mut Context<Thread>) -> R,
    ) -> Option<R> {
        let thread = workspace.threads.get(id)?;
        Some(thread.update(self.cx, update))
    }

    pub(crate) fn spawn<F, Fut>(&self, work: F)
    where
        F: FnOnce(WorkspaceHandle) -> Fut + 'static,
        Fut: std::future::Future<Output = ()> + 'static,
    {
        self.cx
            .spawn(async move |this, cx| {
                let handle = WorkspaceHandle::new(&this, cx);
                work(handle).await;
            })
            .detach();
    }
}
#[derive(Clone)]
pub struct WorkspaceHandle {
    this: WeakEntity<Workspace>,
    cx: AsyncApp,
}

impl std::fmt::Debug for WorkspaceHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WorkspaceHandle").finish_non_exhaustive()
    }
}

impl Workspace {
    #[must_use]
    pub fn handle(cx: &App) -> WorkspaceHandle {
        let workspace = Self::global(cx);
        WorkspaceHandle::new(&workspace.downgrade(), &cx.to_async())
    }
}

impl WorkspaceHandle {
    pub(crate) fn new(this: &WeakEntity<Workspace>, cx: &AsyncApp) -> Self {
        Self {
            this: this.clone(),
            cx: cx.clone(),
        }
    }

    #[doc = "# Errors\n\nReturns an error when the workspace has closed."]
    pub fn update<R>(
        &self,
        update: impl FnOnce(&mut Workspace, &mut Context<Workspace>) -> R,
    ) -> Result<R> {
        let mut cx = self.cx.clone();
        self.this.update(&mut cx, update).map_err(closed)
    }

    #[doc = "# Errors\n\nReturns an error when the workspace has closed."]
    pub fn update_in<R>(
        &self,
        cx: &mut App,
        update: impl FnOnce(&mut Workspace, &mut Context<Workspace>) -> R,
    ) -> Result<R> {
        self.this.update(cx, update).map_err(closed)
    }

    pub(crate) fn update_cx<R>(
        &self,
        update: impl FnOnce(&mut Workspace, &mut WorkspaceCx<'_, '_>) -> R,
    ) -> Result<R> {
        self.update(|workspace, cx| update(workspace, &mut WorkspaceCx::new(cx)))
    }

    #[doc = "# Errors\n\nReturns an error when the workspace has closed."]
    pub fn read<R>(&self, read: impl FnOnce(&Workspace, &App) -> R) -> Result<R> {
        self.this.read_with(&self.cx, read).map_err(closed)
    }

    #[doc = "# Errors\n\nReturns an error when the workspace has closed."]
    pub fn read_in<R>(&self, cx: &App, read: impl FnOnce(&Workspace, &App) -> R) -> Result<R> {
        self.this.read_with(cx, read).map_err(closed)
    }

    pub(crate) fn app<R>(&self, work: impl FnOnce(&mut App) -> R) -> R {
        self.cx.update(work)
    }

    pub(crate) fn database(&self) -> Result<Database> {
        let mut cx = self.cx.clone();
        database(&self.this, &mut cx)
    }

    pub(crate) fn runtime(&self) -> Result<Runtime> {
        let mut cx = self.cx.clone();
        runtime(&self.this, &mut cx)
    }

    pub(crate) fn time(&self) -> Result<Timestamp> {
        let mut cx = self.cx.clone();
        time(&self.this, &mut cx)
    }

    pub(crate) fn thread(&self, id: &ThreadId) -> Result<Entity<Thread>> {
        let mut cx = self.cx.clone();
        thread(&self.this, id, &mut cx)
    }

    pub(crate) fn read_thread<R>(
        &self,
        id: &ThreadId,
        read: impl FnOnce(&Thread) -> R,
    ) -> Result<R> {
        let thread = self.thread(id)?;
        Ok(thread.read_with(&self.cx, |thread, _| read(thread)))
    }

    pub(crate) fn update_thread<R>(
        &self,
        id: &ThreadId,
        update: impl FnOnce(&mut Thread, &mut Context<Thread>) -> R,
    ) -> Result<R> {
        let thread = self.thread(id)?;
        Ok(self.update_entity(&thread, update))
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
        self.app(|cx| {
            Workspace::confirm(
                thread_id.as_ref(),
                requester,
                question,
                None,
                verb,
                ConfirmRole::Destructive,
                cx,
            )
        })
        .await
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
        changed(&self.this, &mut cx)
    }

    pub(crate) fn link(&self, id: &ThreadId) -> Result<Link> {
        let mut cx = self.cx.clone();
        link(&self.this, id, &mut cx)
    }

    pub(crate) fn thread_folder(&self, id: &ThreadId) -> Result<std::path::PathBuf> {
        let mut cx = self.cx.clone();
        thread_folder(&self.this, id, &mut cx)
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
        let host = self.update(|workspace, _| workspace.plugins.clone())?;
        match (host, request) {
            (Some(host), request) => self.app(|cx| host(request, cx)).await,
            (None, PluginRequest::Warnings) => Ok(OpResult::Warnings(Vec::new())),
            (None, PluginRequest::Commands) => Ok(OpResult::PluginCommands(Vec::new())),
            (None, PluginRequest::Tools { .. }) => Ok(OpResult::Tools {
                instructions: None,
                tools: Vec::new(),
            }),
            (None, PluginRequest::CallTool { name, .. }) => Err(OpError::NotFound(format!(
                "agent tool {name} is unavailable; no plugin host is loaded"
            ))),
            (None, PluginRequest::Instruct { .. }) => Ok(OpResult::Output(Some(String::new()))),
            (None, PluginRequest::Logs) => Ok(OpResult::PluginLogs(Vec::new())),
            (None, PluginRequest::Keymap(PluginKeymap::Get)) => {
                Ok(OpResult::Setting(serde_json::json!({})))
            }
            (None, PluginRequest::Keymap(PluginKeymap::Conflict { .. })) => {
                Ok(OpResult::Text(String::new()))
            }
            (None, PluginRequest::SafeMode(_)) => Ok(OpResult::Done),
            (None, PluginRequest::SafeModeActive) => Ok(OpResult::Setting(serde_json::Value::Null)),
            (None, PluginRequest::Plugin(..) | PluginRequest::Keymap(_)) => {
                Err(OpError::Invalid("plugin host is not available".into()))
            }
        }
    }

    pub(crate) async fn raise(
        &self,
        thread_id: &ThreadId,
        question: Question,
        answer: async_channel::Sender<Reply>,
        for_a_person: bool,
    ) -> Result<Raised> {
        let interaction = kg_domain::PendingInteraction {
            id: kg_domain::PendingInteractionId(id("interaction")),
            thread_id: thread_id.clone(),
            title: question.title,
            options: question.options,
            fields: question.fields,
            detail: question.detail,
            other: question.other,
            created_at: self.time()?,
        };
        let saved = interaction.clone();
        let database = self.database()?;
        let attention_before = database
            .call(move |store| {
                let before = store
                    .thread(&saved.thread_id)?
                    .map_or(saved.created_at, |thread| thread.latest_attention_at);
                store.put_pending_interaction(&saved)?;
                store.set_attention(&saved.thread_id, saved.created_at)?;
                Ok(before)
            })
            .await?;
        let thread_id = interaction.thread_id.clone();
        let interaction_id = interaction.id.clone();
        let created_at = interaction.created_at;
        let asked_title = interaction.title.clone();
        let raised = Raised {
            id: interaction_id.clone(),
            thread_id: thread_id.clone(),
            asked_at: created_at,
            attention_before,
        };
        self.update(|workspace, cx| {
            (workspace.tell_parent)(workspace, &thread_id, News::Asked(&asked_title), cx);
            if for_a_person {
                cx.emit(WorkspaceEvent::Notice(
                    thread_id.clone(),
                    kg_domain::NotifyReason::Asked,
                ));
            }
            let waiting = Waiting {
                kind: WaitingKind::Thread(thread_id),
                answer,
                for_a_person,
            };
            workspace.pending.insert(interaction_id, waiting);
            {
                let mut ctx = WorkspaceCx::new(cx);
                ctx.thread_mut(workspace, &raised.thread_id, |thread, cx| {
                    thread.record.latest_attention_at = created_at;
                    cx.notify();
                });
            }
            workspace.touch();
            cx.emit(WorkspaceEvent::Changed);
            cx.notify();
        })?;
        Ok(raised)
    }

    pub(crate) async fn withdraw(&self, raised: Raised) -> Result<()> {
        let database = self.update(|workspace, _| {
            take_reply(workspace, &raised.id);
            workspace.database.clone()
        })?;
        database
            .call(move |store| {
                if let Err(error) = store.delete_pending_interaction(&raised.id)
                    && !matches!(error, kg_store::Error::NotFound { .. })
                {
                    return Err(error);
                }
                if store
                    .thread(&raised.thread_id)?
                    .is_some_and(|thread| thread.latest_attention_at == raised.asked_at)
                {
                    store.set_attention(&raised.thread_id, raised.attention_before)?;
                }
                Ok(())
            })
            .await?;
        self.refresh().await?;
        self.changed()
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

    #[doc = "# Errors\n\nReturns an error when the workspace has closed."]
    pub fn subscribe_in(
        &self,
        cx: &mut App,
        mut on_event: impl FnMut(&crate::WorkspaceEvent) + 'static,
    ) -> Result<gpui::Subscription> {
        let workspace = self
            .this
            .upgrade()
            .ok_or_else(|| closed("workspace closed"))?;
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

pub(crate) fn detached(
    cx: &mut App,
    this: WeakEntity<Workspace>,
    work: impl AsyncFnOnce(WorkspaceHandle) -> Result<OpResult> + 'static,
) -> gpui::Task<Result<OpResult>> {
    let (reply, receive) = oneshot::channel();
    cx.spawn(async move |cx| {
        let handle = WorkspaceHandle::new(&this, cx);
        let _ = reply.send(work(handle).await);
    })
    .detach();
    cx.spawn(async move |_| receive.await.map_err(|_| closed("workspace closed"))?)
}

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
pub(crate) fn time(this: &WeakEntity<Workspace>, cx: &mut AsyncApp) -> Result<Timestamp> {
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
pub(crate) fn link(this: &WeakEntity<Workspace>, id: &ThreadId, cx: &mut AsyncApp) -> Result<Link> {
    Ok(thread(this, id, cx)?.read_with(cx, |thread, _| thread.record.link))
}
pub(crate) fn thread_folder(
    this: &WeakEntity<Workspace>,
    id: &ThreadId,
    cx: &mut AsyncApp,
) -> Result<std::path::PathBuf> {
    this.update(cx, |workspace, cx| {
        let thread = workspace.threads.get(id)?;
        let environment = thread.read(cx).record.environment_id.clone()?;
        workspace
            .environments
            .get(&environment)
            .map(|environment| environment.read(cx).record.path.clone())
    })
    .map_err(closed)?
    .ok_or_else(|| OpError::Invalid("the thread has no folder".into()))
}
