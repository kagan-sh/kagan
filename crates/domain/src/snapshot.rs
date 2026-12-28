use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::{
    Environment, PendingInteraction, PendingInteractionId, Project, QueuedMessage, SavedProgram,
    Section, Sidebar, Thread, ThreadActivity, ThreadId, ThreadIndicator, ThreadRuntime, Visibility,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostProjection {
    pub generation: u64,
    pub projects: Vec<Project>,
    pub environments: Vec<Environment>,
    pub threads: Vec<Thread>,
    pub sections: Vec<Section>,
    pub saved_programs: Vec<SavedProgram>,
    pub thread_runtimes: BTreeMap<ThreadId, ThreadRuntime>,
    pub queued: BTreeMap<ThreadId, Vec<QueuedMessage>>,
    pub pending_interactions: Vec<PendingInteraction>,
    pub standalone_approvals: Vec<PendingInteraction>,
    pub pending: Vec<PendingInteraction>,
}

impl HostProjection {
    #[must_use]
    pub fn pending(&self) -> Vec<PendingInteraction> {
        if !self.pending.is_empty() {
            return self.pending.clone();
        }
        let mut pending = self.pending_interactions.clone();
        pending.extend(self.standalone_approvals.iter().cloned());
        pending
    }

    #[must_use]
    pub fn sidebar(&self) -> Sidebar {
        Sidebar::new(
            self.projects.clone(),
            self.sections.clone(),
            self.threads.clone(),
        )
    }

    #[must_use]
    pub fn thread(&self, id: &ThreadId) -> Option<&Thread> {
        self.threads.iter().find(|thread| &thread.id == id)
    }

    #[must_use]
    pub fn asked_threads(&self) -> BTreeSet<&ThreadId> {
        self.pending_iter()
            .filter(|interaction| !interaction.thread_id.0.is_empty())
            .map(|interaction| &interaction.thread_id)
            .collect()
    }

    fn pending_iter(&self) -> impl Iterator<Item = &PendingInteraction> {
        self.pending
            .iter()
            .chain(self.pending_interactions.iter())
            .chain(self.standalone_approvals.iter())
    }

    #[must_use]
    pub fn thread_indicator(&self, thread: &Thread) -> ThreadIndicator {
        let asked = !thread.id.0.is_empty()
            && self
                .pending_iter()
                .any(|interaction| interaction.thread_id == thread.id);
        self.thread_indicator_with(thread, asked)
    }

    #[must_use]
    pub fn thread_indicator_with(&self, thread: &Thread, asked: bool) -> ThreadIndicator {
        let runtime = self.thread_runtimes.get(&thread.id);
        if !asked && runtime.is_some_and(|runtime| runtime.resting) {
            return ThreadIndicator::Idle;
        }
        ThreadIndicator::of(
            thread,
            ThreadActivity {
                busy: runtime.is_some_and(|runtime| runtime.busy),
                ended: runtime.is_some_and(|runtime| runtime.ended),
                asked,
            },
        )
    }

    #[must_use]
    pub fn thread_indicators(&self) -> HashMap<ThreadId, ThreadIndicator> {
        self.threads
            .iter()
            .map(|thread| (thread.id.clone(), self.thread_indicator(thread)))
            .collect()
    }

    #[must_use]
    pub fn visible_needs(&self) -> Vec<ThreadId> {
        self.threads
            .iter()
            .filter(|thread| {
                thread.archived_at.is_none()
                    && thread.visibility == Visibility::Visible
                    && self.thread_indicator(thread) == ThreadIndicator::Needs
            })
            .map(|thread| thread.id.clone())
            .collect()
    }

    #[must_use]
    pub fn needs_count(&self) -> usize {
        self.visible_needs().len()
    }

    #[must_use]
    pub fn busy_threads(&self) -> usize {
        self.threads
            .iter()
            .filter(|thread| {
                self.thread_runtimes
                    .get(&thread.id)
                    .is_some_and(|runtime| runtime.busy)
            })
            .count()
    }

    #[must_use]
    pub fn interaction_title(
        &self,
        thread_id: Option<&ThreadId>,
        id: &PendingInteractionId,
    ) -> Option<&str> {
        self.pending_iter().find_map(|interaction| {
            if &interaction.id != id {
                return None;
            }
            match thread_id {
                Some(thread_id)
                    if !interaction.thread_id.0.is_empty()
                        && &interaction.thread_id == thread_id =>
                {
                    Some(interaction.title.as_str())
                }
                None if interaction.thread_id.0.is_empty() => Some(interaction.title.as_str()),
                _ => None,
            }
        })
    }
}
