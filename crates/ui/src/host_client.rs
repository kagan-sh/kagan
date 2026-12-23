use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, Global, Subscription, Task, Window,
};
use kg_core::{
    Approval, CoreEvent, CoreEventItem, CoreEventSubscription, Grid, UiDispatch, Workspace,
    WorkspaceEvent, WorkspaceSnapshot,
};
use kg_domain::{
    Environment, EnvironmentId, ExtraTerminal, Forks, Keymap, MessageOrigin, Op, OpError, OpResult,
    PendingInteraction, PendingInteractionId, Project, ProjectId, QueuedMessage, Sidebar, Thread,
    ThreadId, ThreadIndicator, ThreadStatus, Timestamp,
};
use kg_protocol::GridSnapshot;
use serde_json::Value;

mod remote;
#[cfg(test)]
mod remote_test;
#[cfg(test)]
mod support_test;

pub use remote::{RemoteHostClient, RemoteTarget};

enum Bridge {
    InProcess { _subscription: Subscription },
    Remote { _task: Task<()> },
}

struct HostEvents {
    _bridge: Bridge,
}

impl EventEmitter<WorkspaceEvent> for HostEvents {}

fn spawn_events(subscription: CoreEventSubscription, cx: &mut Context<HostEvents>) -> Task<()> {
    let mut subscription = subscription;
    cx.spawn(async move |this, cx| {
        loop {
            let event = match subscription.recv().await {
                CoreEventItem::Event(event) => workspace_event(&event),
                CoreEventItem::Lagged(_) => WorkspaceEvent::Changed,
                CoreEventItem::Closed => break,
            };
            if this.update(cx, |_, cx| cx.emit(event)).is_err() {
                break;
            }
        }
    })
}

fn workspace_event(event: &CoreEvent) -> WorkspaceEvent {
    match event {
        CoreEvent::WorkspaceChanged { .. } => WorkspaceEvent::Changed,
        CoreEvent::ThreadEvent { project_id, event } => WorkspaceEvent::Event {
            event: event.clone(),
            project_id: project_id.clone(),
        },
        CoreEvent::ScreenDirty { thread_id, extra } => {
            WorkspaceEvent::Screen(thread_id.clone(), *extra)
        }
    }
}

#[derive(Clone, Debug)]
pub struct HostClient {
    transport: HostTransport,
    events: Entity<HostEvents>,
}

#[derive(Clone, Debug)]
enum HostTransport {
    InProcess(Entity<Workspace>),
    Remote(RemoteHostClient),
}

impl Global for HostClient {}

impl HostClient {
    pub fn install_in_process(cx: &mut App) {
        let workspace = Workspace::global(cx);
        let events = cx.new(|cx| {
            let subscription = cx.subscribe(&workspace, |_, _, event: &WorkspaceEvent, cx| {
                cx.emit(event.clone());
            });
            HostEvents {
                _bridge: Bridge::InProcess {
                    _subscription: subscription,
                },
            }
        });
        cx.set_global(Self {
            transport: HostTransport::InProcess(workspace),
            events,
        });
    }

    pub fn install_remote(remote: RemoteHostClient, cx: &mut App) {
        let subscription = remote.subscribe_events();
        let events = cx.new(|cx| HostEvents {
            _bridge: Bridge::Remote {
                _task: spawn_events(subscription, cx),
            },
        });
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
    pub fn workspace(&self) -> Option<&Entity<Workspace>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => Some(workspace),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn snapshot(&self, cx: &App) -> Arc<WorkspaceSnapshot> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).snapshot(cx),
            HostTransport::Remote(remote) => remote.snapshot(),
        }
    }

    pub fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        match &self.transport {
            HostTransport::InProcess(_) => Workspace::dispatch(op, cx),
            HostTransport::Remote(remote) => remote.dispatch(op, cx),
        }
    }

    pub fn dispatch_with_origin(
        &self,
        op: Op,
        origin: MessageOrigin,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        match &self.transport {
            HostTransport::InProcess(_) => Workspace::dispatch_with_origin(op, origin, cx),
            HostTransport::Remote(_) => Task::ready(Err(OpError::Invalid(
                "custom message origins over remote host are not supported yet".into(),
            ))),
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
        match &self.transport {
            HostTransport::InProcess(_) => {
                Workspace::answer_fields(thread_id, interaction_id, option_id, fields, cx)
            }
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
        match &self.transport {
            HostTransport::InProcess(_) => {
                Workspace::answer_standalone(interaction_id, option_id, cx)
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
        match &self.transport {
            HostTransport::InProcess(_) => {
                Workspace::cancel_question(thread_id, interaction_id, cx)
            }
            HostTransport::Remote(_) => Task::ready(Err(OpError::Invalid(
                "cancelling a question over remote host is not supported yet".into(),
            ))),
        }
    }

    #[must_use]
    pub fn grid(&self, thread_id: &ThreadId, terminal: Option<u32>, cx: &App) -> Option<Arc<Grid>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).grid(thread_id, terminal),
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
                .read(cx)
                .grid(thread_id, None)
                .map(|grid| GridSnapshot::from(grid.as_ref())))),
            HostTransport::Remote(remote) => remote.grid_snapshot(thread_id, cx),
        }
    }

    #[must_use]
    pub fn subscribe_events(&self, cx: &App) -> CoreEventSubscription {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).subscribe_events(),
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
    pub fn approvals(&self, cx: &App) -> Vec<Approval> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                workspace.read(cx).approvals().cloned().collect()
            }
            HostTransport::Remote(_) => Vec::new(),
        }
    }

    #[must_use]
    pub fn needs_a_person(&self, id: &PendingInteractionId, cx: &App) -> bool {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).needs_a_person(id),
            HostTransport::Remote(remote) => remote.needs_a_person(id),
        }
    }

    #[must_use]
    pub fn thread(&self, id: &ThreadId, cx: &App) -> Option<Thread> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(cx)
                .thread(id)
                .map(|thread| thread.read(cx).record().clone()),
            HostTransport::Remote(remote) => remote.thread(id),
        }
    }

    #[must_use]
    pub fn thread_records(&self, cx: &App) -> Vec<Thread> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).thread_records(cx),
            HostTransport::Remote(remote) => remote.snapshot().threads.clone(),
        }
    }

    pub fn active_pending_interactions(
        &self,
        cx: &mut App,
    ) -> Task<Option<Vec<PendingInteraction>>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                cx.background_spawn(workspace.read(cx).active_pending_interactions())
            }
            HostTransport::Remote(remote) => Task::ready(Some(remote.pending_interactions())),
        }
    }

    #[must_use]
    pub fn extras(&self, id: &ThreadId, cx: &App) -> Option<Vec<ExtraTerminal>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => Some(workspace.read(cx).extras(id)),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn project(&self, id: &ProjectId, cx: &App) -> Option<Project> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(cx)
                .project(id)
                .map(|project| project.read(cx).record().clone()),
            HostTransport::Remote(remote) => remote.project(id),
        }
    }

    #[must_use]
    pub fn environment(&self, id: &EnvironmentId, cx: &App) -> Option<Environment> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(cx)
                .environment(id)
                .map(|environment| environment.read(cx).record().clone()),
            HostTransport::Remote(remote) => remote.environment(id),
        }
    }

    #[must_use]
    pub fn sidebar(&self, cx: &App) -> Sidebar {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).sidebar(cx),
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
    pub fn thread_state(&self, id: &ThreadId, cx: &App) -> Option<(ThreadStatus, bool)> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).thread(id).map(|thread| {
                let thread = thread.read(cx);
                (thread.record().status, thread.busy())
            }),
            HostTransport::Remote(remote) => remote
                .thread(id)
                .map(|thread| (thread.status, thread.status.live())),
        }
    }

    #[must_use]
    pub fn forks(&self, id: &ThreadId, cx: &App) -> Forks {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(cx)
                .thread(id)
                .map_or(Forks::None, |thread| thread.read(cx).forks().clone()),
            HostTransport::Remote(_) => Forks::None,
        }
    }

    #[must_use]
    pub fn queued(&self, id: &ThreadId, cx: &App) -> Vec<QueuedMessage> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).queued(id).to_vec(),
            HostTransport::Remote(_) => Vec::new(),
        }
    }

    #[must_use]
    pub fn clock_now(&self, cx: &App) -> Timestamp {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).clock_now(),
            HostTransport::Remote(_) => Timestamp(kg_domain::unix_now().saturating_mul(1000)),
        }
    }

    #[must_use]
    pub fn needs_count(&self, cx: &App) -> usize {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).needs_count(cx),
            HostTransport::Remote(remote) => remote.needs_count(),
        }
    }

    #[must_use]
    pub fn busy_threads(&self, cx: &App) -> usize {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).busy_threads(cx),
            HostTransport::Remote(remote) => remote.busy_threads(),
        }
    }

    #[must_use]
    pub fn running_programs(&self, cx: &App) -> usize {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).running_programs(cx),
            HostTransport::Remote(remote) => remote.running_programs(),
        }
    }

    #[must_use]
    pub fn freeing_space(&self, cx: &App) -> Option<bool> {
        match &self.transport {
            HostTransport::InProcess(workspace) => Some(workspace.read(cx).freeing_space()),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn data_dir(&self, cx: &App) -> Option<PathBuf> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                Some(workspace.read(cx).data_dir().to_path_buf())
            }
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn keymap(&self, cx: &App) -> Keymap {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).keymap().clone(),
            HostTransport::Remote(_) => Keymap::default(),
        }
    }

    #[doc = "# Errors\n\nReturns an error when the host is remote."]
    pub fn reload_keymap(&self, cx: &mut App) -> Result<(), OpError> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                workspace.update(cx, Workspace::reload_keymap);
                Ok(())
            }
            HostTransport::Remote(_) => Err(OpError::Invalid(
                "reloading the keymap over a remote host is not supported yet".into(),
            )),
        }
    }

    #[doc = "# Errors\n\nReturns an error when the host is remote."]
    pub fn set_ui_driver(&self, dispatch: UiDispatch, cx: &mut App) -> Result<(), OpError> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                workspace.update(cx, |workspace, _| workspace.set_ui_driver(dispatch));
                Ok(())
            }
            HostTransport::Remote(_) => Err(OpError::Invalid(
                "installing a UI driver over a remote host is not supported yet".into(),
            )),
        }
    }

    pub fn stop_for_quit(&self, cx: &mut App) -> Task<Result<(), OpError>> {
        match &self.transport {
            HostTransport::InProcess(_) => Workspace::stop_for_quit(cx),
            HostTransport::Remote(_) => Task::ready(Err(OpError::Invalid(
                "stopping running programs for quit over a remote host is not supported yet".into(),
            ))),
        }
    }

    #[must_use]
    pub fn keymap_error(&self, cx: &App) -> Option<String> {
        match &self.transport {
            HostTransport::InProcess(workspace) => {
                workspace.read(cx).keymap_error().map(str::to_owned)
            }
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
        match &self.transport {
            HostTransport::InProcess(_) => {
                let task = Workspace::approve_setup(project_id, hash, run, cx);
                cx.spawn(async move |_| task.await)
            }
            HostTransport::Remote(_) => Task::ready(Err(OpError::Invalid(
                "approving a setup script over a remote host is not supported yet".into(),
            ))),
        }
    }

    #[must_use]
    pub fn recovery(&self, id: &ThreadId, cx: &App) -> bool {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).recovery(id),
            HostTransport::Remote(_) => false,
        }
    }

    #[must_use]
    pub fn end_line(&self, id: &ThreadId, cx: &App) -> Option<String> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).end_line(id),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn stopped_line(&self, id: &ThreadId, cx: &App) -> Option<String> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).stopped_line(id),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn thread_indicator(&self, thread: &Thread, cx: &App) -> ThreadIndicator {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).thread_indicator(thread, cx),
            HostTransport::Remote(remote) => remote.thread_indicator(thread),
        }
    }

    #[must_use]
    pub fn thread_indicators(&self, cx: &App) -> HashMap<ThreadId, ThreadIndicator> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).thread_indicators(cx),
            HostTransport::Remote(remote) => remote.thread_indicators(),
        }
    }

    #[must_use]
    pub fn saved_icon_for_line(&self, line: &str, cx: &App) -> Option<Arc<[u8]>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).saved_icon_for_line(line),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn saved_icon(&self, path: &Path, cx: &App) -> Option<Arc<[u8]>> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).saved_icon(path),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn is_saved_acp(&self, line: &str, cx: &App) -> bool {
        let line = line.trim();
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).is_saved_acp(line),
            HostTransport::Remote(remote) => remote
                .snapshot()
                .saved_programs
                .iter()
                .any(|saved| saved.acp && saved.line.trim() == line),
        }
    }

    #[must_use]
    pub fn is_preview(&self, cx: &App) -> Option<bool> {
        match &self.transport {
            HostTransport::InProcess(workspace) => Some(workspace.read(cx).is_preview()),
            HostTransport::Remote(_) => None,
        }
    }

    #[must_use]
    pub fn screen_note(&self, id: &ThreadId, cx: &App) -> Option<&'static str> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace.read(cx).screen_note(id),
            HostTransport::Remote(_) => None,
        }
    }
}

#[cfg(test)]
mod tests;
