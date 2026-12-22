use super::{Workspace, WorkspaceEvent};
use crate::bus::{CoreEvent, CoreEventSubscription};

impl Workspace {
    #[must_use]
    pub fn subscribe_events(&self) -> CoreEventSubscription {
        self.bus.subscribe()
    }

    pub(crate) fn mirror(&self, event: &WorkspaceEvent) {
        if !self.bus.has_subscribers() {
            return;
        }
        match event {
            WorkspaceEvent::Changed => {
                let generation = self.snapshot_generation;
                let _ = self.bus.publish(CoreEvent::WorkspaceChanged { generation });
            }
            WorkspaceEvent::Event { event, project_id } => {
                let _ = self.bus.publish(CoreEvent::ThreadEvent {
                    project_id: project_id.clone(),
                    event: event.clone(),
                });
            }
            WorkspaceEvent::Screen(thread_id, extra) => {
                let _ = self.bus.publish(CoreEvent::ScreenDirty {
                    thread_id: thread_id.clone(),
                    extra: *extra,
                });
            }
            _ => {}
        }
    }
}
