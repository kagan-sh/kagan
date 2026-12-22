use gpui::App;
use kg_core::Workspace;
use kg_domain::{EnvironmentId, ProjectId, ThreadId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ThreadKey {
    pub(crate) thread: ThreadId,
    pub(crate) project: ProjectId,
    pub(crate) environment: Option<EnvironmentId>,
}

impl ThreadKey {
    pub(crate) fn of(thread: ThreadId, cx: &App) -> Option<Self> {
        let workspace = Workspace::global(cx);
        let workspace = workspace.read(cx);
        let entity = workspace.thread(&thread)?;
        let record = entity.read(cx).record();
        Some(Self {
            thread,
            project: record.project_id.clone(),
            environment: record.environment_id.clone(),
        })
    }
}
