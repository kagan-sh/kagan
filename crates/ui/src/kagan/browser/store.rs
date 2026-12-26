use super::SessionKey;
use super::tab::BrowserTab;
use crate::kagan::Kagan;
use crate::kagan::browser::state::{Browser, ThreadBrowser};
use crate::web_page::WebPage;
use gpui::{App, AppContext as _, Context, Entity, EntityId, Focusable as _, Window};
use kg_domain::ThreadId;
use kg_kit::component::input::{InputEvent, InputState};
use std::collections::{BTreeSet, HashMap};

impl Browser {
    pub(in crate::kagan) fn new(window: &mut Window, cx: &mut Context<Kagan>) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder("Enter URL…"));
        let enter = cx.subscribe_in(&address, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.open_address(window, cx);
            }
        });
        Self {
            address,
            #[cfg(test)]
            shown: false,
            #[cfg(test)]
            active: None,
            driven_focus: cx.focus_handle().tab_stop(true),
            menu: None,
            _enter: enter,
            sessions: HashMap::new(),
            scratch: ThreadBrowser::default(),
            clock: 0,
            touched: HashMap::new(),
        }
    }

    pub(in crate::kagan) fn session_mut(&mut self, thread_id: &ThreadId) -> &mut ThreadBrowser {
        self.touch(thread_id);
        self.sessions.entry(thread_id.clone()).or_default()
    }

    pub(super) fn touch(&mut self, thread_id: &ThreadId) {
        self.clock = self.clock.wrapping_add(1);
        self.touched.insert(thread_id.clone(), self.clock);
    }

    pub(in crate::kagan) fn current(&self, thread_id: Option<&ThreadId>) -> &ThreadBrowser {
        match thread_id {
            Some(id) => self.sessions.get(id).unwrap_or(&self.scratch),
            None => &self.scratch,
        }
    }

    pub(in crate::kagan) fn has_session(&self, thread_id: &ThreadId) -> bool {
        self.sessions.contains_key(thread_id)
    }

    pub(super) fn session_mut_for(&mut self, key: &SessionKey) -> Option<&mut ThreadBrowser> {
        match key {
            SessionKey::Thread(id) => {
                self.touch(id);
                self.sessions.get_mut(id)
            }
            SessionKey::Scratch => Some(&mut self.scratch),
        }
    }

    pub(super) fn find_page(&self, id: EntityId) -> Option<(SessionKey, Entity<WebPage>)> {
        if let Some(tab) = self
            .scratch
            .tabs
            .index_of_page_id(id)
            .and_then(|index| self.scratch.tabs.tabs().get(index))
            && let Some(page) = tab.page.entity_cloned()
        {
            return Some((SessionKey::Scratch, page));
        }
        for (thread, session) in &self.sessions {
            if let Some(page) = session
                .tabs
                .index_of_page_id(id)
                .and_then(|index| session.tabs.tabs().get(index))
                .and_then(|tab| tab.page.entity_cloned())
            {
                return Some((SessionKey::Thread(thread.clone()), page));
            }
        }
        None
    }

    pub(in crate::kagan) fn tab_mut_for_page(
        &mut self,
        page: gpui::EntityId,
    ) -> Option<&mut BrowserTab> {
        if let Some(index) = self.scratch.tabs.index_of_page_id(page) {
            return Some(&mut self.scratch.tabs.tabs_mut()[index]);
        }
        for session in self.sessions.values_mut() {
            if let Some(index) = session.tabs.index_of_page_id(page) {
                return Some(&mut session.tabs.tabs_mut()[index]);
            }
        }
        None
    }

    pub(in crate::kagan) fn pages(&self) -> Vec<Entity<WebPage>> {
        let mut pages = self.scratch.tabs.pages();
        for session in self.sessions.values() {
            pages.extend(session.tabs.pages());
        }
        pages
    }

    pub(in crate::kagan) fn sync_page(
        &mut self,
        shown: Option<&ThreadId>,
        visible: bool,
        cx: &mut App,
    ) {
        self.set_shown(shown, visible, cx);
        if !self.sessions.is_empty() {
            self.evict_hidden(shown, cx);
        }
    }

    fn set_shown(&mut self, shown: Option<&ThreadId>, visible: bool, cx: &mut App) {
        #[cfg(test)]
        {
            self.shown = visible;
            self.active = shown.cloned();
        }
        if let Some(id) = shown
            && self.sessions.contains_key(id)
        {
            self.touch(id);
        }
        for (id, session) in &mut self.sessions {
            session.sync_page(visible && Some(id) == shown, cx);
        }
        if self.scratch.has_pages() {
            self.scratch.sync_page(visible && shown.is_none(), cx);
        }
    }

    fn evict_hidden(&mut self, shown: Option<&ThreadId>, cx: &mut App) {
        let limit = crate::web_page::MAX_LIVE_PAGES;
        loop {
            let hidden: usize = self
                .sessions
                .iter()
                .filter(|(id, session)| Some(*id) != shown && session.agent.is_none())
                .map(|(_, session)| session.page_count())
                .sum();
            if hidden <= limit {
                break;
            }
            let Some(oldest) = self
                .sessions
                .iter()
                .filter(|(id, session)| {
                    Some(*id) != shown && session.agent.is_none() && session.has_pages()
                })
                .min_by_key(|(id, _)| self.touched.get(*id).copied().unwrap_or(0))
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            let Some(session) = self.sessions.get_mut(&oldest) else {
                break;
            };
            session.close_pages(cx);
        }
    }

    pub(in crate::kagan) fn leave_thread(&mut self, window: &mut Window, cx: &mut App) {
        self.set_shown(None, false, cx);
        self.menu = None;
        self.address.update(cx, |address, cx| {
            address.set_value(String::new(), window, cx);
        });
    }

    pub(super) fn remove_session(&mut self, id: &ThreadId, cx: &mut App) {
        if let Some(mut session) = self.sessions.remove(id) {
            session.sync_page(false, cx);
            session.follow = session.follow.wrapping_add(1);
        }
        self.touched.remove(id);
    }

    pub(in crate::kagan) fn close(
        &mut self,
        thread_id: Option<&ThreadId>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.menu = None;
        if let Some(id) = thread_id {
            self.remove_session(id, cx);
        } else {
            self.scratch.sync_page(false, cx);
            self.scratch.tabs.reset();
            self.scratch.agent = None;
            self.scratch.follow = self.scratch.follow.wrapping_add(1);
        }
        self.address.update(cx, |address, cx| {
            address.set_value(String::new(), window, cx);
        });
    }

    pub(in crate::kagan) fn retain_threads(&mut self, live: &BTreeSet<ThreadId>, cx: &mut App) {
        let gone: Vec<ThreadId> = self
            .sessions
            .keys()
            .filter(|id| !live.contains(*id))
            .cloned()
            .collect();
        for id in gone {
            self.remove_session(&id, cx);
        }
    }

    #[cfg(test)]
    pub(in crate::kagan) fn address(&self, cx: &App) -> String {
        self.address.read(cx).value().to_string()
    }

    pub(in crate::kagan) fn holds_focus(
        &self,
        shown: Option<&ThreadId>,
        window: &Window,
        cx: &App,
    ) -> bool {
        self.address.focus_handle(cx).contains_focused(window, cx)
            || self.menu.as_ref().is_some_and(|(menu, _)| {
                menu.read(cx).focus_handle(cx).contains_focused(window, cx)
            })
            || self.current(shown).driven() && self.driven_focus.contains_focused(window, cx)
    }

    pub(in crate::kagan) fn focus(
        &self,
        shown: Option<&ThreadId>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self.current(shown).driven() {
            window.focus(&self.driven_focus, cx);
            return;
        }
        window.focus(&self.address.focus_handle(cx), cx);
    }
}
