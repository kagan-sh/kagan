use crate::bus::{CoreEventSubscription, PreferenceSubscription};

use super::Workspace;

impl Workspace {
    #[must_use]
    pub fn subscribe_events(&self) -> CoreEventSubscription {
        self.bus.subscribe()
    }

    #[must_use]
    pub fn subscribe_preferences(&self) -> PreferenceSubscription {
        self.preferences.subscribe()
    }
}
