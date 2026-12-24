use gpui::App;
use kg_domain::{EnvironmentId, ProjectId, ThreadId};

use crate::HostClient;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ThreadKey {
    pub(crate) thread: ThreadId,
    pub(crate) project: ProjectId,
    pub(crate) environment: Option<EnvironmentId>,
}

impl ThreadKey {
    pub(crate) fn of(thread: ThreadId, cx: &App) -> Option<Self> {
        let record = HostClient::global(cx).thread(&thread, cx)?;
        Some(Self {
            thread,
            project: record.project_id,
            environment: record.environment_id,
        })
    }
}
