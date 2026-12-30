use super::{CaptureTarget, open_in_session};
use crate::kagan::Kagan;
use crate::kagan::browser::agent::session::{ENDED, IDLE_ENDED, NO_SESSION, idle, target_tab};
use crate::kagan::browser::tab::BrowserTab;
use crate::kagan::screen::state::{Activation, Side};
use crate::web_page::WebPage;
use gpui::{App, Context, Entity, Window};
use kg_domain::{BrowserView, OpError, ThreadId};
use std::time::Instant;

impl Kagan {
    fn end_if_idle(
        &mut self,
        thread_id: &ThreadId,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), OpError> {
        let stale = self
            .browser
            .sessions
            .get(thread_id)
            .and_then(|session| session.agent.as_ref())
            .is_some_and(|agent| idle(agent.used, now));
        if stale {
            self.end_agent(Some(thread_id), window, cx);
            self.sync_browser(cx);
            cx.notify();
            return Err(OpError::NotFound(IDLE_ENDED.into()));
        }
        Ok(())
    }

    pub(super) fn check_driver(
        &mut self,
        thread_id: &ThreadId,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), OpError> {
        self.end_if_idle(thread_id, now, window, cx)?;
        let Some(session) = self.browser.sessions.get(thread_id) else {
            return Err(OpError::NotFound(NO_SESSION.into()));
        };
        if session.agent.is_none() {
            return Err(OpError::NotFound(NO_SESSION.into()));
        }
        Ok(())
    }

    pub(super) fn require(
        &mut self,
        thread_id: &ThreadId,
        tab: Option<u32>,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Entity<WebPage>, OpError> {
        self.check_driver(thread_id, now, window, cx)?;
        let session = self
            .browser
            .sessions
            .get(thread_id)
            .ok_or_else(|| OpError::NotFound(NO_SESSION.into()))?;
        let id = target_tab(session, tab)?;
        let page = session
            .tabs
            .find(id)
            .and_then(BrowserTab::page_cloned)
            .ok_or_else(|| OpError::NotFound(ENDED.into()))?;
        Ok(page)
    }

    pub(super) fn capture_target(
        &mut self,
        thread_id: &ThreadId,
        tab: Option<u32>,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<CaptureTarget, OpError> {
        self.check_driver(thread_id, now, window, cx)?;
        let id = target_tab(
            self.browser
                .sessions
                .get(thread_id)
                .ok_or_else(|| OpError::NotFound(NO_SESSION.into()))?,
            tab,
        )?;
        #[cfg(test)]
        if let Some(image) = super::tests::take_fake_page_capture(thread_id) {
            if let Some(agent) = self
                .browser
                .sessions
                .get_mut(thread_id)
                .and_then(|session| session.agent.as_mut())
            {
                agent.used = now;
            }
            return Ok(CaptureTarget::Fake(image));
        }
        let page = self
            .browser
            .sessions
            .get(thread_id)
            .and_then(|session| session.tabs.find(id))
            .and_then(BrowserTab::page_cloned)
            .ok_or_else(|| OpError::NotFound(ENDED.into()))?;
        self.touch(thread_id, &page, cx)?;
        Ok(CaptureTarget::View(page.read(cx).view().clone()))
    }

    pub(super) fn begin_open(
        &mut self,
        thread_id: &ThreadId,
        tab: Option<u32>,
        url: &url::Url,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Entity<WebPage>, OpError> {
        self.end_if_idle(thread_id, now, window, cx)?;
        let had_session = self.browser.has_session(thread_id);
        let opened = {
            let session = self.browser.session_mut(thread_id);
            open_in_session(session, thread_id, tab, url, now, window, cx)
        };
        let page = match opened {
            Ok(page) => page,
            Err(error) => {
                if !had_session {
                    self.browser.remove_session(thread_id, cx);
                }
                return Err(error);
            }
        };
        self.show_browser_for(thread_id, window, cx);
        self.follow_address(page.clone(), cx);
        self.sync_browser(cx);
        cx.notify();
        Ok(page)
    }

    pub(super) fn view(
        &mut self,
        thread_id: &ThreadId,
        page: &Entity<WebPage>,
        (url, title): (String, String),
        cx: &mut Context<Self>,
    ) -> Result<BrowserView, OpError> {
        let thread = self
            .record(thread_id, cx)
            .map_or_else(|| thread_id.to_string(), |thread| thread.title.clone());
        let (tab_id, active) = {
            let Some(session) = self.browser.sessions.get_mut(thread_id) else {
                return Err(OpError::NotFound(ENDED.into()));
            };
            if session.agent.is_none() {
                return Err(OpError::NotFound(ENDED.into()));
            }
            let Some(tab_id) = session.tabs.tab_id_for_page(page) else {
                return Err(OpError::NotFound(ENDED.into()));
            };
            let active = session.tabs.active_id();
            if let Some(agent) = &mut session.agent {
                agent.used = Instant::now();
                if tab_id == active {
                    agent.url.clone_from(&url);
                }
            }
            if !url.is_empty()
                && let Some(tab) = session.tabs.find_mut(tab_id)
            {
                tab.url.clone_from(&url);
            }
            (tab_id, active)
        };
        let shown = self.browser_drawn(cx)
            && self.shown_thread(cx).as_ref() == Some(thread_id)
            && active == tab_id;
        Ok(BrowserView {
            thread_id: thread_id.clone(),
            thread,
            url,
            title,
            shown,
        })
    }

    pub(super) fn touch(
        &mut self,
        thread_id: &ThreadId,
        page: &Entity<WebPage>,
        cx: &App,
    ) -> Result<(), OpError> {
        let url = page.read(cx).url(cx);
        let Some(session) = self.browser.sessions.get_mut(thread_id) else {
            return Err(OpError::NotFound(ENDED.into()));
        };
        let Some(tab_id) = session.tabs.tab_id_for_page(page) else {
            return Err(OpError::NotFound(ENDED.into()));
        };
        let Some(agent) = &mut session.agent else {
            return Err(OpError::NotFound(ENDED.into()));
        };
        let active = session.tabs.active_id();
        agent.used = Instant::now();
        if tab_id == active {
            agent.url.clone_from(&url);
        }
        if !url.is_empty()
            && let Some(tab) = session.tabs.find_mut(tab_id)
        {
            tab.url = url;
        }
        Ok(())
    }

    pub(super) fn clear_page_state(&mut self, thread_id: &ThreadId, page: &Entity<WebPage>) {
        if let Some(session) = self.browser.sessions.get_mut(thread_id)
            && let Some(index) = session.tabs.index_of_page(page)
        {
            let tab_id = session.tabs.tabs()[index].id;
            {
                let tab = &mut session.tabs.tabs_mut()[index];
                tab.passkey_blocked = false;
                tab.note = None;
            }
            session.snapshots.remove(&tab_id);
        }
    }

    pub(in crate::kagan::browser) fn end_agent(
        &mut self,
        thread_id: Option<&ThreadId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.shown_thread(cx);
        let url = {
            let session = match thread_id {
                Some(id) => match self.browser.sessions.get_mut(id) {
                    Some(session) => session,
                    None => return,
                },
                None => &mut self.browser.scratch,
            };
            if session.agent.take().is_none() {
                return;
            }
            session.snapshots.clear();
            session.tabs.active().url.clone()
        };
        if shown.as_ref() == thread_id {
            self.browser.address.update(cx, |address, cx| {
                address.set_value(url, window, cx);
            });
        }
    }

    pub(in crate::kagan::browser) fn show_browser_for(
        &mut self,
        thread_id: &ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown_thread(cx).as_ref() == Some(thread_id) {
            self.tabs.browser = true;
            crate::kagan::right::tab::select_right_tab(self, crate::kagan::right::Tab::Browser, cx);
            self.show_right_quiet(window, cx);
        }
    }

    fn show_right_quiet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.right_drawn() {
            return;
        }
        if self.screen.review().is_none() && self.room_panes(self.layout.left_open, true).right {
            self.force_sidebar(false, true, window, cx);
        } else {
            self.open_overlay(Side::Right, Activation::Quiet, window, cx);
        }
    }
}
