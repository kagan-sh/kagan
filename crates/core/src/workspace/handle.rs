use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use kg_domain::{
    EventKind, Keymap, Link, OpError, OpResult, PluginKeymap, ProjectId, ThreadId, Timestamp,
};

use crate::attention::Attention;
use crate::bus::WorkspaceEvent;
use crate::common::{closed, id, missing};
use crate::host::database::{Database, Result};
use crate::host::program::ProgramEnvironment;
use crate::runtime::{OrderedRuntime, Runtime, RuntimeTask};
use crate::workspace::entity::Thread;

use super::model::{
    ConfirmRole, Envelope, EventSubscription, Hold, News, PluginRequest, Request, Shared,
    WeakWorkspace, Workspace, WorkspaceCx, WorkspaceHandle, take_reply,
};
use super::waiting::{Question, Raised, Reply, Requester, Waiting, WaitingKind};

impl WorkspaceHandle {
    pub(crate) fn open_state(state: Workspace, operations: OrderedRuntime) -> Self {
        let bus = state.bus.clone();
        let shared = Shared {
            state: Mutex::new(state),
            bus,
            operations,
            closed: AtomicBool::new(false),
            watchers: Mutex::new(Vec::new()),
            next_watcher: AtomicU64::new(0),
            pending_events: Mutex::new(std::collections::VecDeque::new()),
            publisher: Mutex::new(()),
            event_writer: tokio::sync::RwLock::new(()),
        };
        Self {
            shared: Arc::new(shared),
        }
    }

    pub(crate) fn weak(&self) -> WeakWorkspace {
        WeakWorkspace(Arc::downgrade(&self.shared))
    }

    #[cfg(any(test, feature = "test"))]
    pub(crate) fn close(&self) {
        self.shared.closed.store(true, Ordering::Release);
        let mut state = kg_process::lock(&self.shared.state);
        state.close();
    }

    pub fn end_programs(&self) {
        let _ = self.update(|workspace, _| workspace.end_programs());
    }

    #[must_use]
    pub fn subscribe(
        &self,
        on_event: impl FnMut(&WorkspaceEvent) + Send + 'static,
    ) -> EventSubscription {
        let id = self.shared.next_watcher.fetch_add(1, Ordering::Relaxed);
        kg_process::lock(&self.shared.watchers)
            .push((id, Arc::new(Mutex::new(Box::new(on_event)))));
        EventSubscription {
            shared: Arc::downgrade(&self.shared),
            id,
        }
    }

    /// # Errors
    ///
    /// Returns an error when the workspace has closed.
    pub fn update<R>(
        &self,
        update: impl FnOnce(&mut Workspace, &mut WorkspaceCx) -> R,
    ) -> Result<R> {
        let mut state = kg_process::lock(&self.shared.state);
        if self.shared.closed.load(Ordering::Acquire) {
            return Err(closed("workspace closed"));
        }
        let mut cx = WorkspaceCx::new(self.shared.clone());
        let result = update(&mut state, &mut cx);
        let events = std::mem::take(&mut cx.events);
        let generation = state.snapshot_generation;
        if !events.is_empty() {
            self.shared.queue(generation, events);
        }
        drop(state);
        self.shared.publish_pending();
        #[cfg(any(test, feature = "test"))]
        crate::workspace::test_support::pump_events();
        Ok(result)
    }

    /// # Errors
    ///
    /// Returns an error when the workspace has closed.
    pub fn read<R>(&self, read: impl FnOnce(&Workspace, &WorkspaceCx) -> R) -> Result<R> {
        let state = kg_process::lock(&self.shared.state);
        if self.shared.closed.load(Ordering::Acquire) {
            return Err(closed("workspace closed"));
        }
        let cx = WorkspaceCx::new(self.shared.clone());
        Ok(read(&state, &cx))
    }

    /// # Panics
    ///
    /// Panics when the workspace has closed.
    #[must_use]
    pub fn subscribe_events(&self) -> crate::bus::CoreEventSubscription {
        match self.read(|workspace, _| workspace.subscribe_events()) {
            Ok(subscription) => subscription,
            Err(error) => panic!("workspace closed: {error}"),
        }
    }

    pub(crate) fn publish_preference(&self, event: kg_domain::prefs::PreferenceChanged) {
        let _ = self
            .shared
            .bus
            .publish(crate::bus::CoreEvent::PreferenceChanged(event));
    }

    /// # Errors
    ///
    /// Returns an error when the workspace has closed.
    pub async fn attention(&self, event: &WorkspaceEvent) -> Result<Option<Attention>> {
        let database = self.database()?;
        let value = database
            .call(|store| store.setting(kg_domain::prefs::NOTIFY))
            .await?;
        let global = value
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default();
        self.read(|workspace, _| workspace.attention(event, global))
    }

    pub(crate) fn database(&self) -> Result<Database> {
        self.read(|workspace, _| workspace.database.clone())
    }

    /// # Errors
    ///
    /// Returns an error when the workspace has closed.
    pub fn runtime(&self) -> Result<Runtime> {
        self.read(|workspace, _| workspace.runtime.clone())
    }

    pub(crate) fn time(&self) -> Result<Timestamp> {
        self.read(|workspace, _| workspace.clock_now())
    }

    pub(crate) fn refuse_removing_project(&self, id: &ProjectId) -> Result<()> {
        if self.read(|workspace, _| workspace.removing_projects.contains(id))? {
            return Err(OpError::Invalid("this project is being removed".into()));
        }
        Ok(())
    }

    pub(crate) fn thread(&self, id: &ThreadId) -> Result<Thread> {
        self.read(|workspace, _| workspace.threads.get(id).cloned())?
            .ok_or_else(|| missing("thread", id))
    }

    pub(crate) fn read_thread<R>(
        &self,
        id: &ThreadId,
        read: impl FnOnce(&Thread) -> R,
    ) -> Result<R> {
        self.read(|workspace, _| workspace.threads.get(id).map(read))?
            .ok_or_else(|| missing("thread", id))
    }

    pub(crate) fn update_thread<R>(
        &self,
        id: &ThreadId,
        update: impl FnOnce(&mut Thread) -> R,
    ) -> Result<R> {
        self.update(|workspace, _| {
            let thread = workspace
                .threads
                .get_mut(id)
                .ok_or_else(|| missing("thread", id))?;
            Ok(update(thread))
        })?
    }

    pub(crate) async fn hold(&self, which: Hold) {
        super::model::hold(self, which).await;
    }

    fn send_request(
        &self,
        envelope: impl FnOnce(tokio::sync::oneshot::Sender<Result<OpResult>>) -> Envelope
        + Send
        + 'static,
    ) -> impl Future<Output = Result<OpResult>> + Send + 'static {
        let (reply, receive) = tokio::sync::oneshot::channel();
        let sent = self
            .read(|workspace, _| {
                workspace
                    .requests
                    .try_send(envelope(reply))
                    .map_err(|_| closed("workspace closed"))
            })
            .map_err(|_| closed("workspace closed"))
            .and_then(|sent| sent);
        async move {
            sent?;
            receive.await.map_err(|_| closed("workspace closed"))?
        }
    }

    pub(crate) fn submit(
        &self,
        request: Request,
    ) -> impl Future<Output = Result<OpResult>> + Send + 'static {
        self.send_request(move |reply| Envelope::Request(Box::new(request), reply))
    }

    pub(crate) fn submit_remove_project(
        &self,
        id: ProjectId,
        threads: Vec<ThreadId>,
    ) -> impl Future<Output = Result<OpResult>> + Send + 'static {
        self.send_request(move |reply| Envelope::RemoveProject { id, threads, reply })
    }

    pub(crate) async fn approve(
        &self,
        thread_id: Option<ThreadId>,
        requester: Option<Requester>,
        question: String,
        verb: &str,
    ) -> Result<()> {
        let options = Workspace::confirm_options(verb, ConfirmRole::Destructive);
        let refusal = format!("declined: {question}");
        let asked =
            self.ask_for_person_detail(thread_id.as_ref(), requester, question, None, options);
        if asked.await? == kg_domain::InteractionOption::APPROVE {
            Ok(())
        } else {
            Err(OpError::Invalid(refusal))
        }
    }

    pub(crate) fn changed(&self) -> Result<()> {
        self.update(Workspace::changed)
    }

    pub(crate) fn link(&self, id: &ThreadId) -> Result<Link> {
        self.read_thread(id, |thread| thread.record.link)
    }

    pub(crate) fn thread_folder(&self, id: &ThreadId) -> Result<std::path::PathBuf> {
        self.read(|workspace, _| {
            let thread = workspace.threads.get(id)?;
            let environment = thread.record.environment_id.as_ref()?;
            workspace
                .environments
                .get(environment)
                .map(|environment| environment.record.path.clone())
        })?
        .ok_or_else(|| OpError::Invalid("the thread has no folder".into()))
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
        self.update(|workspace, _| workspace.watch.wake())
    }

    /// # Errors
    /// Returns an error when the workspace or event store cannot be read.
    pub async fn events_after(&self, id: &ThreadId, after: u64) -> Result<Vec<kg_domain::Event>> {
        let database = self.database()?;
        let id = id.clone();
        database
            .call(move |store| {
                store.events(
                    &id,
                    kg_store::SeqRange::after(after),
                    None,
                    kg_domain::Order::Asc,
                    None,
                )
            })
            .await
    }

    pub(crate) async fn events(&self, id: ThreadId, kinds: Vec<EventKind>) -> Result<()> {
        let at = self.time()?;
        self.events_at(id, at, kinds).await.map(|_| ())
    }

    #[expect(
        clippy::await_holding_invalid_type,
        reason = "the event writer gates keep appended event order across the database call and workspace update"
    )]
    pub(crate) async fn events_at(
        &self,
        id: ThreadId,
        at: Timestamp,
        kinds: Vec<EventKind>,
    ) -> Result<Vec<u64>> {
        let database = self.database()?;
        let started = kinds
            .iter()
            .any(|kind| matches!(kind, kg_domain::EventKind::Started));
        let thread_id = id.clone();
        let writer = self
            .read(|workspace, _| {
                workspace
                    .threads
                    .get(&id)
                    .map(|thread| Arc::clone(&thread.event_writer))
            })?
            .ok_or_else(|| missing("thread", &id))?;
        let _guard = self.shared.event_writer.read().await;
        let _writer = writer.lock().await;
        let (project_id, events) = database
            .call(move |store| {
                let project_id =
                    store
                        .thread_project_id(&id)?
                        .ok_or(kg_store::Error::NotFound {
                            what: "thread",
                            id: id.to_string(),
                        })?;
                let events = store.append_events(&id, at, kinds)?;
                if started {
                    store.delete_screen(&id)?;
                }
                Ok((project_id, events))
            })
            .await?;
        self.hold(Hold::EventSaved).await;
        let seqs: Vec<u64> = events.iter().map(|event| event.seq).collect();
        let structural = events.iter().any(|event| {
            matches!(
                event.kind,
                kg_domain::EventKind::Created
                    | kg_domain::EventKind::Started
                    | kg_domain::EventKind::Stopped
                    | kg_domain::EventKind::Idle
                    | kg_domain::EventKind::Waiting
                    | kg_domain::EventKind::Exited { .. }
                    | kg_domain::EventKind::Failed { .. }
                    | kg_domain::EventKind::Archived
                    | kg_domain::EventKind::Unarchived
                    | kg_domain::EventKind::Deleted
                    | kg_domain::EventKind::TurnStarted
                    | kg_domain::EventKind::TurnEnded { .. }
                    | kg_domain::EventKind::Rewound { .. }
                    | kg_domain::EventKind::Answered { .. }
            )
        });
        self.update(|workspace, cx| {
            let updated = if let Some(thread) = workspace.threads.get_mut(&thread_id) {
                thread.record.updated_at = thread.record.updated_at.max(at);
                true
            } else {
                false
            };
            if structural {
                workspace.touch();
            } else if updated {
                workspace.advance_thread_snapshot(&thread_id);
            } else {
                workspace.invalidate_snapshot();
            }
            let run = events
                .iter()
                .rev()
                .find(|event| matches!(event.kind, kg_domain::EventKind::Started))
                .map(|event| event.seq);
            if let Some(seq) = run {
                workspace.run_mut(&thread_id).begin(seq);
            }
            if let Some(end) = crate::end::End::from_newest_events(&events) {
                workspace.run_mut(&thread_id).end = Some(end);
            }
            (workspace.tell_parent)(workspace, &thread_id, News::Events(&events), cx);
            for event in events {
                cx.emit(WorkspaceEvent::Event {
                    event: Box::new(event),
                    project_id: project_id.clone(),
                });
            }
        })?;
        Ok(seqs)
    }

    /// # Errors
    ///
    /// Returns an error when the workspace has closed or the plugin host refuses the request.
    pub async fn plugin_keymap(&self, request: PluginKeymap) -> Result<OpResult> {
        self.forward(PluginRequest::Keymap(request)).await
    }

    pub(crate) async fn forward(&self, request: PluginRequest) -> Result<OpResult> {
        let host = self.update(|workspace, _| workspace.plugins.clone())?;
        match (host, request) {
            (Some(host), request) => host(request).await,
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
                interaction: interaction.clone(),
                answer,
                for_a_person,
            };
            workspace.pending.insert(interaction_id, waiting);
            if let Some(thread) = workspace.threads.get_mut(&raised.thread_id) {
                thread.record.latest_attention_at = created_at;
            }
            workspace.changed(cx);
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

    pub(crate) fn spawn<R, Fut>(
        &self,
        work: impl FnOnce(WorkspaceHandle) -> Fut + Send + 'static,
    ) -> RuntimeTask<R>
    where
        Fut: Future<Output = R> + Send + 'static,
        R: Send + 'static,
    {
        let handle = self.clone();
        self.shared
            .operations
            .spawn(async move { work(handle).await })
    }
}

impl WorkspaceHandle {
    /// # Errors
    ///
    /// Returns an error when the workspace has closed or the setting cannot be read.
    pub async fn host_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let database = self.database()?;
        let key = key.to_owned();
        database.call(move |store| store.setting(&key)).await
    }

    /// # Errors
    ///
    /// Returns an error when the workspace has closed or the setting cannot be saved.
    pub async fn set_host_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        let database = self.database()?;
        let key = key.to_owned();
        let value = value.clone();
        database
            .call(move |store| store.set_setting(&key, &value))
            .await?;
        Ok(())
    }
}

impl WorkspaceHandle {
    /// # Errors
    ///
    /// Returns an error when the workspace has closed.
    pub fn set_keymap(&self, keymap: Keymap, error: Option<String>) -> Result<()> {
        self.update(|workspace, cx| {
            workspace.set_keymap(keymap, error);
            workspace.emit_changed(cx);
        })?;
        Ok(())
    }

    /// # Errors
    ///
    /// Returns an error when the workspace has closed.
    pub fn set_keymap_handler<F, Fut>(&self, handler: F) -> Result<()>
    where
        F: Fn(WorkspaceHandle, kg_domain::KeymapOp) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<OpResult>> + Send + 'static,
    {
        let handler: super::model::KeymapHandler =
            std::sync::Arc::new(move |handle, op| Box::pin(handler(handle, op)));
        self.update(|workspace, _| workspace.keymap_handler = Some(handler))?;
        Ok(())
    }
}
