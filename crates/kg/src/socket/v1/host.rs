use std::{collections::BTreeMap, sync::Arc};

use async_channel::Receiver;
use kg_core::{CoreEventSubscription, PreferenceSubscription, WorkspaceEvent, WorkspaceSnapshot};
use kg_domain::{
    Op, OpError, OpResult, PendingInteraction, PendingInteractionId, ProjectId, ThreadId,
};
use kg_protocol::{GridSnapshot, NotificationEvent, ServerHello};
use serde_json::Value;

#[derive(Clone, Debug)]
pub(crate) struct HostSnapshot {
    pub(crate) workspace: Arc<WorkspaceSnapshot>,
    pub(crate) pending: Vec<PendingInteraction>,
}

#[derive(Clone, Debug)]
pub(crate) struct EventSnapshot {
    pub(crate) workspace: Option<Arc<WorkspaceSnapshot>>,
    pub(crate) pending: Option<Vec<PendingInteraction>>,
}

pub(crate) trait Host: Send + Sync + 'static {
    fn hello(&self) -> ServerHello;
    fn snapshot(&self) -> Result<HostSnapshot, OpError>;
    fn snapshot_for(&self, workspace: bool, pending: bool) -> Result<EventSnapshot, OpError> {
        let snapshot = self.snapshot()?;
        Ok(EventSnapshot {
            workspace: workspace.then_some(snapshot.workspace),
            pending: pending.then_some(snapshot.pending),
        })
    }
    fn subscribe(&self) -> Result<CoreEventSubscription, OpError>;
    fn subscribe_preferences(&self) -> Option<PreferenceSubscription> {
        None
    }
    fn notification(&self, _event: &WorkspaceEvent) -> Result<Option<NotificationEvent>, OpError> {
        Ok(None)
    }
    fn dispatch(
        &self,
        op: Op,
        gone: &Receiver<()>,
        waiting: &mut dyn FnMut(&str),
    ) -> Result<OpResult, OpError>;
    fn grid(&self, thread_id: &ThreadId) -> Option<GridSnapshot>;
    fn grid_terminal(&self, thread_id: &ThreadId, _terminal: Option<u32>) -> Option<GridSnapshot> {
        self.grid(thread_id)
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
