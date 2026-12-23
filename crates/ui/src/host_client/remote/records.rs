use super::{RemoteHostClient, read_lock};
use kg_domain::{
    Environment, EnvironmentId, Project, ProjectId, Thread, ThreadActivity, ThreadId,
    ThreadIndicator,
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
    pub fn thread_indicator(&self, thread: &Thread) -> ThreadIndicator {
        let asked = read_lock(&self.handle.inner.state)
            .pending
            .iter()
            .any(|pending| pending.thread_id == thread.id);
        ThreadIndicator::of(
            thread,
            ThreadActivity {
                busy: false,
                ended: false,
                asked,
            },
        )
    }
}
