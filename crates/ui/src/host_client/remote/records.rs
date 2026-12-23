use std::collections::{HashMap, HashSet};

use super::{RemoteHostClient, read_lock};
use kg_domain::{
    Environment, EnvironmentId, PendingInteraction, PendingInteractionId, Project, ProjectId,
    Thread, ThreadActivity, ThreadId, ThreadIndicator, Visibility,
};

fn indicator(thread: &Thread, asked: bool) -> ThreadIndicator {
    ThreadIndicator::of(
        thread,
        ThreadActivity {
            busy: thread.status.live(),
            ended: false,
            asked,
        },
    )
}

fn asked(state: &super::RemoteState) -> HashSet<&ThreadId> {
    state
        .pending
        .iter()
        .map(|pending| &pending.thread_id)
        .collect()
}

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
        read_lock(&self.handle.inner.state)
            .pending
            .iter()
            .any(|pending| &pending.id == id && pending.is_permission())
    }

    #[must_use]
    pub fn thread_indicator(&self, thread: &Thread) -> ThreadIndicator {
        let asked = read_lock(&self.handle.inner.state)
            .pending
            .iter()
            .any(|pending| pending.thread_id == thread.id);
        indicator(thread, asked)
    }

    #[must_use]
    pub fn thread_indicators(&self) -> HashMap<ThreadId, ThreadIndicator> {
        let state = read_lock(&self.handle.inner.state);
        let asked = asked(&state);
        state
            .snapshot
            .threads
            .iter()
            .map(|thread| {
                (
                    thread.id.clone(),
                    indicator(thread, asked.contains(&thread.id)),
                )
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
        let asked = asked(&state);
        state
            .snapshot
            .threads
            .iter()
            .filter(|thread| {
                thread.archived_at.is_none()
                    && thread.visibility == Visibility::Visible
                    && indicator(thread, asked.contains(&thread.id)) == ThreadIndicator::Needs
            })
            .count()
    }

    #[must_use]
    pub fn busy_threads(&self) -> usize {
        read_lock(&self.handle.inner.state)
            .snapshot
            .threads
            .iter()
            .filter(|thread| thread.status.live())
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
}
