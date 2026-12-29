use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{App, AppContext as _, Task};
use kg_core::Approval;
use kg_domain::{
    Environment, EnvironmentId, ExtraTerminal, Forks, PendingInteraction, PendingInteractionId,
    Project, ProjectId, QueuedMessage, Sidebar, Thread, ThreadId, ThreadStatus, Timestamp,
};

use super::{HostClient, HostLink};

impl HostClient {
    #[must_use]
    pub fn approvals(&self, _cx: &App) -> Vec<Approval> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.approvals().cloned().collect())
                .unwrap_or_default(),
            HostLink::Remote(remote) => remote
                .client
                .snapshot()
                .pending()
                .into_iter()
                .filter(|item| item.thread_id.0.is_empty())
                .map(|item| Approval {
                    id: item.id,
                    title: item.title,
                    detail: item.detail,
                    options: item.options,
                })
                .collect(),
        }
    }

    #[must_use]
    pub fn needs_a_person(&self, id: &PendingInteractionId, _cx: &App) -> bool {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.needs_a_person(id))
                .unwrap_or(false),
            HostLink::Remote(remote) => remote
                .client
                .snapshot()
                .pending()
                .iter()
                .any(|item| &item.id == id),
        }
    }

    #[must_use]
    pub fn thread(&self, id: &ThreadId, _cx: &App) -> Option<Thread> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.thread(id).map(|thread| thread.record().clone()))
                .ok()
                .flatten(),
            HostLink::Remote(remote) => remote.client.snapshot().thread(id).cloned(),
        }
    }

    #[must_use]
    pub fn thread_records(&self, _cx: &App) -> Vec<Thread> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.thread_records())
                .unwrap_or_default(),
            HostLink::Remote(remote) => remote.client.snapshot().threads.clone(),
        }
    }

    pub(crate) fn active_pending_interactions(
        &self,
        cx: &mut App,
    ) -> Task<Option<Vec<PendingInteraction>>> {
        match &self.link {
            HostLink::InProcess(workspace) => {
                let pending =
                    match workspace.read(|workspace, _| workspace.active_pending_interactions()) {
                        Ok(pending) => pending,
                        Err(error) => panic!("workspace closed: {error}"),
                    };
                cx.background_spawn(pending)
            }
            HostLink::Remote(remote) => {
                Task::ready(Some(remote.client.snapshot().pending_interactions.clone()))
            }
        }
    }

    #[must_use]
    pub fn extras(&self, id: &ThreadId, _cx: &App) -> Option<Vec<ExtraTerminal>> {
        match &self.link {
            HostLink::InProcess(workspace) => {
                workspace.read(|workspace, _| workspace.extras(id)).ok()
            }
            HostLink::Remote(remote) => Some(
                remote
                    .client
                    .snapshot()
                    .thread_runtimes
                    .get(id)
                    .map_or_default(|runtime| {
                        runtime
                            .extras
                            .iter()
                            .map(|number| ExtraTerminal {
                                number: *number,
                                title: None,
                            })
                            .collect()
                    }),
            ),
        }
    }

    #[must_use]
    pub fn project(&self, id: &ProjectId, _cx: &App) -> Option<Project> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| {
                    workspace
                        .project(id)
                        .map(|project| project.record().clone())
                })
                .ok()
                .flatten(),
            HostLink::Remote(remote) => remote
                .client
                .snapshot()
                .projects
                .iter()
                .find(|project| &project.id == id)
                .cloned(),
        }
    }

    #[must_use]
    pub fn environment(&self, id: &EnvironmentId, _cx: &App) -> Option<Environment> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| {
                    workspace
                        .environment(id)
                        .map(|environment| environment.record().clone())
                })
                .ok()
                .flatten(),
            HostLink::Remote(remote) => remote
                .client
                .snapshot()
                .environments
                .iter()
                .find(|environment| &environment.id == id)
                .cloned(),
        }
    }

    #[must_use]
    pub fn sidebar(&self, _cx: &App) -> Sidebar {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.sidebar())
                .unwrap_or_else(|_| Sidebar::new(Vec::new(), Vec::new(), Vec::new())),
            HostLink::Remote(remote) => remote.client.snapshot().sidebar(),
        }
    }

    #[must_use]
    pub fn thread_state(&self, id: &ThreadId, _cx: &App) -> Option<(ThreadStatus, bool)> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| {
                    workspace
                        .thread(id)
                        .map(|thread| (thread.record().status, thread.busy()))
                })
                .ok()
                .flatten(),
            HostLink::Remote(remote) => {
                let snapshot = remote.client.snapshot();
                snapshot.thread(id).map(|thread| {
                    let busy = snapshot
                        .thread_runtimes
                        .get(id)
                        .is_some_and(|runtime| runtime.busy);
                    (thread.status, busy)
                })
            }
        }
    }

    #[must_use]
    pub fn forks(&self, id: &ThreadId, _cx: &App) -> Forks {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| {
                    workspace
                        .thread(id)
                        .map_or(Forks::None, |thread| thread.forks().clone())
                })
                .unwrap_or(Forks::None),
            HostLink::Remote(_) => Forks::None,
        }
    }

    #[must_use]
    pub fn queued(&self, id: &ThreadId, _cx: &App) -> Vec<QueuedMessage> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.queued(id).to_vec())
                .unwrap_or_default(),
            HostLink::Remote(remote) => remote
                .client
                .snapshot()
                .queued
                .get(id)
                .cloned()
                .unwrap_or_default(),
        }
    }

    #[must_use]
    pub fn clock_now(&self, _cx: &App) -> Timestamp {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.clock_now())
                .unwrap_or(Timestamp(0)),
            HostLink::Remote(_) => {
                let millis = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .ok()
                    .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
                    .unwrap_or(0);
                Timestamp(millis)
            }
        }
    }

    #[must_use]
    pub fn needs_count(&self, _cx: &App) -> usize {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.needs_count())
                .unwrap_or(0),
            HostLink::Remote(remote) => remote.client.snapshot().needs_count(),
        }
    }

    #[must_use]
    pub fn busy_threads(&self, _cx: &App) -> usize {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.busy_threads())
                .unwrap_or(0),
            HostLink::Remote(remote) => remote.client.snapshot().busy_threads(),
        }
    }

    #[must_use]
    pub fn running_programs(&self, _cx: &App) -> usize {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.running_programs())
                .unwrap_or(0),
            HostLink::Remote(remote) => remote
                .client
                .snapshot()
                .threads
                .iter()
                .filter(|thread| thread.status.running())
                .count(),
        }
    }

    #[must_use]
    pub fn thread_indicator(&self, thread: &Thread, _cx: &App) -> kg_domain::ThreadIndicator {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.thread_indicator(thread))
                .unwrap_or(kg_domain::ThreadIndicator::Needs),
            HostLink::Remote(remote) => remote.client.snapshot().thread_indicator(thread),
        }
    }

    #[must_use]
    pub fn thread_indicators(&self, _cx: &App) -> HashMap<ThreadId, kg_domain::ThreadIndicator> {
        match &self.link {
            HostLink::InProcess(workspace) => workspace
                .read(|workspace, _| workspace.thread_indicators())
                .unwrap_or_default(),
            HostLink::Remote(remote) => remote.client.snapshot().thread_indicators(),
        }
    }
}
