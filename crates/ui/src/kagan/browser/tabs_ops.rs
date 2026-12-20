use crate::web_page::{BrowserEvent, WebPage};
use gpui::{App, Context, Entity, EntityId, Focusable as _, Window};

use super::{BrowserTab, Kagan, ThreadBrowser};

impl ThreadBrowser {
    pub(super) fn open_link(
        &mut self,
        url: &url::Url,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Option<Entity<WebPage>> {
        let matched = self
            .tabs
            .tabs()
            .iter()
            .find(|tab| tab.url == url.as_str())
            .map(|tab| (tab.id, tab.page.entity_cloned()));
        let (id, existing) = if let Some(found) = matched {
            found
        } else {
            let active = self.tabs.active();
            let id = if active.url.trim().is_empty() && active.page.entity().is_none() {
                active.id
            } else {
                self.tabs.add()
            };
            (id, None)
        };
        self.tabs.select(id);
        if let Some(page) = existing {
            return Some(page);
        }
        if let Some(tab) = self.tabs.find_mut(id) {
            url.as_str().clone_into(&mut tab.url);
            tab.note = None;
            tab.passkey_blocked = false;
        }
        match self.page_for(id, url, window, cx) {
            Ok(page) => {
                if let Some(tab) = self.tabs.find_mut(id) {
                    tab.page.open(page.clone());
                }
                Some(page)
            }
            Err(error) => {
                if let Some(tab) = self.tabs.find_mut(id) {
                    tab.note = Some(error);
                }
                None
            }
        }
    }
}

impl Kagan {
    pub(super) fn apply_page_event(
        &mut self,
        page: EntityId,
        event: BrowserEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.browser.tab_mut_for_page(page) else {
            return;
        };
        let blocked = match event {
            BrowserEvent::PasskeyBlocked => true,
            BrowserEvent::Navigated => false,
        };
        if tab.passkey_blocked != blocked {
            tab.passkey_blocked = blocked;
            cx.notify();
        }
    }

    pub(in crate::kagan) fn sync_browser_address(&mut self, window: &mut Window, cx: &mut App) {
        let shown = self.shown_thread(cx);
        let session = match shown.as_ref() {
            Some(id) => self.browser.sessions.get_mut(id),
            None => Some(&mut self.browser.scratch),
        };
        let url = session.map_or_else(String::new, |session| {
            session.follow = session.follow.wrapping_add(1);
            let id = session.tabs.active_id();
            let page_url = session
                .tabs
                .find(id)
                .and_then(BrowserTab::page_entity)
                .map(|page| page.read(cx).url(cx))
                .filter(|url| !url.is_empty());
            let url = page_url.unwrap_or_else(|| {
                session
                    .tabs
                    .find(id)
                    .map_or_else(String::new, |tab| tab.url.clone())
            });
            if let Some(agent) = &mut session.agent {
                agent.url.clone_from(&url);
            }
            url
        });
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
        {
            let session = self.shown_browser_mut(cx);
            let Some(index) = session.tabs.index_of(id) else {
                return false;
            };
            let old_active = session.tabs.active_id();
            session.tabs.select_index(index);
            if old_active == id {
                return true;
            }
        }
        self.browser.menu = None;
        self.sync_browser_address(window, cx);
        self.sync_browser(cx);
        if let Some(page) = self.shown_browser(cx).displayed_page_cloned() {
            self.follow_address(page, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn new_browser_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> u32 {
        let id = self.shown_browser_mut(cx).tabs.push_new();
        self.browser.menu = None;
        self.sync_browser_address(window, cx);
        self.sync_browser(cx);
        cx.notify();
        id
    }

    pub(super) fn focus_browser_address(&mut self, window: &mut Window, cx: &mut App) {
        if !self.browser_driven(cx) {
            window.focus(&self.browser.address.focus_handle(cx), cx);
        }
    }

    pub(super) fn close_browser_tab(
        &mut self,
        id: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let was_active = {
            let session = self.shown_browser_mut(cx);
            if session.tabs.index_of(id).is_none() {
                return false;
            }
            let was_active = session.tabs.active_id() == id;
            if was_active {
                session.sync_page(false, cx);
            }
            session.tabs.close(id);
            was_active
        };
        self.browser.menu = None;
        if was_active {
            self.sync_browser_address(window, cx);
        }
        self.sync_browser(cx);
        if let Some(page) = self.shown_browser(cx).displayed_page_cloned() {
            self.follow_address(page, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn dismiss_browser_passkey(&mut self, cx: &mut Context<Self>) {
        let session = self.shown_browser_mut(cx);
        let id = session.tabs.active_id();
        if let Some(tab) = session.tabs.find_mut(id)
            && tab.passkey_blocked
        {
            tab.passkey_blocked = false;
            cx.notify();
        }
    }
}

#[cfg(test)]
impl Kagan {
    #[cfg(unix)]
    pub(crate) fn browser_tabs_for_test(&self) -> Vec<(u32, bool, String)> {
        let session = match &self.browser.active {
            Some(id) => self
                .browser
                .sessions
                .get(id)
                .unwrap_or(&self.browser.scratch),
            None => &self.browser.scratch,
        };
        let active = session.tabs.active_id();
        session
            .tabs
            .tabs()
            .iter()
            .map(|tab| (tab.id, tab.id == active, tab.label()))
            .collect()
    }

    pub(crate) fn block_browser_passkey_for_test(&mut self, cx: &mut Context<Self>) {
        let session = self.shown_browser_mut(cx);
        let id = session.tabs.active_id();
        if let Some(tab) = session.tabs.find_mut(id) {
            tab.passkey_blocked = true;
            cx.notify();
        }
    }

    pub(crate) fn browser_passkey_blocked_for_test(&self) -> bool {
        let session = match &self.browser.active {
            Some(id) => self
                .browser
                .sessions
                .get(id)
                .unwrap_or(&self.browser.scratch),
            None => &self.browser.scratch,
        };
        session.displayed_tab().passkey_blocked
    }

    pub(crate) fn focus_browser_address_for_test(&mut self, window: &mut Window, cx: &mut App) {
        self.focus_browser_address(window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kagan::browser::page::BrowserPage;

    #[gpui::test]
    fn page_events_stay_with_their_tab(cx: &mut gpui::TestAppContext) {
        let (kagan, _window, _data) = crate::tests::kagan::open(cx);
        let first_page = EntityId::from(1);
        let second_page = EntityId::from(2);
        let (first, second) = cx.update(|cx| {
            kagan.update(cx, |kagan, _| {
                let tabs = &mut kagan.browser.scratch.tabs;
                let first = tabs.active_id();
                let second = tabs.push_new();
                tabs.find_mut(first).unwrap().page = BrowserPage::Fake(first_page);
                tabs.find_mut(second).unwrap().page = BrowserPage::Fake(second_page);
                (first, second)
            })
        });
        let blocked = |cx: &mut gpui::TestAppContext| {
            cx.update(|cx| {
                let tabs = &kagan.read(cx).browser.scratch.tabs;
                (
                    tabs.find(first).unwrap().passkey_blocked,
                    tabs.find(second).unwrap().passkey_blocked,
                )
            })
        };
        cx.update(|cx| {
            kagan.update(cx, |kagan, cx| {
                kagan.apply_page_event(first_page, BrowserEvent::PasskeyBlocked, cx);
            });
        });
        assert_eq!(blocked(cx), (true, false));
        cx.update(|cx| {
            kagan.update(cx, |kagan, cx| {
                kagan.apply_page_event(second_page, BrowserEvent::PasskeyBlocked, cx);
            });
        });
        assert_eq!(blocked(cx), (true, true));
        cx.update(|cx| {
            kagan.update(cx, |kagan, cx| {
                kagan.apply_page_event(first_page, BrowserEvent::Navigated, cx);
            });
        });
        assert_eq!(blocked(cx), (false, true));
        cx.update(|cx| {
            kagan.update(cx, |kagan, cx| {
                kagan.apply_page_event(second_page, BrowserEvent::Navigated, cx);
            });
        });
        assert_eq!(blocked(cx), (false, false));
    }
}
