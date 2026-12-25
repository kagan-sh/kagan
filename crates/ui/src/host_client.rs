use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{App, AppContext as _, Context, Entity, Global, Subscription, Task, Window};
use kg_core::{
    Approval, CoreEventSubscription, Grid, UiDispatch, WorkspaceEvent, WorkspaceHandle,
    WorkspaceSnapshot,
};
use kg_domain::{
    Environment, EnvironmentId, ExtraTerminal, Forks, Keymap, Op, OpError, OpResult,
    PendingInteraction, PendingInteractionId, Project, ProjectId, QueuedMessage, Sidebar, Thread,
    ThreadId, ThreadIndicator, ThreadStatus, Timestamp,
};
use kg_protocol::GridSnapshot;
use serde_json::Value;

mod events;
mod remote;
#[cfg(test)]
mod remote_test;
#[cfg(test)]
mod support_test;

use events::HostEvents;
pub use remote::{RemoteHostClient, RemoteTarget};

#[derive(Clone, Debug)]
pub struct HostClient {
    transport: HostTransport,
    events: Entity<HostEvents>,
}

#[derive(Clone, Debug)]
enum HostTransport {
    InProcess(WorkspaceHandle),
    Remote(RemoteHostClient),
}

impl Global for HostClient {}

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
        let events = cx.new(|cx| HostEvents::lossless(&workspace, cx));
        let quit = workspace.clone();
        cx.on_app_quit(move |_| {
            quit.end_programs();
            async {}
        })
        .detach();
        cx.set_global(Self {
            transport: HostTransport::InProcess(workspace),
            events,
        });
    }

    pub fn install_remote(remote: RemoteHostClient, cx: &mut App) {
        let subscription = remote.subscribe_events();
        let events = cx.new(|cx| HostEvents::remote(subscription, cx));
        cx.set_global(Self {
            transport: HostTransport::Remote(remote),
            events,
        });
    }

    #[doc = "# Errors\n\nReturns an error when the remote host cannot be reached or refuses the session."]
    pub fn connect_remote(target: RemoteTarget, cx: &mut App) -> Result<(), OpError> {
        let remote = RemoteHostClient::connect(target)?;
        Self::install_remote(remote, cx);
        Ok(())
    }

    #[must_use]
    pub fn global(cx: &App) -> Self {
        cx.global::<Self>().clone()
    }

    #[must_use]
    pub fn try_global(cx: &App) -> Option<Self> {
        cx.try_global::<Self>().cloned()
    }

    #[must_use]
    pub fn workspace(&self) -> Option<&WorkspaceHandle> {
        match &self.transport {
            HostTransport::InProcess(workspace) => Some(workspace),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn updater(&self) -> Option<kg_core::Updater> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.updater().ok(),
            HostTransport::Remote(_) => None,
        }
    }

    #[doc = "# Panics\n\nPanics when the workspace has closed."]
    #[must_use]
    pub fn snapshot(&self, _cx: &App) -> Arc<WorkspaceSnapshot> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                match workspace.read(|workspace, _| workspace.snapshot()) {
                    Ok(snapshot) => snapshot,
                    Err(error) => panic!("workspace closed: {error}"),
                }
            }
            HostTransport::Remote(remote) => remote.snapshot(),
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

    pub fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        if kg_core::asks_person(&op) && crate::synthetic::refuse_for_person() {
            return Task::ready(Err(OpError::Invalid(kg_domain::UI_PERSON_ONLY.into())));
        }
        match &self.transport {
            HostTransport::InProcess(workspace) => self.relay(workspace.dispatch(op), cx),
            HostTransport::Remote(remote) => remote.dispatch(op, cx),
        }
    }

    pub fn wake_shown(&self, id: &ThreadId, cx: &mut App) -> Task<Result<(), OpError>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => self.relay(workspace.wake_shown(id), cx),
            HostTransport::Remote(_) => Task::ready(Ok(())),
        }
    }

    pub fn answer(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: BTreeMap<String, Value>,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        if crate::synthetic::refuse_for_person() {
            return Task::ready(Err(OpError::Invalid(kg_domain::UI_PERSON_ONLY.into())));
        }
        match &self.transport {
            HostTransport::InProcess(workspace) => self.relay(
                workspace.answer_fields(thread_id, interaction_id, option_id, fields),
                cx,
            ),
            HostTransport::Remote(remote) => {
                remote.answer(thread_id, interaction_id, option_id, fields, cx)
            }
        }
    }

    pub fn answer_standalone(
        &self,
        interaction_id: PendingInteractionId,
        option_id: String,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        if crate::synthetic::refuse_for_person() {
            return Task::ready(Err(OpError::Invalid(kg_domain::UI_PERSON_ONLY.into())));
        }
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                self.relay(workspace.answer_standalone(interaction_id, option_id), cx)
            }
            HostTransport::Remote(remote) => {
                remote.answer_standalone(interaction_id, option_id, cx)
            }
        }
    }

    pub fn cancel_question(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        if crate::synthetic::refuse_for_person() {
            return Task::ready(Err(OpError::Invalid(kg_domain::UI_PERSON_ONLY.into())));
        }
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                self.relay(workspace.cancel_question(thread_id, interaction_id), cx)
            }
            HostTransport::Remote(_) => Task::ready(Err(OpError::Invalid(
                "cancelling a question over remote host is not supported yet".into(),
            ))),
        }
    }

    #[must_use]
    pub fn grid(
        &self,
        thread_id: &ThreadId,
        terminal: Option<u32>,
        _cx: &App,
    ) -> Option<Arc<Grid>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.grid(thread_id, terminal))
                .ok()
                .flatten(),
            HostTransport::Remote(_) => None,
        }
    }

    pub fn grid_snapshot(
        &self,
        thread_id: &ThreadId,
        cx: &mut App,
    ) -> Task<Result<Option<GridSnapshot>, OpError>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => Task::ready(Ok(workspace
                .read(|workspace, _| workspace.grid(thread_id, None))
                .ok()
                .flatten()
                .map(|grid| GridSnapshot::from(grid.as_ref())))),
            HostTransport::Remote(remote) => remote.grid_snapshot(thread_id, cx),
        }
    }

    #[doc = "# Panics\n\nPanics when the workspace has closed."]
    pub fn subscribe_events(&self, _cx: &App) -> CoreEventSubscription {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                match workspace.read(|workspace, _| workspace.subscribe_events()) {
                    Ok(subscription) => subscription,
                    Err(error) => panic!("workspace closed: {error}"),
                }
            }
            HostTransport::Remote(remote) => remote.subscribe_events(),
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
    pub fn approvals(&self, _cx: &App) -> Vec<Approval> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.approvals().cloned().collect())
                .unwrap_or_default(),
            HostTransport::Remote(_) => Vec::new(),
        }
    }

    #[must_use]
    pub fn needs_a_person(&self, id: &PendingInteractionId, _cx: &App) -> bool {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.needs_a_person(id))
                .unwrap_or(false),
            HostTransport::Remote(remote) => remote.needs_a_person(id),
        }
    }

    #[must_use]
    pub fn thread(&self, id: &ThreadId, _cx: &App) -> Option<Thread> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.thread(id).map(|thread| thread.record().clone()))
                .ok()
                .flatten(),
            HostTransport::Remote(remote) => remote.thread(id),
        }
    }

    #[must_use]
    pub fn thread_records(&self, _cx: &App) -> Vec<Thread> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.thread_records())
                .unwrap_or_default(),
            HostTransport::Remote(remote) => remote.snapshot().threads.clone(),
        }
    }

    #[doc = "# Panics\n\nPanics when the workspace has closed."]
    pub fn active_pending_interactions(
        &self,
        cx: &mut App,
    ) -> Task<Option<Vec<PendingInteraction>>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                let pending =
                    match workspace.read(|workspace, _| workspace.active_pending_interactions()) {
                        Ok(pending) => pending,
                        Err(error) => panic!("workspace closed: {error}"),
                    };
                cx.background_spawn(pending)
            }
            HostTransport::Remote(remote) => Task::ready(Some(remote.pending_interactions())),
        }
    }

    #[must_use]
    pub fn extras(&self, id: &ThreadId, _cx: &App) -> Option<Vec<ExtraTerminal>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                workspace.read(|workspace, _| workspace.extras(id)).ok()
            }
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn project(&self, id: &ProjectId, _cx: &App) -> Option<Project> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| {
                    workspace
                        .project(id)
                        .map(|project| project.record().clone())
                })
                .ok()
                .flatten(),
            HostTransport::Remote(remote) => remote.project(id),
        }
    }

    #[must_use]
    pub fn environment(&self, id: &EnvironmentId, _cx: &App) -> Option<Environment> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| {
                    workspace
                        .environment(id)
                        .map(|environment| environment.record().clone())
                })
                .ok()
                .flatten(),
            HostTransport::Remote(remote) => remote.environment(id),
        }
    }

    #[must_use]
    pub fn sidebar(&self, _cx: &App) -> Sidebar {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.sidebar())
                .unwrap_or_else(|_| Sidebar::new(Vec::new(), Vec::new(), Vec::new())),
            HostTransport::Remote(remote) => {
                let snapshot = remote.snapshot();
                Sidebar::new(
                    snapshot.projects.clone(),
                    snapshot.sections.clone(),
                    snapshot.threads.clone(),
                )
            }
        }
    }

    #[must_use]
    pub fn thread_state(&self, id: &ThreadId, _cx: &App) -> Option<(ThreadStatus, bool)> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| {
                    workspace
                        .thread(id)
                        .map(|thread| (thread.record().status, thread.busy()))
                })
                .ok()
                .flatten(),
            HostTransport::Remote(remote) => remote
                .thread(id)
                .map(|thread| (thread.status, thread.status.live())),
        }
    }

    #[must_use]
    pub fn forks(&self, id: &ThreadId, _cx: &App) -> Forks {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| {
                    workspace
                        .thread(id)
                        .map_or(Forks::None, |thread| thread.forks().clone())
                })
                .unwrap_or(Forks::None),
            HostTransport::Remote(_) => Forks::None,
        }
    }

    #[must_use]
    pub fn queued(&self, id: &ThreadId, _cx: &App) -> Vec<QueuedMessage> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.queued(id).to_vec())
                .unwrap_or_default(),
            HostTransport::Remote(_) => Vec::new(),
        }
    }

    #[must_use]
    pub fn clock_now(&self, _cx: &App) -> Timestamp {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.clock_now())
                .unwrap_or(Timestamp(0)),
            HostTransport::Remote(_) => Timestamp(kg_domain::unix_now().saturating_mul(1000)),
        }
    }

    #[must_use]
    pub fn needs_count(&self, _cx: &App) -> usize {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.needs_count())
                .unwrap_or(0),
            HostTransport::Remote(remote) => remote.needs_count(),
        }
    }

    #[must_use]
    pub fn busy_threads(&self, _cx: &App) -> usize {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.busy_threads())
                .unwrap_or(0),
            HostTransport::Remote(remote) => remote.busy_threads(),
        }
    }

    #[must_use]
    pub fn running_programs(&self, _cx: &App) -> usize {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.running_programs())
                .unwrap_or(0),
            HostTransport::Remote(remote) => remote.running_programs(),
        }
    }

    #[must_use]
    pub fn freeing_space(&self, _cx: &App) -> Option<bool> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.freeing_space())
                .ok(),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn data_dir(&self, _cx: &App) -> Option<PathBuf> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.data_dir().to_path_buf())
                .ok(),
            HostTransport::Remote(_) => None,
        }
    }

    #[doc = "# Panics\n\nPanics when the workspace is not open."]
    #[must_use]
    pub fn themes_dir(&self, cx: &App) -> PathBuf {
        match self.data_dir(cx) {
            Some(data) => data.join("themes"),
            None => panic!("the workspace is open"),
        }
    }

    #[must_use]
    pub fn keymap(&self, _cx: &App) -> Keymap {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.keymap().clone())
                .unwrap_or_default(),
            HostTransport::Remote(_) => Keymap::default(),
        }
    }

    #[doc = "# Errors\n\nReturns an error when the host is remote."]
    pub fn reload_keymap(&self, cx: &mut App) -> Result<(), OpError> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                let result = workspace
                    .update(kg_core::Workspace::reload_keymap)
                    .map_err(|_| OpError::Failed("workspace is not open".into()));
                if result.is_ok() {
                    self.drain(cx);
                }
                result
            }
            HostTransport::Remote(_) => Err(OpError::Invalid(
                "reloading the keymap over a remote host is not supported yet".into(),
            )),
        }
    }

    #[doc = "# Errors\n\nReturns an error when the host is remote."]
    pub fn set_ui_driver(&self, dispatch: UiDispatch, cx: &mut App) -> Result<(), OpError> {
        let _ = cx;
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .update(|workspace, _| workspace.set_ui_driver(dispatch))
                .map_err(|_| OpError::Failed("workspace is not open".into())),
            HostTransport::Remote(_) => Err(OpError::Invalid(
                "installing a UI driver over a remote host is not supported yet".into(),
            )),
        }
    }

    pub fn stop_for_quit(&self, cx: &mut App) -> Task<Result<(), OpError>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => self.relay(workspace.stop_for_quit(), cx),
            HostTransport::Remote(_) => Task::ready(Err(OpError::Invalid(
                "stopping running programs for quit over a remote host is not supported yet".into(),
            ))),
        }
    }

    pub fn quit_abandoned(&self) {
        if let HostTransport::InProcess(workspace) = &self.transport {
            let _ = workspace.update(|workspace, _| workspace.quit_abandoned());
        }
    }

    #[must_use]
    pub fn keymap_error(&self, _cx: &App) -> Option<String> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.keymap_error().map(str::to_owned))
                .ok()
                .flatten(),
            HostTransport::Remote(_) => None,
        }
    }

    pub fn approve_setup(
        &self,
        project_id: ProjectId,
        hash: &str,
        run: bool,
        cx: &mut App,
    ) -> Task<Result<(), OpError>> {
        if crate::synthetic::refuse_for_person() {
            return Task::ready(Err(OpError::Invalid(kg_domain::UI_PERSON_ONLY.into())));
        }
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                self.relay(workspace.approve_setup(project_id, hash, run), cx)
            }
            HostTransport::Remote(_) => Task::ready(Err(OpError::Invalid(
                "approving a setup script over a remote host is not supported yet".into(),
            ))),
        }
    }

    #[must_use]
    pub fn recovery(&self, id: &ThreadId, _cx: &App) -> bool {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.recovery(id))
                .unwrap_or(false),
            HostTransport::Remote(_) => false,
        }
    }

    #[must_use]
    pub fn resting(&self, id: &ThreadId, _cx: &App) -> bool {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.is_resting(id))
                .unwrap_or(false),
            HostTransport::Remote(_) => false,
        }
    }

    #[must_use]
    pub fn end_line(&self, id: &ThreadId, _cx: &App) -> Option<String> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.end_line(id))
                .ok()
                .flatten(),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn stopped_line(&self, id: &ThreadId, _cx: &App) -> Option<String> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.stopped_line(id))
                .ok()
                .flatten(),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn thread_indicator(&self, thread: &Thread, _cx: &App) -> ThreadIndicator {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.thread_indicator(thread))
                .unwrap_or(ThreadIndicator::Needs),
            HostTransport::Remote(remote) => remote.thread_indicator(thread),
        }
    }

    #[must_use]
    pub fn thread_indicators(&self, _cx: &App) -> HashMap<ThreadId, ThreadIndicator> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.thread_indicators())
                .unwrap_or_default(),
            HostTransport::Remote(remote) => remote.thread_indicators(),
        }
    }

    #[must_use]
    pub fn saved_icon_for_line(&self, line: &str, _cx: &App) -> Option<Arc<[u8]>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.saved_icon_for_line(line))
                .ok()
                .flatten(),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn saved_icon(&self, path: &Path, _cx: &App) -> Option<Arc<[u8]>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.saved_icon(path))
                .ok()
                .flatten(),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn is_saved_acp(&self, line: &str, _cx: &App) -> bool {
        let line = line.trim();
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.is_saved_acp(line))
                .unwrap_or(false),
            HostTransport::Remote(remote) => remote
                .snapshot()
                .saved_programs
                .iter()
                .any(|saved| saved.acp && saved.line.trim() == line),
        }
    }

    #[must_use]
    pub fn is_preview(&self, _cx: &App) -> Option<bool> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                workspace.read(|workspace, _| workspace.is_preview()).ok()
            }
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn screen_note(&self, id: &ThreadId, _cx: &App) -> Option<&'static str> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.screen_note(id))
                .ok()
                .flatten(),
            HostTransport::Remote(_) => None,
        }
    }
}

#[cfg(test)]
mod tests;
