use kg_domain::{
    EnvironmentId, InteractionOption, OpResult, PendingInteractionId, Project, ProjectId, Section,
    SectionId, ThreadId, ThreadIndicator, ThreadStatus, Timestamp, Visibility, agent_mark,
};
use serde::Serialize;
use serde_json::Value;

pub(crate) fn shown(result: OpResult) -> serde_json::Result<Value> {
    match &result {
        OpResult::Thread(thread) => serde_json::to_value(PluginThread::from(thread)),
        OpResult::Threads(threads) => {
            serde_json::to_value(threads.iter().map(PluginThread::from).collect::<Vec<_>>())
        }
        OpResult::Sidebar(sidebar) => serde_json::to_value(PluginSidebar::from(sidebar)),
        OpResult::Interactions(items) => serde_json::to_value(
            items
                .iter()
                .map(|item| PluginInteraction {
                    id: &item.id,
                    title: &item.title,
                    options: &item.options,
                })
                .collect::<Vec<_>>(),
        ),
        _ => Ok(match serde_json::to_value(result)? {
            Value::Object(fields) => fields.into_values().next().unwrap_or(Value::Null),
            _ => Value::Null,
        }),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PluginInteraction<'a> {
    id: &'a PendingInteractionId,
    title: &'a str,
    options: &'a [InteractionOption],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PluginThread<'a> {
    id: &'a ThreadId,
    project_id: &'a ProjectId,
    environment_id: &'a Option<EnvironmentId>,
    title: &'a str,
    agent: Option<&'static str>,
    agent_mark: Option<&'static str>,
    status: ThreadStatus,
    visibility: Visibility,
    parent_thread_id: &'a Option<ThreadId>,
    lifecycle_owner_thread_id: &'a Option<ThreadId>,
    section_id: &'a Option<SectionId>,
    pinned: bool,
    last_read_at: Option<Timestamp>,
    latest_attention_at: Timestamp,
    archived_at: Option<Timestamp>,
    created_at: Timestamp,
    updated_at: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    indicator: Option<ThreadIndicator>,
    #[serde(skip_serializing_if = "Option::is_none")]
    indicator_label: Option<&'static str>,
}

impl<'a> PluginThread<'a> {
    fn of(thread: &'a kg_domain::Thread, indicator: Option<ThreadIndicator>) -> Self {
        // No `..`: a field added to the record must be shown or hidden here on purpose.
        let kg_domain::Thread {
            id,
            project_id,
            environment_id,
            title,
            title_locked: _,
            provider,
            link: _,
            status,
            visibility,
            parent_thread_id,
            quiet: _,
            notify: _,
            lifecycle_owner_thread_id,
            section_id,
            pinned,
            last_read_at,
            latest_attention_at,
            mark: _,
            archived_at,
            created_at,
            updated_at,
        } = thread;
        // Only an entry of kagan's own list, never the line: it can carry flags and keys.
        let mark = agent_mark(provider);
        Self {
            id,
            project_id,
            environment_id,
            title,
            agent: mark.map(|(name, _)| name),
            agent_mark: mark.map(|(_, path)| path),
            status: *status,
            visibility: *visibility,
            parent_thread_id,
            lifecycle_owner_thread_id,
            section_id,
            pinned: *pinned,
            last_read_at: *last_read_at,
            latest_attention_at: *latest_attention_at,
            archived_at: *archived_at,
            created_at: *created_at,
            updated_at: *updated_at,
            indicator,
            indicator_label: indicator.map(ThreadIndicator::label),
        }
    }
}

impl<'a> From<&'a kg_domain::Thread> for PluginThread<'a> {
    fn from(thread: &'a kg_domain::Thread) -> Self {
        Self::of(thread, None)
    }
}

#[derive(Serialize)]
pub(super) struct PluginSidebar<'a> {
    projects: &'a [Project],
    sections: &'a [Section],
    threads: Vec<PluginThread<'a>>,
}

impl<'a> PluginSidebar<'a> {
    pub(super) fn new(
        sidebar: &'a kg_domain::Sidebar,
        indicator: impl Fn(&kg_domain::Thread) -> ThreadIndicator,
    ) -> Self {
        let kg_domain::Sidebar {
            projects,
            sections,
            threads,
        } = sidebar;
        Self {
            projects,
            sections,
            threads: threads
                .iter()
                .map(|thread| PluginThread::of(thread, Some(indicator(thread))))
                .collect(),
        }
    }
}

impl<'a> From<&'a kg_domain::Sidebar> for PluginSidebar<'a> {
    fn from(sidebar: &'a kg_domain::Sidebar) -> Self {
        Self::new(sidebar, |thread| {
            ThreadIndicator::of(thread, kg_domain::ThreadActivity::default())
        })
    }
}

#[cfg(test)]
mod view_test;
