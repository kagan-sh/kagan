use std::collections::BTreeMap;

use kg_domain::{
    Environment, EnvironmentId, Project, ProjectId, QueuedMessage, SavedProgram, Section,
    SectionId, Thread, ThreadId, ThreadRuntime, Timestamp,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationEvent {
    pub thread_id: ThreadId,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PreferenceDelta {
    pub key: String,
    pub value: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compact_grid: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub workspace_deltas: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceState {
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub environments: Vec<Environment>,
    #[serde(default)]
    pub threads: Vec<Thread>,
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub saved_programs: Vec<SavedProgram>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub thread_runtimes: BTreeMap<ThreadId, ThreadRuntime>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub queued: BTreeMap<ThreadId, Vec<QueuedMessage>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDelta {
    #[serde(default)]
    pub generation: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upserted_projects: Vec<Project>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_projects: Vec<ProjectId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upserted_environments: Vec<Environment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_environments: Vec<EnvironmentId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upserted_threads: Vec<Thread>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_threads: Vec<ThreadId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upserted_sections: Vec<Section>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_sections: Vec<SectionId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upserted_saved_programs: Vec<SavedProgram>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_saved_programs: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub upserted_thread_runtimes: BTreeMap<ThreadId, ThreadRuntime>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_thread_runtimes: Vec<ThreadId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub upserted_queued: BTreeMap<ThreadId, Vec<QueuedMessage>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed_queued: Vec<ThreadId>,
}

fn upsert<T, K: PartialEq>(items: &mut Vec<T>, incoming: Vec<T>, key: impl Fn(&T) -> K) {
    for item in incoming {
        let item_key = key(&item);
        match items.iter_mut().find(|existing| key(existing) == item_key) {
            Some(existing) => *existing = item,
            None => items.push(item),
        }
    }
}

impl WorkspaceDelta {
    pub fn apply_delta(&self, state: &mut WorkspaceState) {
        if self.generation < state.generation {
            return;
        }
        state
            .projects
            .retain(|item| !self.removed_projects.contains(&item.id));
        state
            .environments
            .retain(|item| !self.removed_environments.contains(&item.id));
        state
            .threads
            .retain(|item| !self.removed_threads.contains(&item.id));
        state
            .sections
            .retain(|item| !self.removed_sections.contains(&item.id));
        state
            .saved_programs
            .retain(|item| !self.removed_saved_programs.contains(&item.name));
        upsert(
            &mut state.projects,
            self.upserted_projects.clone(),
            |item| item.id.clone(),
        );
        upsert(
            &mut state.environments,
            self.upserted_environments.clone(),
            |item| item.id.clone(),
        );
        upsert(&mut state.threads, self.upserted_threads.clone(), |item| {
            item.id.clone()
        });
        upsert(
            &mut state.sections,
            self.upserted_sections.clone(),
            |item| item.id.clone(),
        );
        upsert(
            &mut state.saved_programs,
            self.upserted_saved_programs.clone(),
            |item| item.name.clone(),
        );
        state
            .thread_runtimes
            .retain(|id, _| !self.removed_thread_runtimes.contains(id));
        for (id, runtime) in &self.upserted_thread_runtimes {
            state.thread_runtimes.insert(id.clone(), runtime.clone());
        }
        state
            .queued
            .retain(|id, _| !self.removed_queued.contains(id));
        for (id, rows) in &self.upserted_queued {
            state.queued.insert(id.clone(), rows.clone());
        }
        state.generation = self.generation;
    }
}
