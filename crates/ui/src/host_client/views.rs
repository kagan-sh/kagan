use std::collections::HashMap;

use gpui::{App, AppContext as _, Task};
use kg_core::Approval;
use kg_domain::{
    Environment, EnvironmentId, ExtraTerminal, Forks, PendingInteraction, PendingInteractionId,
    Project, ProjectId, QueuedMessage, Sidebar, Thread, ThreadId, ThreadStatus, Timestamp,
};

use super::HostClient;

impl HostClient {
    #[must_use]
    pub fn approvals(&self, _cx: &App) -> Vec<Approval> {
        self.workspace
            .read(|workspace, _| workspace.approvals().cloned().collect())
            .unwrap_or_default()
    }

    #[must_use]
    pub fn needs_a_person(&self, id: &PendingInteractionId, _cx: &App) -> bool {
        self.workspace
            .read(|workspace, _| workspace.needs_a_person(id))
            .unwrap_or(false)
    }

    #[must_use]
    pub fn thread(&self, id: &ThreadId, _cx: &App) -> Option<Thread> {
        self.workspace
            .read(|workspace, _| workspace.thread(id).map(|thread| thread.record().clone()))
            .ok()
            .flatten()
    }

    #[must_use]
    pub fn thread_records(&self, _cx: &App) -> Vec<Thread> {
        self.workspace
            .read(|workspace, _| workspace.thread_records())
            .unwrap_or_default()
    }

    pub(crate) fn active_pending_interactions(
        &self,
        cx: &mut App,
    ) -> Task<Option<Vec<PendingInteraction>>> {
        let pending = match self
            .workspace
            .read(|workspace, _| workspace.active_pending_interactions())
        {
            Ok(pending) => pending,
            Err(error) => panic!("workspace closed: {error}"),
        };
        cx.background_spawn(pending)
    }

    #[must_use]
    pub fn extras(&self, id: &ThreadId, _cx: &App) -> Option<Vec<ExtraTerminal>> {
        self.workspace
            .read(|workspace, _| workspace.extras(id))
            .ok()
    }

    #[must_use]
    pub fn project(&self, id: &ProjectId, _cx: &App) -> Option<Project> {
        self.workspace
            .read(|workspace, _| {
                workspace
                    .project(id)
                    .map(|project| project.record().clone())
            })
            .ok()
            .flatten()
    }

    #[must_use]
    pub fn environment(&self, id: &EnvironmentId, _cx: &App) -> Option<Environment> {
        self.workspace
            .read(|workspace, _| {
                workspace
                    .environment(id)
                    .map(|environment| environment.record().clone())
            })
            .ok()
            .flatten()
    }

    #[must_use]
    pub fn sidebar(&self, _cx: &App) -> Sidebar {
        self.workspace
            .read(|workspace, _| workspace.sidebar())
            .unwrap_or_else(|_| Sidebar::new(Vec::new(), Vec::new(), Vec::new()))
    }

    #[must_use]
    pub fn thread_state(&self, id: &ThreadId, _cx: &App) -> Option<(ThreadStatus, bool)> {
        self.workspace
            .read(|workspace, _| {
                workspace
                    .thread(id)
                    .map(|thread| (thread.record().status, thread.busy()))
            })
            .ok()
            .flatten()
    }

    #[must_use]
    pub fn forks(&self, id: &ThreadId, _cx: &App) -> Forks {
        self.workspace
            .read(|workspace, _| {
                workspace
                    .thread(id)
                    .map_or(Forks::None, |thread| thread.forks().clone())
            })
            .unwrap_or(Forks::None)
    }

    #[must_use]
    pub fn queued(&self, id: &ThreadId, _cx: &App) -> Vec<QueuedMessage> {
        self.workspace
            .read(|workspace, _| workspace.queued(id).to_vec())
            .unwrap_or_default()
    }

    #[must_use]
    pub fn clock_now(&self, _cx: &App) -> Timestamp {
        self.workspace
            .read(|workspace, _| workspace.clock_now())
            .unwrap_or(Timestamp(0))
    }

    #[must_use]
    pub fn needs_count(&self, _cx: &App) -> usize {
        self.workspace
            .read(|workspace, _| workspace.needs_count())
            .unwrap_or(0)
    }

    #[must_use]
    pub fn busy_threads(&self, _cx: &App) -> usize {
        self.workspace
            .read(|workspace, _| workspace.busy_threads())
            .unwrap_or(0)
    }

    #[must_use]
    pub fn running_programs(&self, _cx: &App) -> usize {
        self.workspace
            .read(|workspace, _| workspace.running_programs())
            .unwrap_or(0)
    }

    #[must_use]
    pub fn thread_indicator(&self, thread: &Thread, _cx: &App) -> kg_domain::ThreadIndicator {
        self.workspace
            .read(|workspace, _| workspace.thread_indicator(thread))
            .unwrap_or(kg_domain::ThreadIndicator::Needs)
    }

    #[must_use]
    pub fn thread_indicators(&self, _cx: &App) -> HashMap<ThreadId, kg_domain::ThreadIndicator> {
        self.workspace
            .read(|workspace, _| workspace.thread_indicators())
            .unwrap_or_default()
    }
}
