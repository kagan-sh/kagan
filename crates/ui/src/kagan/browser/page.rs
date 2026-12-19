use gpui::{Entity, EntityId};

use crate::web_page::WebPage;

#[derive(Default)]
pub(in crate::kagan) enum BrowserPage {
    #[default]
    Closed,
    Open(Entity<WebPage>),
    #[cfg(test)]
    Fake(EntityId),
}

impl BrowserPage {
    pub(super) fn entity(&self) -> Option<&Entity<WebPage>> {
        match self {
            Self::Closed => None,
            Self::Open(page) => Some(page),
            #[cfg(test)]
            Self::Fake(_) => None,
        }
    }

    pub(super) fn entity_cloned(&self) -> Option<Entity<WebPage>> {
        self.entity().cloned()
    }

    pub(super) fn id(&self) -> Option<EntityId> {
        match self {
            Self::Closed => None,
            Self::Open(page) => Some(page.entity_id()),
            #[cfg(test)]
            Self::Fake(id) => Some(*id),
        }
    }

    pub(super) fn open(&mut self, page: Entity<WebPage>) {
        *self = Self::Open(page);
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn take(&mut self) -> Option<Entity<WebPage>> {
        match std::mem::replace(self, Self::Closed) {
            Self::Open(page) => Some(page),
            Self::Closed => None,
            #[cfg(test)]
            Self::Fake(_) => None,
        }
    }

    pub(super) fn restore(&mut self, previous: Option<Entity<WebPage>>) {
        *self = match previous {
            Some(page) => Self::Open(page),
            None => Self::Closed,
        };
    }
}
