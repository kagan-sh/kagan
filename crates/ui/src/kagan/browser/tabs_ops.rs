use crate::web_page::{BrowserEvent, WebPage};
use gpui::{App, Context, Entity, Focusable as _, Window};

use super::{BrowserTab, Kagan};

impl Kagan {
    pub(super) fn apply_page_event(
        &mut self,
        page: &Entity<WebPage>,
        event: BrowserEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.browser.tabs.index_of_page(page) else {
            return;
        };
        let blocked = match event {
            BrowserEvent::PasskeyBlocked => true,
            BrowserEvent::Navigated => false,
        };
        let tab = &mut self.browser.tabs.tabs_mut()[index];
        if tab.passkey_blocked != blocked {
            tab.passkey_blocked = blocked;
            cx.notify();
        }
    }

    pub(super) fn sync_browser_address(&mut self, window: &mut Window, cx: &mut App) {
        let id = self.browser.tabs.active_id();
        let page_url = self
            .browser
            .tabs
            .find(id)
            .and_then(BrowserTab::page_entity)
            .map(|page| page.read(cx).url(cx))
            .filter(|url| !url.is_empty());
        let url = page_url.unwrap_or_else(|| {
            self.browser
                .tabs
                .find(id)
                .map_or_else(String::new, |tab| tab.url.clone())
        });
        self.browser.follow = self.browser.follow.wrapping_add(1);
        self.browser.address.update(cx, |address, cx| {
            address.set_value(url, window, cx);
        });
    }

    pub(super) fn select_browser_tab(
        &mut self,
        id: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(index) = self.browser.tabs.index_of(id) else {
            return false;
        };
        let old_active = self.browser.tabs.active_id();
        let old_displayed = self.browser.displayed_tab_id();
        self.browser.tabs.select_index(index);
        if let Some(agent) = &mut self.browser.agent {
            agent.tab = id;
        }
        if old_active == id && old_displayed == self.browser.displayed_tab_id() {
            return true;
        }
        self.browser.menu = None;
        self.sync_browser_address(window, cx);
        self.sync_browser(cx);
        if let Some(page) = self.browser.displayed_page_cloned() {
            self.follow_address(page, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn new_browser_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> u32 {
        let id = self.browser.tabs.push_new();
        self.browser.menu = None;
        self.sync_browser_address(window, cx);
        self.sync_browser(cx);
        cx.notify();
        id
    }

    pub(super) fn focus_browser_address(&mut self, window: &mut Window, cx: &mut App) {
        if !self.browser.driven() {
            window.focus(&self.browser.address.focus_handle(cx), cx);
        }
    }

    pub(super) fn close_browser_tab(
        &mut self,
        id: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.browser.tabs.index_of(id).is_none() {
            return false;
        }
        let was_active = self.browser.tabs.active_id() == id;
        let was_displayed = self.browser.displayed_tab_id() == id;
        if was_displayed {
            self.browser.sync_page(false, cx);
        }
        self.browser.tabs.close(id);
        let new_active = self.browser.tabs.active_id();
        let retarget = self.browser.agent.as_ref().is_some_and(|agent| {
            agent.tab == id || self.browser.tabs.index_of(agent.tab).is_none()
        });
        if retarget && let Some(agent) = &mut self.browser.agent {
            agent.tab = new_active;
        }
        self.browser.menu = None;
        if was_active || was_displayed {
            self.sync_browser_address(window, cx);
        }
        self.sync_browser(cx);
        if let Some(page) = self.browser.displayed_page_cloned() {
            self.follow_address(page, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn dismiss_browser_passkey(&mut self, cx: &mut Context<Self>) {
        let id = self.browser.displayed_tab_id();
        if let Some(tab) = self.browser.tabs.find_mut(id)
            && tab.passkey_blocked
        {
            tab.passkey_blocked = false;
            cx.notify();
        }
    }
}

#[cfg(test)]
impl Kagan {
    pub(crate) fn browser_active_tab_id_for_test(&self) -> u32 {
        self.browser.tabs.active_id()
    }

    pub(crate) fn browser_set_active_url_for_test(&mut self, url: &str) {
        let id = self.browser.tabs.active_id();
        if let Some(tab) = self.browser.tabs.find_mut(id) {
            tab.url = url.to_owned();
        }
    }

    #[cfg(unix)]
    pub(crate) fn browser_tabs_for_test(&self) -> Vec<(u32, bool, String)> {
        let active = self.browser.tabs.active_id();
        self.browser
            .tabs
            .tabs()
            .iter()
            .map(|tab| (tab.id, tab.id == active, tab.label()))
            .collect()
    }

    pub(crate) fn block_browser_passkey_for_test(&mut self, cx: &mut Context<Self>) {
        let id = self.browser.displayed_tab_id();
        if let Some(tab) = self.browser.tabs.find_mut(id) {
            tab.passkey_blocked = true;
            cx.notify();
        }
    }

    pub(crate) fn browser_passkey_blocked_for_test(&self) -> bool {
        self.browser.displayed_tab().passkey_blocked
    }

    pub(crate) fn focus_browser_address_for_test(&mut self, window: &mut Window, cx: &mut App) {
        self.focus_browser_address(window, cx);
    }
}
