use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use crate::kagan::PersonAction;
use gpui::{App, AppContext as _, Context, Entity, Global, Subscription, Task, Window};
use kg_client::{AnswerTarget, ClientError, NoiseClient};
#[cfg(feature = "desktop")]
use kg_core::UiDispatch;
use kg_core::{WorkspaceEvent, WorkspaceHandle, WorkspaceSnapshot};
use kg_domain::Grid;
use kg_domain::{
    HostProjection, Keymap, Op, OpError, OpResult, PendingInteractionId, PreferenceOp, ProjectId,
    ThreadId, ThreadOp,
};
use serde_json::Value;

mod events;
mod views;

use events::HostEvents;

#[derive(Clone)]
pub struct HostClient {
    link: HostLink,
    events: Entity<HostEvents>,
}

#[derive(Clone)]
enum HostLink {
    InProcess(Rc<InProcessHost>),
    Remote(Rc<RemoteHost>),
}

struct InProcessHost {
    workspace: WorkspaceHandle,
    projection: RefCell<Option<(Arc<WorkspaceSnapshot>, Arc<HostProjection>)>>,
}

impl std::ops::Deref for InProcessHost {
    type Target = WorkspaceHandle;

    fn deref(&self) -> &WorkspaceHandle {
        &self.workspace
    }
}

struct RemoteHost {
    client: NoiseClient,
    alias: String,
    local_dir: PathBuf,
    prefs: RefCell<BTreeMap<String, Value>>,
    terminals: RefCell<HashMap<(ThreadId, Option<u32>), usize>>,
    threads: RefCell<HashMap<ThreadId, usize>>,
}

impl std::fmt::Debug for HostClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HostClient")
            .field("remote", &self.remote().is_some())
            .finish_non_exhaustive()
    }
}

impl Global for HostClient {}

fn op_error(error: ClientError) -> OpError {
    match error {
        ClientError::Host(error) => error,
        other => OpError::Failed(other.to_string()),
    }
}

impl HostClient {
    #[cfg(test)]
    pub(crate) fn arm_event_pump(cx: &mut gpui::TestAppContext) {
        let app_cell = cx.app.clone();
        let app = cx.update(|cx| cx.to_async());
        let weak = cx.update(|cx| Self::global(cx).events.clone()).downgrade();
        kg_core::set_event_pump(std::rc::Rc::new(move || {
            if app_cell.try_borrow_mut().is_err() {
                return;
            }
            for _ in 0..2 {
                app.update(|cx| {
                    let _ = weak.update(cx, HostEvents::drain);
                });
            }
        }));
    }

    pub fn install_in_process(cx: &mut App, workspace: WorkspaceHandle) {
        crate::keymap::install(&workspace);
        let events = cx.new(|cx| HostEvents::lossless(&workspace, cx));
        let quit = workspace.clone();
        cx.on_app_quit(move |_| {
            quit.end_programs();
            async {}
        })
        .detach();
        cx.set_global(Self {
            link: HostLink::InProcess(Rc::new(InProcessHost {
                workspace,
                projection: RefCell::new(None),
            })),
            events,
        });
    }

    pub fn install_remote(cx: &mut App, client: NoiseClient, data_dir: PathBuf, alias: String) {
        let events = cx.new(|cx| HostEvents::remote(&client, cx));
        let quit = client.clone();
        cx.on_app_quit(move |_| {
            quit.close();
            async {}
        })
        .detach();
        cx.set_global(Self {
            link: HostLink::Remote(Rc::new(RemoteHost {
                client,
                alias,
                local_dir: data_dir,
                prefs: RefCell::new(BTreeMap::new()),
                terminals: RefCell::new(HashMap::new()),
                threads: RefCell::new(HashMap::new()),
            })),
            events,
        });
    }

    #[must_use]
    pub fn global(cx: &App) -> Self {
        cx.global::<Self>().clone()
    }

    #[must_use]
    pub fn try_global(cx: &App) -> Option<Self> {
        cx.try_global::<Self>().cloned()
    }

    fn remote(&self) -> Option<&Rc<RemoteHost>> {
        match &self.link {
            HostLink::InProcess(_) => None,
            HostLink::Remote(remote) => Some(remote),
        }
    }

    fn is_remote_link(&self) -> bool {
        self.remote().is_some()
    }

    #[must_use]
    pub fn is_remote(&self) -> bool {
        self.is_remote_link()
    }

    #[must_use]
    pub fn remote_alias(&self) -> Option<String> {
        self.remote().map(|remote| remote.alias.clone())
    }

    #[must_use]
    pub fn connection_state(&self) -> Option<kg_client::ConnectionState> {
        self.remote().map(|remote| remote.client.connection_state())
    }

    pub(crate) fn reconnect(&self) -> Result<(), OpError> {
        let Some(remote) = self.remote() else {
            return Ok(());
        };
        remote.client.reconnect().map_err(op_error)
    }

    fn local_preference(&self, op: &Op, cx: &mut App) -> Option<Task<Result<OpResult, OpError>>> {
        let remote = self.remote()?;
        match op {
            Op::Preference(PreferenceOp::Get { key })
                if kg_domain::prefs::scope(key) == kg_domain::PreferenceScope::DeviceLocal =>
            {
                let result = kg_core::validate_preference(key, None).map(|()| {
                    OpResult::Setting(
                        remote
                            .prefs
                            .borrow()
                            .get(key)
                            .cloned()
                            .unwrap_or(Value::Null),
                    )
                });
                Some(Task::ready(result))
            }
            Op::Preference(PreferenceOp::Set { key, value })
                if kg_domain::prefs::scope(key) == kg_domain::PreferenceScope::DeviceLocal =>
            {
                let result = kg_core::validate_preference(key, Some(value)).map(|()| {
                    remote.prefs.borrow_mut().insert(key.clone(), value.clone());
                    OpResult::Setting(value.clone())
                });
                if result.is_ok() {
                    self.events
                        .update(cx, |_, cx| cx.emit(WorkspaceEvent::Changed));
                }
                Some(Task::ready(result))
            }
            _ => None,
        }
    }

    /// Reads the current host projection.
    ///
    /// # Panics
    ///
    /// Panics when the in-process workspace is closed.
    #[must_use]
    pub fn snapshot(&self, _cx: &App) -> Arc<HostProjection> {
        self.snapshot_now()
    }

    fn snapshot_now(&self) -> Arc<HostProjection> {
        match &self.link {
            HostLink::InProcess(host) => host
                .workspace
                .read(|workspace, _| {
                    let snapshot = workspace.snapshot();
                    if let Some((cached, projection)) = host.projection.borrow().as_ref()
                        && Arc::ptr_eq(cached, &snapshot)
                    {
                        return Arc::clone(projection);
                    }
                    let projection = Arc::new(HostProjection {
                        generation: snapshot.generation,
                        projects: snapshot.projects.clone(),
                        environments: snapshot.environments.clone(),
                        threads: snapshot.threads.clone(),
                        sections: snapshot.sections.clone(),
                        saved_programs: snapshot.saved_programs.clone(),
                        thread_runtimes: workspace.thread_runtimes(),
                        queued: workspace.queued_messages(),
                        pending_interactions: workspace.thread_pending_interactions(),
                        standalone_approvals: workspace.standalone_pending_approvals(),
                        pending: Vec::new(),
                    });
                    *host.projection.borrow_mut() = Some((snapshot, Arc::clone(&projection)));
                    projection
                })
                .unwrap_or_else(|error| panic!("workspace closed: {error}")),
            HostLink::Remote(remote) => remote.client.snapshot(),
        }
    }

    fn drain(&self, cx: &mut App) {
        self.events.update(cx, HostEvents::drain);
    }

    fn relay<T: 'static>(
        &self,
        task: impl std::future::Future<Output = T> + 'static,
        cx: &mut App,
    ) -> Task<T> {
        let events = self.events.downgrade();
        cx.spawn(async move |cx| {
            let result = task.await;
            let _ = cx.update(|cx| events.update(cx, HostEvents::drain));
            result
        })
    }

    fn remote_result<T: Send + 'static>(
        &self,
        task: impl std::future::Future<Output = Result<T, ClientError>> + Send + 'static,
        cx: &mut App,
    ) -> Task<Result<T, OpError>> {
        let (tx, rx) = async_channel::bounded(1);
        kg_core::tokio_runtime()
            .spawn(async move {
                let _ = tx.send(task.await).await;
            })
            .detach();
        self.relay(
            async move {
                match rx.recv().await {
                    Ok(result) => result.map_err(op_error),
                    Err(_) => Err(OpError::Failed("the host connection closed".into())),
                }
            },
            cx,
        )
    }

    fn dispatch_raw(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        match &self.link {
            HostLink::InProcess(workspace) => self.relay(workspace.dispatch(op), cx),
            HostLink::Remote(remote) => {
                if let Op::Preference(PreferenceOp::Get { key }) = &op
                    && let Some(value) = remote.client.preference(key)
                {
                    return Task::ready(Ok(OpResult::Setting(value)));
                }
                let client = remote.client.clone();
                self.remote_result(async move { client.dispatch(op).await }, cx)
            }
        }
    }

    pub fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        if kg_core::asks_person(&op) {
            if crate::synthetic::is_synthetic() {
                crate::synthetic::mark_person_blocked();
            }
            return Task::ready(Err(OpError::Invalid(kg_domain::UI_PERSON_ONLY.into())));
        }
        if let Some(task) = crate::kagan::menus::client_local(&op, cx) {
            return task;
        }
        if let Some(task) = self.local_preference(&op, cx) {
            return task;
        }
        self.dispatch_raw(op, cx)
    }

    pub(crate) fn dispatch_person_only(
        &self,
        op: Op,
        _action: PersonAction,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        if crate::synthetic::is_synthetic() {
            crate::synthetic::mark_person_blocked();
            return Task::ready(Err(OpError::Invalid(kg_domain::UI_PERSON_ONLY.into())));
        }
        self.dispatch_raw(op, cx)
    }

    pub fn wake_shown(&self, id: &ThreadId, cx: &mut App) -> Task<Result<(), OpError>> {
        match &self.link {
            HostLink::InProcess(workspace) => self.relay(workspace.wake_shown(id), cx),
            HostLink::Remote(remote) => {
                let client = remote.client.clone();
                let id = id.clone();
                let task = async move {
                    client
                        .dispatch(Op::Thread(ThreadOp::Wake { thread_id: id }))
                        .await
                        .map(|_| ())
                };
                self.remote_result(task, cx)
            }
        }
    }

    pub(crate) fn answer(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: BTreeMap<String, Value>,
        _action: PersonAction,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        match &self.link {
            HostLink::InProcess(workspace) => self.relay(
                workspace.answer_fields(thread_id, interaction_id, option_id, fields),
                cx,
            ),
            HostLink::Remote(remote) => {
                let client = remote.client.clone();
                let target = AnswerTarget::Thread {
                    thread_id: thread_id.clone(),
                    interaction_id,
                };
                let task = async move { client.answer(target, &option_id, fields).await };
                self.remote_result(task, cx)
            }
        }
    }

    pub(crate) fn answer_standalone(
        &self,
        interaction_id: PendingInteractionId,
        option_id: String,
        _action: PersonAction,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        match &self.link {
            HostLink::InProcess(workspace) => {
                self.relay(workspace.answer_standalone(interaction_id, option_id), cx)
            }
            HostLink::Remote(remote) => {
                let client = remote.client.clone();
                let target = AnswerTarget::Standalone { interaction_id };
                let task = async move { client.answer(target, &option_id, BTreeMap::new()).await };
                self.remote_result(task, cx)
            }
        }
    }

    pub(crate) fn cancel_question(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        _action: PersonAction,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        match &self.link {
            HostLink::InProcess(workspace) => {
                self.relay(workspace.cancel_question(thread_id, interaction_id), cx)
            }
            HostLink::Remote(remote) => {
                let client = remote.client.clone();
                let thread_id = thread_id.clone();
                let task = async move { client.cancel_question(thread_id, interaction_id).await };
                self.remote_result(task, cx)
            }
        }
    }

    #[must_use]
    pub fn grid(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
        _cx: &App,
    ) -> Option<Arc<Grid>> {
        self.grid_now(thread_id, terminal)
    }

    fn grid_now(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<Arc<Grid>> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.grid(thread_id, terminal))
                .ok()
                .flatten(),
            HostLink::Remote(remote) => remote.client.terminal_grid_arc(thread_id, terminal),
        }
    }

    pub(crate) fn watch_thread(&self, thread_id: &ThreadId) {
        let HostLink::Remote(remote) = &self.link else {
            return;
        };
        let first = {
            let mut threads = remote.threads.borrow_mut();
            let count = threads.entry(thread_id.clone()).or_insert(0);
            *count += 1;
            *count == 1
        };
        if first
            && remote
                .client
                .subscribe_thread(thread_id.clone(), None)
                .is_err()
        {
            let mut threads = remote.threads.borrow_mut();
            if let Some(count) = threads.get_mut(thread_id) {
                *count -= 1;
                if *count == 0 {
                    threads.remove(thread_id);
                }
            }
        }
    }

    pub(crate) fn unwatch_thread(&self, thread_id: &ThreadId) {
        let HostLink::Remote(remote) = &self.link else {
            return;
        };
        let last = {
            let mut threads = remote.threads.borrow_mut();
            match threads.get_mut(thread_id) {
                Some(count) if *count > 1 => {
                    *count -= 1;
                    false
                }
                Some(_) => {
                    threads.remove(thread_id);
                    true
                }
                None => false,
            }
        };
        if last {
            let _ = remote.client.unsubscribe_thread(thread_id.clone());
        }
    }

    pub(crate) fn watch_terminal(&self, thread_id: &ThreadId, terminal: Option<u32>, cx: &mut App) {
        let HostLink::Remote(remote) = &self.link else {
            return;
        };
        let watched = (thread_id.clone(), terminal);
        let first = {
            let mut terminals = remote.terminals.borrow_mut();
            let count = terminals.entry(watched.clone()).or_insert(0);
            *count += 1;
            *count == 1
        };
        if !first {
            return;
        }
        let client = remote.client.clone();
        let remote = Rc::clone(remote);
        let thread_id = thread_id.clone();
        cx.spawn(async move |_| {
            if client
                .subscribe_terminal(thread_id, terminal)
                .await
                .is_err()
            {
                let mut terminals = remote.terminals.borrow_mut();
                if let Some(count) = terminals.get_mut(&watched) {
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        terminals.remove(&watched);
                    }
                }
            }
        })
        .detach();
    }

    pub(crate) fn unwatch_terminal(&self, thread_id: &ThreadId, terminal: Option<u32>) {
        let HostLink::Remote(remote) = &self.link else {
            return;
        };
        let watched = (thread_id.clone(), terminal);
        let last = {
            let mut terminals = remote.terminals.borrow_mut();
            match terminals.get_mut(&watched) {
                Some(count) if *count > 1 => {
                    *count -= 1;
                    false
                }
                Some(_) => {
                    terminals.remove(&watched);
                    true
                }
                None => false,
            }
        };
        if last {
            let _ = remote
                .client
                .unsubscribe_terminal(thread_id.clone(), terminal);
        }
    }

    pub fn subscribe_workspace<T, F>(&self, cx: &mut Context<T>, mut on_event: F) -> Subscription
    where
        T: 'static,
        F: FnMut(&mut T, &WorkspaceEvent, &mut Context<T>) + 'static,
    {
        cx.subscribe(&self.events, move |this, _, event, cx| {
            on_event(this, event, cx);
        })
    }

    pub fn subscribe_workspace_app<F>(&self, cx: &mut App, mut on_event: F) -> Subscription
    where
        F: FnMut(&WorkspaceEvent, &mut App) + 'static,
    {
        cx.subscribe(&self.events, move |_, event, cx| on_event(event, cx))
    }

    pub fn subscribe_workspace_in<T, F>(
        &self,
        window: &mut Window,
        cx: &mut Context<T>,
        mut on_event: F,
    ) -> Subscription
    where
        T: 'static,
        F: FnMut(&mut T, &WorkspaceEvent, &mut Window, &mut Context<T>) + 'static,
    {
        cx.subscribe_in(&self.events, window, move |this, _, event, window, cx| {
            on_event(this, event, window, cx);
        })
    }

    #[must_use]
    pub fn freeing_space(&self, _cx: &App) -> Option<bool> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.freeing_space())
                .ok(),
            HostLink::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn data_dir(&self, _cx: &App) -> Option<PathBuf> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.data_dir().to_path_buf())
                .ok(),
            HostLink::Remote(_) => None,
        }
    }

    #[must_use]
    pub(crate) fn themes_dir(&self, cx: &App) -> PathBuf {
        match &self.link {
            HostLink::InProcess(_) => match self.data_dir(cx) {
                Some(data) => data.join("themes"),
                None => panic!("the workspace is open"),
            },
            HostLink::Remote(remote) => remote.local_dir.join("themes"),
        }
    }

    #[must_use]
    pub fn keymap(&self, _cx: &App) -> Keymap {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.keymap().clone())
                .unwrap_or_default(),
            HostLink::Remote(_) => Keymap::default(),
        }
    }

    pub(crate) fn reload_keymap(&self, cx: &mut App) -> Result<(), OpError> {
        let HostLink::InProcess(workspace) = &self.link else {
            return Ok(());
        };
        let result = crate::keymap::reload(workspace);
        if result.is_ok() {
            self.drain(cx);
        }
        result
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn set_ui_driver(&self, dispatch: UiDispatch, _cx: &mut App) -> Result<(), OpError> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .update(|workspace, _| workspace.set_ui_driver(dispatch))
                .map_err(|_| OpError::Failed("workspace is not open".into())),
            HostLink::Remote(_) => Ok(()),
        }
    }

    pub fn stop_for_quit(&self, cx: &mut App) -> Task<Result<(), OpError>> {
        match &self.link {
            HostLink::InProcess(workspace) => self.relay(workspace.stop_for_quit(), cx),
            HostLink::Remote(_) => Task::ready(Ok(())),
        }
    }

    pub fn quit_abandoned(&self) {
        if let HostLink::InProcess(workspace) = &self.link {
            let _ = workspace.update(|workspace, _| workspace.quit_abandoned());
        }
    }

    #[must_use]
    pub fn keymap_error(&self, _cx: &App) -> Option<String> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.keymap_error().map(str::to_owned))
                .ok()
                .flatten(),
            HostLink::Remote(_) => None,
        }
    }

    pub(crate) fn approve_setup(
        &self,
        project_id: ProjectId,
        hash: &str,
        run: bool,
        _action: PersonAction,
        cx: &mut App,
    ) -> Task<Result<(), OpError>> {
        match &self.link {
            HostLink::InProcess(workspace) => {
                self.relay(workspace.approve_setup(project_id, hash, run), cx)
            }
            HostLink::Remote(remote) => {
                let client = remote.client.clone();
                let hash = hash.to_owned();
                let task = async move {
                    client
                        .approve_setup(project_id, &hash, run)
                        .await
                        .map(|_| ())
                };
                self.remote_result(task, cx)
            }
        }
    }

    #[must_use]
    pub fn recovery(&self, id: &ThreadId, _cx: &App) -> bool {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.recovery(id))
                .unwrap_or(false),
            HostLink::Remote(remote) => remote
                .client
                .snapshot()
                .thread_runtimes
                .get(id)
                .is_some_and(|runtime| runtime.recovery.is_some()),
        }
    }

    #[must_use]
    pub fn resting(&self, id: &ThreadId, _cx: &App) -> bool {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.is_resting(id))
                .unwrap_or(false),
            HostLink::Remote(remote) => remote
                .client
                .snapshot()
                .thread_runtimes
                .get(id)
                .is_some_and(|runtime| runtime.resting),
        }
    }

    #[must_use]
    pub fn end_line(&self, id: &ThreadId, _cx: &App) -> Option<String> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.end_line(id))
                .ok()
                .flatten(),
            HostLink::Remote(remote) => remote
                .client
                .snapshot()
                .thread_runtimes
                .get(id)
                .and_then(|runtime| runtime.end_line.clone()),
        }
    }

    #[must_use]
    pub fn stopped_line(&self, id: &ThreadId, _cx: &App) -> Option<String> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.stopped_line(id))
                .ok()
                .flatten(),
            HostLink::Remote(remote) => remote
                .client
                .snapshot()
                .thread_runtimes
                .get(id)
                .and_then(|runtime| runtime.stopped_line.clone()),
        }
    }

    #[must_use]
    pub fn saved_icon_for_line(&self, line: &str, _cx: &App) -> Option<Arc<[u8]>> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.saved_icon_for_line(line))
                .ok()
                .flatten(),
            HostLink::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn saved_icon(&self, path: &Path, _cx: &App) -> Option<Arc<[u8]>> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.saved_icon(path))
                .ok()
                .flatten(),
            HostLink::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn is_saved_acp(&self, line: &str, _cx: &App) -> bool {
        let line = line.trim();
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.is_saved_acp(line))
                .unwrap_or(false),
            HostLink::Remote(remote) => remote
                .client
                .snapshot()
                .saved_programs
                .iter()
                .any(|saved| saved.acp && saved.line.trim() == line),
        }
    }

    #[must_use]
    pub fn screen_note(&self, id: &ThreadId, _cx: &App) -> Option<&'static str> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.screen_note(id))
                .ok()
                .flatten(),
            HostLink::Remote(_) => None,
        }
    }
}

impl kg_ui_shared::client::UiClient for HostClient {
    fn snapshot(&self) -> Arc<HostProjection> {
        self.snapshot_now()
    }

    fn grid(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<Arc<Grid>> {
        self.grid_now(thread_id, terminal)
    }

    fn is_remote(&self) -> bool {
        self.is_remote_link()
    }

    fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        HostClient::dispatch(self, op, cx)
    }

    fn watch_thread(&self, thread_id: &ThreadId) {
        HostClient::watch_thread(self, thread_id);
    }

    fn unwatch_thread(&self, thread_id: &ThreadId) {
        HostClient::unwatch_thread(self, thread_id);
    }

    fn watch_terminal(&self, thread_id: &ThreadId, terminal: Option<u32>, cx: &mut App) {
        HostClient::watch_terminal(self, thread_id, terminal, cx);
    }

    fn unwatch_terminal(&self, thread_id: &ThreadId, terminal: Option<u32>) {
        HostClient::unwatch_terminal(self, thread_id, terminal);
    }
}

#[cfg(test)]
mod tests;
