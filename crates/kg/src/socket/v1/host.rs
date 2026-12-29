use std::{collections::BTreeMap, sync::Arc};

use async_channel::Receiver;
use kg_core::{CoreEventSubscription, WorkspaceEvent, WorkspaceSnapshot};
use kg_domain::{
    ApprovalDetail, Event, Op, OpError, OpResult, PendingInteraction, PendingInteractionId,
    ProjectId, QueuedMessage, SavedProgram, Section, ThreadId, ThreadRuntime,
};
use kg_protocol::{CompactGrid, GridSnapshot, NotificationEvent, ServerHello};
use serde_json::Value;

#[derive(Clone, Debug)]
pub(crate) struct HostSnapshot {
    pub(crate) workspace: Arc<WorkspaceSnapshot>,
    pub(crate) sections: Vec<Section>,
    pub(crate) saved_programs: Vec<SavedProgram>,
    pub(crate) thread_runtimes: BTreeMap<ThreadId, ThreadRuntime>,
    pub(crate) queued: BTreeMap<ThreadId, Vec<QueuedMessage>>,
    pub(crate) pending_interactions: Vec<PendingInteraction>,
    pub(crate) standalone_approvals: Vec<PendingInteraction>,
}

impl HostSnapshot {
    pub(crate) fn pending(&self) -> Vec<PendingInteraction> {
        let mut pending = self.pending_interactions.clone();
        pending.extend(self.standalone_approvals.iter().cloned());
        pending
    }

    pub(crate) fn into_event(self, workspace: bool, pending: bool) -> EventSnapshot {
        let pending = pending.then(|| self.pending());
        let (workspace, thread_runtimes, queued) = if workspace {
            (Some(self.workspace), self.thread_runtimes, self.queued)
        } else {
            (None, BTreeMap::new(), BTreeMap::new())
        };
        EventSnapshot {
            workspace,
            thread_runtimes,
            queued,
            pending,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct EventSnapshot {
    pub(crate) workspace: Option<Arc<WorkspaceSnapshot>>,
    pub(crate) thread_runtimes: BTreeMap<ThreadId, ThreadRuntime>,
    pub(crate) queued: BTreeMap<ThreadId, Vec<QueuedMessage>>,
    pub(crate) pending: Option<Vec<PendingInteraction>>,
}

pub(crate) trait Host: Send + Sync + 'static {
    fn hello(&self) -> ServerHello;
    fn snapshot(&self) -> Result<HostSnapshot, OpError>;
    fn snapshot_for(&self, workspace: bool, pending: bool) -> Result<EventSnapshot, OpError> {
        Ok(self.snapshot()?.into_event(workspace, pending))
    }
    fn subscribe(&self) -> Result<CoreEventSubscription, OpError>;
    fn notification(&self, _event: &WorkspaceEvent) -> Result<Option<NotificationEvent>, OpError> {
        Ok(None)
    }
    fn replay_events(&self, _thread_id: &ThreadId, _after: u64) -> Result<Vec<Event>, OpError> {
        Ok(Vec::new())
    }
    fn interaction_title(
        &self,
        _thread_id: Option<&ThreadId>,
        _interaction_id: &PendingInteractionId,
    ) -> Result<Option<String>, OpError> {
        Ok(None)
    }
    fn interaction_detail(
        &self,
        _thread_id: Option<&ThreadId>,
        _interaction_id: &PendingInteractionId,
    ) -> Result<Option<ApprovalDetail>, OpError> {
        Ok(None)
    }
    fn dispatch(
        &self,
        op: Op,
        gone: &Receiver<()>,
        waiting: &mut dyn FnMut(&str),
        remote: bool,
    ) -> Result<OpResult, OpError>;
    fn grid(&self, thread_id: &ThreadId) -> Option<GridSnapshot>;
    fn grid_terminal(&self, thread_id: &ThreadId, _terminal: Option<u32>) -> Option<GridSnapshot> {
        self.grid(thread_id)
    }
    fn compact_grid(&self, thread_id: &ThreadId, terminal: Option<u32>) -> Option<CompactGrid> {
        self.grid_terminal(thread_id, terminal)
            .map(|snapshot| CompactGrid::from_snapshot(&snapshot))
    }
    fn answer(
        &self,
        _thread_id: &ThreadId,
        _interaction_id: PendingInteractionId,
        _option_id: String,
        _fields: BTreeMap<String, Value>,
    ) -> Result<OpResult, OpError> {
        Err(OpError::Invalid(
            "person answers are not available on this host".into(),
        ))
    }
    fn answer_standalone(
        &self,
        _interaction_id: PendingInteractionId,
        _option_id: String,
    ) -> Result<OpResult, OpError> {
        Err(OpError::Invalid(
            "person answers are not available on this host".into(),
        ))
    }
    fn cancel_question(
        &self,
        _thread_id: &ThreadId,
        _interaction_id: PendingInteractionId,
    ) -> Result<OpResult, OpError> {
        Err(OpError::Invalid(
            "person answers are not available on this host".into(),
        ))
    }
    fn approve_setup(
        &self,
        _project_id: ProjectId,
        _hash: String,
        _run: bool,
    ) -> Result<OpResult, OpError> {
        Err(OpError::Invalid(
            "person answers are not available on this host".into(),
        ))
    }
}
