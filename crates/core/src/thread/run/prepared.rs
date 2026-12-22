use kg_domain::{EventKind, ThreadId};

pub(crate) struct PreparedRun {
    pub(super) thread_id: ThreadId,
    pub(super) project: kg_domain::Project,
    pub(crate) environment: crate::environment::Prepared,
    pub(super) title: String,
    pub(crate) title_locked: bool,
    pub(super) program: String,
    pub(super) link: kg_domain::Link,
    pub(super) visibility: kg_domain::Visibility,
    pub(super) parent_thread_id: Option<ThreadId>,
    pub(super) quiet: bool,
    pub(super) lifecycle_owner_thread_id: Option<ThreadId>,
    pub(super) metadata: Option<kg_domain::Metadata>,
    pub(crate) seed: Option<kg_store::Seed>,
    pub(crate) seed_notice: Option<EventKind>,
}

impl PreparedRun {
    pub(crate) fn thread_id(&self) -> &ThreadId {
        &self.thread_id
    }
}
