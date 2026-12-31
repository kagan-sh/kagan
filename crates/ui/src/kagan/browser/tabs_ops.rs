use crate::web_page::{BrowserEvent, WebPage};
use gpui::{App, AppContext as _, Context, Entity, EntityId, Focusable as _, Window};

use super::tab::LinkTab;
use super::{BrowserTab, Kagan};
use crate::kagan::browser::state::ThreadBrowser;

impl ThreadBrowser {
    pub(super) fn open_link(
        &mut self,
        url: &url::Url,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Option<Entity<WebPage>> {
        let previous = self.tabs.active_id();
        let (id, created) = match self.tabs.for_link(url.as_str()) {
            LinkTab::Matched(id) => {
                if let Some(page) = self.tabs.find(id).and_then(BrowserTab::page_cloned) {
                    return Some(page);
                }
                (id, false)
            }
            LinkTab::Reused(id) => (id, false),
            LinkTab::Created(id) => (id, true),
        };
        if let Ok(page) = self.page_for(id, url, window, cx) {
            if let Some(tab) = self.tabs.find_mut(id) {
                tab.page.open(page.clone());
                url.as_str().clone_into(&mut tab.url);
                tab.note = None;
                tab.passkey_blocked = false;
            }
            Some(page)
        } else {
            if created {
                self.tabs.close(id);
            }
            self.tabs.select(previous);
            None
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
        let blocked = match event {
            BrowserEvent::PasskeyBlocked => true,
            BrowserEvent::Navigated => false,
        };
        let Some(tab) = self.browser.tab_mut_for_page(page) else {
            return;
        };
        if tab.passkey_blocked != blocked {
            tab.passkey_blocked = blocked;
            cx.notify();
        }
        if matches!(event, BrowserEvent::Navigated) {
            self.sync_page_url(page, cx);
        }
    }

    pub(super) fn sync_page_url(&mut self, page_id: EntityId, cx: &mut Context<Self>) {
        let Some((key, page)) = self.browser.find_page(page_id) else {
            return;
        };
        let url = page.read(cx).url(cx);
        if url.is_empty() {
            return;
        }
        let Some(session) = self.browser.session_mut_for(&key) else {
            return;
        };
        let active = session.tabs.active_id();
        let Some(tab_id) = session.tabs.tab_id_for_page(&page) else {
            return;
        };
        let previous = session
            .tabs
            .find(tab_id)
            .map_or_default(|tab| tab.url.clone());
        let mut changed = false;
        if let Some(tab) = session.tabs.find_mut(tab_id)
            && (tab.url != url || tab.passkey_blocked)
        {
            tab.url.clone_from(&url);
            tab.passkey_blocked = false;
            changed = true;
        }
        if let Some(agent) = &mut session.agent
            && active == tab_id
            && agent.url != url
        {
            agent.url.clone_from(&url);
            agent.used = std::time::Instant::now();
            changed = true;
        }
        let shown = key.is_shown(self.shown_thread(cx).as_ref());
        if active == tab_id && shown {
            let address = self.browser.address.clone();
            let window = self.window;
            let target = url.clone();
            let wrote = cx
                .update_window(window, |_, window, cx| {
                    let (current, focused) = {
                        let input = address.read(cx);
                        (
                            input.value().to_string(),
                            input.focus_handle(cx).contains_focused(window, cx),
                        )
                    };
                    if (!focused || current == previous) && current != target {
                        address.update(cx, |address, cx| {
                            address.set_value(target.clone(), window, cx);
                        });
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            changed |= wrote;
        }
        if changed {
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
            session.snapshots.remove(&id);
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

    #[gpui::test]
    fn a_navigated_page_syncs_its_url_and_address(cx: &mut gpui::TestAppContext) {
        let (kagan, _window, _data) = crate::tests::kagan::open_empty(cx);
        let page = cx.update(|cx| {
            cx.new(|_| {
                let mut page = WebPage::fake();
                page.set_fake_url("https://next.test/");
                page
            })
        });
        cx.update(|cx| {
            kagan.update(cx, |kagan, cx| {
                let tab_id = kagan.browser.scratch.tabs.active_id();
                let tab = kagan
                    .browser
                    .scratch
                    .tabs
                    .find_mut(tab_id)
                    .expect("the active tab");
                tab.url = "https://before.test/".into();
                tab.passkey_blocked = false;
                tab.page.open(page.clone());
                kagan.apply_page_event(page.entity_id(), BrowserEvent::Navigated, cx);
            });
        });
        let (tab_url, blocked, address) = cx.update(|cx| {
            let kagan = kagan.read(cx);
            let tab_id = kagan.browser.scratch.tabs.active_id();
            let tab = kagan
                .browser
                .scratch
                .tabs
                .find(tab_id)
                .expect("the active tab");
            (
                tab.url.clone(),
                tab.passkey_blocked,
                crate::kagan::screen_read::browser_address(kagan, cx),
            )
        });
        assert_eq!(tab_url, "https://next.test/");
        assert!(!blocked);
        assert_eq!(address, "https://next.test/");
    }
}
