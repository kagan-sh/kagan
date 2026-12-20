#[cfg(target_os = "linux")]
use gpui::Task;
use gpui::{Entity, EntityId};

use super::page::BrowserPage;
use crate::web_page::WebPage;

pub(in crate::kagan) struct BrowserTab {
    pub(super) id: u32,
    pub(super) page: BrowserPage,
    pub(super) url: String,
    pub(super) note: Option<String>,
    pub(super) passkey_blocked: bool,
    #[cfg(target_os = "linux")]
    pub(super) asks: Option<Task<()>>,
}

impl BrowserTab {
    fn new(id: u32) -> Self {
        Self {
            id,
            page: BrowserPage::Closed,
            url: String::new(),
            note: None,
            passkey_blocked: false,
            #[cfg(target_os = "linux")]
            asks: None,
        }
    }

    pub(super) fn label(&self) -> String {
        if self.url.is_empty() {
            return "New tab".into();
        }
        url::Url::parse(&self.url).map_or_else(
            |_| self.url.clone(),
            |parsed| {
                let Some(host) = parsed.host_str() else {
                    return self.url.clone();
                };
                match parsed.port() {
                    Some(port) => format!("{host}:{port}"),
                    None => host.to_owned(),
                }
            },
        )
    }

    pub(super) fn page_entity(&self) -> Option<&Entity<WebPage>> {
        self.page.entity()
    }

    pub(super) fn page_cloned(&self) -> Option<Entity<WebPage>> {
        self.page.entity_cloned()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::kagan) enum LinkTab {
    Matched(u32),
    Reused(u32),
    Created(u32),
}

pub(in crate::kagan) struct BrowserTabs {
    tabs: Vec<BrowserTab>,
    active: usize,
    next_id: u32,
}

impl Default for BrowserTabs {
    fn default() -> Self {
        Self::new()
    }
}

impl BrowserTabs {
    pub(super) const MAX_TABS: usize = 16;

    fn new() -> Self {
        Self {
            tabs: vec![BrowserTab::new(1)],
            active: 0,
            next_id: 2,
        }
    }

    pub(super) fn tabs(&self) -> &[BrowserTab] {
        &self.tabs
    }

    pub(super) fn tabs_mut(&mut self) -> &mut [BrowserTab] {
        &mut self.tabs
    }

    pub(super) fn active(&self) -> &BrowserTab {
        &self.tabs[self.active]
    }

    pub(super) fn active_mut(&mut self) -> &mut BrowserTab {
        &mut self.tabs[self.active]
    }

    pub(super) fn active_id(&self) -> u32 {
        self.tabs[self.active].id
    }

    pub(super) fn active_page_cloned(&self) -> Option<Entity<WebPage>> {
        self.active().page.entity_cloned()
    }

    pub(super) fn find(&self, id: u32) -> Option<&BrowserTab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub(super) fn find_mut(&mut self, id: u32) -> Option<&mut BrowserTab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub(super) fn index_of(&self, id: u32) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    pub(super) fn index_of_page(&self, page: &Entity<WebPage>) -> Option<usize> {
        self.index_of_page_id(page.entity_id())
    }

    pub(super) fn index_of_page_id(&self, id: EntityId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.page.id() == Some(id))
    }

    pub(super) fn tab_id_for_page(&self, page: &Entity<WebPage>) -> Option<u32> {
        self.index_of_page(page).map(|index| self.tabs[index].id)
    }

    pub(super) fn select(&mut self, id: u32) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        self.active = index;
        true
    }

    pub(super) fn select_index(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() {
            return false;
        }
        self.active = index;
        true
    }

    pub(super) fn push_new(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.tabs.push(BrowserTab::new(id));
        self.active = self.tabs.len() - 1;
        id
    }

    pub(super) fn for_link(&mut self, url: &str) -> LinkTab {
        if let Some(id) = self
            .tabs
            .iter()
            .find(|tab| tab.url == url)
            .map(|tab| tab.id)
        {
            self.select(id);
            return LinkTab::Matched(id);
        }
        let active = self.active();
        if active.url.trim().is_empty() && active.page.entity().is_none() {
            return LinkTab::Reused(active.id);
        }
        if self.tabs.len() >= Self::MAX_TABS {
            return LinkTab::Reused(self.active_id());
        }
        LinkTab::Created(self.push_new())
    }

    pub(super) fn close(&mut self, id: u32) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        let was_active = index == self.active;
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.push_new();
            return true;
        }
        if was_active {
            self.active = index.min(self.tabs.len() - 1);
        } else if index < self.active {
            self.active -= 1;
        }
        true
    }

    pub(super) fn reset(&mut self) {
        self.tabs.clear();
        self.active = 0;
        self.push_new();
    }

    pub(super) fn pages(&self) -> Vec<Entity<WebPage>> {
        self.tabs
            .iter()
            .filter_map(|tab| tab.page.entity_cloned())
            .collect()
    }

    pub(super) fn first_page(&self) -> Option<Entity<WebPage>> {
        self.tabs.iter().find_map(|tab| tab.page.entity_cloned())
    }
}
