use std::collections::HashMap;

use super::state::{forks_from_count, indicator, runtime_extras, visible_needs};
use super::types::{RemoteHostClient, read_lock};
use kg_domain::{
    Environment, EnvironmentId, ExtraTerminal, Forks, PendingInteraction, PendingInteractionId,
    Project, ProjectId, QueuedMessage, Thread, ThreadId, ThreadIndicator, ThreadRuntime,
    ThreadStatus,
};

impl RemoteHostClient {
    #[must_use]
    pub fn thread(&self, id: &ThreadId) -> Option<Thread> {
        read_lock(&self.handle.inner.state)
            .snapshot
            .threads
            .iter()
            .find(|thread| &thread.id == id)
            .cloned()
    }

    #[must_use]
    pub fn project(&self, id: &ProjectId) -> Option<Project> {
        read_lock(&self.handle.inner.state)
            .snapshot
            .projects
            .iter()
            .find(|project| &project.id == id)
            .cloned()
    }

    #[must_use]
    pub fn environment(&self, id: &EnvironmentId) -> Option<Environment> {
        read_lock(&self.handle.inner.state)
            .snapshot
            .environments
            .iter()
            .find(|environment| &environment.id == id)
            .cloned()
    }

    #[must_use]
    pub fn needs_a_person(&self, id: &PendingInteractionId) -> bool {
        let state = read_lock(&self.handle.inner.state);
        state
            .pending
            .iter()
            .any(|pending| &pending.id == id && pending.is_permission())
            || state.approvals.iter().any(|approval| &approval.id == id)
    }

    #[must_use]
    pub fn thread_indicator(&self, thread: &Thread) -> ThreadIndicator {
        let state = read_lock(&self.handle.inner.state);
        let asked = state
            .pending
            .iter()
            .any(|pending| pending.thread_id == thread.id);
        indicator(&state, thread, asked)
    }

    #[must_use]
    pub fn thread_indicators(&self) -> HashMap<ThreadId, ThreadIndicator> {
        let state = read_lock(&self.handle.inner.state);
        state
            .snapshot
            .threads
            .iter()
            .map(|thread| {
                let asked = state
                    .pending
                    .iter()
                    .any(|pending| pending.thread_id == thread.id);
                (thread.id.clone(), indicator(&state, thread, asked))
            })
            .collect()
    }

    #[must_use]
    pub fn pending_interactions(&self) -> Vec<PendingInteraction> {
        read_lock(&self.handle.inner.state).pending.clone()
    }

    #[must_use]
    pub fn needs_count(&self) -> usize {
        let state = read_lock(&self.handle.inner.state);
        state
            .snapshot
            .threads
            .iter()
            .filter(|thread| {
                let asked = state
                    .pending
                    .iter()
                    .any(|pending| pending.thread_id == thread.id);
                visible_needs(&state, thread, asked)
            })
            .count()
    }

    #[must_use]
    pub fn busy_threads(&self) -> usize {
        let state = read_lock(&self.handle.inner.state);
        state
            .snapshot
            .threads
            .iter()
            .filter(|thread| {
                state
                    .runtimes
                    .get(&thread.id)
                    .map_or(thread.status.live(), |runtime| runtime.busy)
            })
            .count()
    }

    #[must_use]
    pub fn running_programs(&self) -> usize {
        read_lock(&self.handle.inner.state)
            .snapshot
            .threads
            .iter()
            .filter(|thread| thread.status.running())
            .count()
    }

    #[must_use]
    pub fn thread_state(&self, id: &ThreadId) -> Option<(ThreadStatus, bool)> {
        let state = read_lock(&self.handle.inner.state);
        let thread = state
            .snapshot
            .threads
            .iter()
            .find(|thread| &thread.id == id)?;
        let busy = state
            .runtimes
            .get(id)
            .map_or(thread.status.live(), |runtime| runtime.busy);
        Some((thread.status, busy))
    }

    #[must_use]
    pub fn runtime(&self, id: &ThreadId) -> Option<ThreadRuntime> {
        read_lock(&self.handle.inner.state)
            .runtimes
            .get(id)
            .cloned()
    }

    #[must_use]
    pub fn forks(&self, id: &ThreadId) -> Forks {
        let state = read_lock(&self.handle.inner.state);
        forks_from_count(state.runtimes.get(id).map_or(0, |runtime| runtime.forks))
    }

    #[must_use]
    pub fn queued(&self, id: &ThreadId) -> Vec<QueuedMessage> {
        read_lock(&self.handle.inner.state)
            .queued
            .get(id)
            .cloned()
            .unwrap_or_default()
    }

    #[must_use]
    pub fn extras(&self, id: &ThreadId) -> Option<Vec<ExtraTerminal>> {
        read_lock(&self.handle.inner.state)
            .runtimes
            .get(id)
            .map(runtime_extras)
    }

    #[must_use]
    pub fn recovery(&self, id: &ThreadId) -> bool {
        read_lock(&self.handle.inner.state)
            .runtimes
            .get(id)
            .is_some_and(|runtime| runtime.recovery.is_some())
    }

    #[must_use]
    pub fn resting(&self, id: &ThreadId) -> bool {
        read_lock(&self.handle.inner.state)
            .runtimes
            .get(id)
            .is_some_and(|runtime| runtime.resting)
    }

    #[must_use]
    pub fn end_line(&self, id: &ThreadId) -> Option<String> {
        read_lock(&self.handle.inner.state)
            .runtimes
            .get(id)
            .and_then(|runtime| runtime.end_line.clone())
    }

    #[must_use]
    pub fn stopped_line(&self, id: &ThreadId) -> Option<String> {
        read_lock(&self.handle.inner.state)
            .runtimes
            .get(id)
            .and_then(|runtime| runtime.stopped_line.clone())
    }
}
