use std::collections::BTreeMap;
use std::sync::Arc;

use gpui::{App, Entity, Task};
use kg_core::{CoreEventSubscription, Grid, Workspace, WorkspaceSnapshot};
use kg_domain::{
    Environment, EnvironmentId, MessageOrigin, Op, OpError, OpResult, PendingInteractionId,
    Project, ProjectId, Thread, ThreadId, ThreadIndicator,
};
use kg_protocol::GridSnapshot;

#[derive(Clone, Debug)]
pub struct InProcessHost {
    workspace: Entity<Workspace>,
}

impl InProcessHost {
    #[must_use]
    pub fn new(workspace: Entity<Workspace>) -> Self {
        Self { workspace }
    }

    pub fn answer(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        option_id: String,
        fields: BTreeMap<String, serde_json::Value>,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        Workspace::answer_fields(thread_id, interaction_id, option_id, fields, cx)
    }

    pub fn answer_standalone(
        &self,
        interaction_id: PendingInteractionId,
        option_id: String,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        Workspace::answer_standalone(interaction_id, option_id, cx)
    }

    pub fn cancel_question(
        &self,
        thread_id: &ThreadId,
        interaction_id: PendingInteractionId,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        Workspace::cancel_question(thread_id, interaction_id, cx)
    }

    pub fn dispatch(&self, op: Op, cx: &mut App) -> Task<Result<OpResult, OpError>> {
        Workspace::dispatch(op, cx)
    }

    pub fn dispatch_with_origin(
        &self,
        op: Op,
        origin: MessageOrigin,
        cx: &mut App,
    ) -> Task<Result<OpResult, OpError>> {
        Workspace::dispatch_with_origin(op, origin, cx)
    }

    #[must_use]
    pub fn environment(&self, id: &EnvironmentId, cx: &App) -> Option<Environment> {
        self.workspace
            .read(cx)
            .environment(id)
            .map(|environment| environment.read(cx).record().clone())
    }

    #[must_use]
    pub fn grid(&self, thread_id: &ThreadId, terminal: Option<u32>, cx: &App) -> Option<Arc<Grid>> {
        self.workspace.read(cx).grid(thread_id, terminal)
    }

    pub fn grid_snapshot(
        &self,
        thread_id: &ThreadId,
        cx: &App,
    ) -> Task<Result<Option<GridSnapshot>, OpError>> {
        Task::ready(Ok(self
            .workspace
            .read(cx)
            .grid(thread_id, None)
            .map(|grid| GridSnapshot::from(grid.as_ref()))))
    }

    #[must_use]
    pub fn project(&self, id: &ProjectId, cx: &App) -> Option<Project> {
        self.workspace
            .read(cx)
            .project(id)
            .map(|project| project.read(cx).record().clone())
    }

    #[must_use]
    pub fn saved_icon_for_line(&self, line: &str, cx: &App) -> Option<Arc<[u8]>> {
        self.workspace.read(cx).saved_icon_for_line(line)
    }

    #[must_use]
    pub fn snapshot(&self, cx: &App) -> Arc<WorkspaceSnapshot> {
        self.workspace.read(cx).snapshot(cx)
    }

    #[must_use]
    pub fn subscribe_events(&self, cx: &App) -> CoreEventSubscription {
        self.workspace.read(cx).subscribe_events()
    }

    #[must_use]
    pub fn thread(&self, id: &ThreadId, cx: &App) -> Option<Thread> {
        self.workspace
            .read(cx)
            .thread(id)
            .map(|thread| thread.read(cx).record().clone())
    }

    #[must_use]
    pub fn thread_indicator(&self, thread: &Thread, cx: &App) -> ThreadIndicator {
        self.workspace.read(cx).thread_indicator(thread, cx)
    }

    #[must_use]
    pub fn workspace(&self) -> &Entity<Workspace> {
        &self.workspace
    }
}
