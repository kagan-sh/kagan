use gpui::Entity;

use crate::web_page::WebPage;

#[derive(Default)]
pub(in crate::kagan) enum BrowserPage {
    #[default]
    Closed,
    Open(Entity<WebPage>),
}

impl BrowserPage {
    pub(super) fn entity(&self) -> Option<&Entity<WebPage>> {
        match self {
            Self::Closed => None,
            Self::Open(page) => Some(page),
        }
    }

    pub(super) fn entity_cloned(&self) -> Option<Entity<WebPage>> {
        self.entity().cloned()
    }

    pub(super) fn is_closed(&self) -> bool {
        matches!(self, Self::Closed)
    }

    pub(super) fn is_open(&self, page: &Entity<WebPage>) -> bool {
        matches!(self, Self::Open(open) if open == page)
    }

    pub(super) fn open(&mut self, page: Entity<WebPage>) {
        *self = Self::Open(page);
    }

    pub(super) fn close(&mut self) {
        *self = Self::Closed;
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn take(&mut self) -> Option<Entity<WebPage>> {
        match std::mem::replace(self, Self::Closed) {
            Self::Open(page) => Some(page),
            Self::Closed => None,
        }
    }

    pub(super) fn restore(&mut self, previous: Option<Entity<WebPage>>) {
        *self = match previous {
            Some(page) => Self::Open(page),
            None => Self::Closed,
        };
    }
}
