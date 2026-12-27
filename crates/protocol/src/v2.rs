use kg_domain::{
    Environment, EnvironmentId, Project, ProjectId, SavedProgram, Section, SectionId, Thread,
    ThreadId, Timestamp,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

type Flag = bool;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Keepalive {
    Ping { id: u64 },
    Pong { id: u64 },
}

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
    pub remote_approvals: Flag,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compact_grid: Flag,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub workspace_deltas: Flag,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub extra_terminals: Flag,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notifications: Flag,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_interval_ms: Option<u32>,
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
        state.generation = self.generation;
    }
}
