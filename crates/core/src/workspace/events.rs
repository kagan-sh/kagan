use crate::bus::CoreEventSubscription;

use super::Workspace;

impl Workspace {
    #[must_use]
    pub fn subscribe_events(&self) -> CoreEventSubscription {
        self.bus.subscribe()
    }
}
