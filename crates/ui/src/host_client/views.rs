use std::collections::HashMap;

use gpui::{App, AppContext as _, Task};
use kg_core::Approval;
use kg_domain::{
    Environment, EnvironmentId, ExtraTerminal, Forks, PendingInteraction, PendingInteractionId,
    Project, ProjectId, QueuedMessage, Sidebar, Thread, ThreadId, ThreadStatus, Timestamp,
};

use super::{HostClient, HostTransport};

impl HostClient {
    #[must_use]
    pub fn approvals(&self, _cx: &App) -> Vec<Approval> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.approvals().cloned().collect())
                .unwrap_or_default(),
            HostTransport::Remote(remote) => remote.approvals(),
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
            HostTransport::Remote(remote) => remote.extras(id),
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
            HostTransport::Remote(remote) => remote.thread_state(id),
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
            HostTransport::Remote(remote) => remote.forks(id),
        }
    }

    #[must_use]
    pub fn queued(&self, id: &ThreadId, _cx: &App) -> Vec<QueuedMessage> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.queued(id).to_vec())
                .unwrap_or_default(),
            HostTransport::Remote(remote) => remote.queued(id),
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
    pub fn thread_indicator(&self, thread: &Thread, _cx: &App) -> kg_domain::ThreadIndicator {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.thread_indicator(thread))
                .unwrap_or(kg_domain::ThreadIndicator::Needs),
            HostTransport::Remote(remote) => remote.thread_indicator(thread),
        }
    }

    #[must_use]
    pub fn thread_indicators(&self, _cx: &App) -> HashMap<ThreadId, kg_domain::ThreadIndicator> {
        match &self.transport {
            HostTransport::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.thread_indicators())
                .unwrap_or_default(),
            HostTransport::Remote(remote) => remote.thread_indicators(),
        }
    }
}
