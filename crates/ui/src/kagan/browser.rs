use super::Kagan;
use gpui::FocusHandle;
#[cfg(target_os = "linux")]
use gpui::Task;
use gpui::{
    App, AppContext as _, Context, Entity, Focusable as _, Subscription, WeakEntity, Window,
};
use kg_domain::ThreadId;
use kg_kit::base::TextView;
use kg_kit::component::input::{InputEvent, InputState};
use kg_kit::component::menu::PopupMenu;
use std::collections::{BTreeSet, HashMap};
#[cfg(target_os = "linux")]
use std::time::Duration;
use std::time::Instant;

use crate::web_page::WebPage;

mod page;
mod strip;
mod tab;
mod tabs_ops;
mod view;

use page::BrowserPage;
use tab::{BrowserTab, BrowserTabs};

pub(crate) mod act;
pub(crate) mod agent;
pub(crate) mod chrome;
pub(crate) mod snapshot;

pub(super) struct Agent {
    pub(super) thread: ThreadId,
    pub(super) url: String,
    pub(super) used: Instant,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum SessionKey {
    Thread(ThreadId),
    Scratch,
}

impl SessionKey {
    pub(super) fn is_shown(&self, shown: Option<&ThreadId>) -> bool {
        match self {
            Self::Thread(id) => shown == Some(id),
            Self::Scratch => shown.is_none(),
        }
    }
}

#[derive(Default)]
pub(super) struct ThreadBrowser {
    pub(super) tabs: BrowserTabs,
    pub(super) agent: Option<Agent>,
    pub(super) follow: u64,
}

impl ThreadBrowser {
    fn open(&mut self, url: &url::Url, window: &mut Window, cx: &mut Context<Kagan>) {
        let id = self.tabs.active_id();
        if let Some(tab) = self.tabs.find_mut(id) {
            url.as_str().clone_into(&mut tab.url);
            tab.note = None;
            tab.passkey_blocked = false;
        }
        match self.page_for(id, url, window, cx) {
            Ok(page) => {
                if let Some(tab) = self.tabs.find_mut(id) {
                    tab.page.open(page);
                }
            }
            Err(error) => {
                if let Some(tab) = self.tabs.find_mut(id) {
                    tab.note = Some(error);
                }
            }
        }
    }

    pub(super) fn page_for(
        &mut self,
        tab_id: u32,
        url: &url::Url,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Result<Entity<WebPage>, String> {
        let Some(index) = self.tabs.index_of(tab_id) else {
            return Err(format!("tab {tab_id} does not exist"));
        };
        let existing = self.tabs.tabs()[index].page.entity_cloned();
        if let Some(page) = existing {
            page.update(cx, |page, cx| page.load_url(url.as_str(), cx));
            let tab = &mut self.tabs.tabs_mut()[index];
            url.as_str().clone_into(&mut tab.url);
            tab.passkey_blocked = false;
            return Ok(page);
        }
        let url = url.as_str().to_owned();
        #[cfg(target_os = "linux")]
        let again = url.clone();
        let initial = url.clone();
        let page = crate::web_page::open_browser(window, cx, move |builder| {
            builder
                .with_url(&initial)
                .with_navigation_handler(|target| may_navigate(&target))
        })?;
        watch_page(&page, cx);
        #[cfg(target_os = "linux")]
        {
            let asks = Self::load_when_idle(page.clone(), again, window, cx);
            self.tabs.tabs_mut()[index].asks = Some(asks);
        }
        let tab = &mut self.tabs.tabs_mut()[index];
        tab.url = url;
        tab.passkey_blocked = false;
        Ok(page)
    }

    pub(super) fn agent_page_for(
        &mut self,
        tab_id: u32,
        url: &url::Url,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Result<Entity<WebPage>, String> {
        #[cfg(target_os = "windows")]
        let previous = self
            .tabs
            .find(tab_id)
            .map(|tab| (tab.url.clone(), tab.passkey_blocked));
        let page = self.page_for(tab_id, url, window, cx)?;
        #[cfg(target_os = "windows")]
        if let Err(error) = page.read(cx).quiet_dialogs(cx) {
            if let (Some(tab), Some((url, passkey_blocked))) =
                (self.tabs.find_mut(tab_id), previous)
            {
                tab.url = url;
                tab.passkey_blocked = passkey_blocked;
            }
            return Err(error);
        }
        Ok(page)
    }

    // 100 asks, 100 ms apart: the 10 s an agent's own load wait is given.
    #[cfg(target_os = "linux")]
    const ASKS: u32 = 100;

    #[cfg(target_os = "linux")]
    const ASK_EVERY: Duration = Duration::from_millis(100);

    // The view is built at empty bounds, and WebKitGTK drops a navigation that starts there, so
    // the page can sit blank with nothing on its way. Ask again while the view is idle, until the
    // page commits or a newer address takes its place.
    #[cfg(target_os = "linux")]
    fn load_when_idle(
        page: Entity<WebPage>,
        url: String,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<()> {
        let first = page.read(cx).requests();
        window.spawn(cx, async move |cx| {
            for _ in 0..Self::ASKS {
                cx.background_executor().timer(Self::ASK_EVERY).await;
                let Ok(step) = cx.update(|_, cx| {
                    let page = page.read(cx);
                    ask(first, page.requests(), page.committed(), page.in_flight(cx))
                }) else {
                    return; // The app is gone.
                };
                match step {
                    Retry::Stop => return,
                    Retry::Wait => {}
                    Retry::Ask => {
                        cx.update(|_, cx| page.update(cx, |page, cx| page.load_url(&url, cx)))
                            .ok(); // The app is gone; there is no page to load.
                    }
                }
            }
        })
    }

    pub(super) fn driven(&self) -> bool {
        self.agent.is_some()
    }

    pub(super) fn displayed_tab_id(&self) -> u32 {
        self.tabs.active_id()
    }

    pub(super) fn displayed_tab(&self) -> &BrowserTab {
        self.tabs.active()
    }

    pub(super) fn displayed_page(&self) -> Option<&Entity<WebPage>> {
        self.displayed_tab().page.entity()
    }

    pub(super) fn displayed_page_cloned(&self) -> Option<Entity<WebPage>> {
        self.displayed_tab().page.entity_cloned()
    }

    fn sync_page(&mut self, shown: bool, cx: &mut App) {
        let visible = self.displayed_tab_id();
        for tab in self.tabs.tabs_mut() {
            let want = shown && tab.id == visible;
            let Some(page) = tab.page.entity() else {
                continue;
            };
            if page.read(cx).visible(cx) != want {
                page.update(cx, |page, cx| {
                    if want {
                        page.show(cx);
                    } else {
                        page.hide(cx);
                    }
                });
            }
        }
    }

    fn close_pages(&mut self, cx: &mut App) {
        self.sync_page(false, cx);
        for tab in self.tabs.tabs_mut() {
            tab.page = BrowserPage::Closed;
            tab.note = None;
            tab.passkey_blocked = false;
            #[cfg(target_os = "linux")]
            {
                tab.asks = None;
            }
        }
        self.follow = self.follow.wrapping_add(1);
    }

    pub(super) fn page_count(&self) -> usize {
        self.tabs
            .tabs()
            .iter()
            .filter(|tab| tab.page.id().is_some())
            .count()
    }

    fn has_pages(&self) -> bool {
        self.page_count() > 0
    }

    #[cfg(test)]
    pub(in crate::kagan) fn drive_for_test(&mut self, thread: ThreadId, url: &str) {
        let id = self.tabs.active_id();
        if let Some(tab) = self.tabs.find_mut(id) {
            tab.url = url.to_owned();
        }
        self.agent = Some(Agent {
            thread,
            url: url.to_owned(),
            used: Instant::now(),
        });
    }

    #[cfg(test)]
    pub(in crate::kagan) fn tabs_for_test(&self) -> Vec<(u32, bool, String)> {
        let active = self.tabs.active_id();
        self.tabs
            .tabs()
            .iter()
            .map(|tab| (tab.id, tab.id == active, tab.label()))
            .collect()
    }
}

fn watch_page(page: &Entity<WebPage>, cx: &mut Context<Kagan>) {
    let events = page.read(cx).events();
    let page = page.downgrade();
    cx.spawn(async move |this, cx| {
        while let Ok(event) = events.recv().await {
            let Some(page) = page.upgrade() else {
                break;
            };
            if this
                .update(cx, |this, cx| {
                    this.apply_page_event(page.entity_id(), event, cx);
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

pub(super) struct Browser {
    address: Entity<InputState>,
    // Whether the page was last told to show. Tests read it, since they build no native page.
    #[cfg(test)]
    pub(super) shown: bool,
    #[cfg(test)]
    pub(super) active: Option<ThreadId>,
    driven_focus: FocusHandle,
    pub(super) menu: Option<(Entity<PopupMenu>, Subscription)>,
    _enter: Subscription,
    pub(super) sessions: HashMap<ThreadId, ThreadBrowser>,
    pub(super) scratch: ThreadBrowser,
    clock: u64,
    touched: HashMap<ThreadId, u64>,
}

impl Browser {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Kagan>) -> Self {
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

    pub(super) fn session_mut(&mut self, thread_id: &ThreadId) -> &mut ThreadBrowser {
        self.touch(thread_id);
        self.sessions.entry(thread_id.clone()).or_default()
    }

    fn touch(&mut self, thread_id: &ThreadId) {
        self.clock = self.clock.wrapping_add(1);
        self.touched.insert(thread_id.clone(), self.clock);
    }

    pub(super) fn current(&self, thread_id: Option<&ThreadId>) -> &ThreadBrowser {
        match thread_id {
            Some(id) => self.sessions.get(id).unwrap_or(&self.scratch),
            None => &self.scratch,
        }
    }

    pub(super) fn has_session(&self, thread_id: &ThreadId) -> bool {
        self.sessions.contains_key(thread_id)
    }

    fn session_for(&self, page: &Entity<WebPage>) -> Option<SessionKey> {
        if self.scratch.tabs.tab_id_for_page(page).is_some() {
            return Some(SessionKey::Scratch);
        }
        self.sessions
            .iter()
            .find(|(_, session)| session.tabs.tab_id_for_page(page).is_some())
            .map(|(id, _)| SessionKey::Thread(id.clone()))
    }

    fn session_mut_for(&mut self, key: &SessionKey) -> Option<&mut ThreadBrowser> {
        match key {
            SessionKey::Thread(id) => {
                self.touch(id);
                self.sessions.get_mut(id)
            }
            SessionKey::Scratch => Some(&mut self.scratch),
        }
    }

    fn follow_page(&mut self, page: &Entity<WebPage>) -> Option<u64> {
        let key = self.session_for(page)?;
        let session = self.session_mut_for(&key)?;
        session.follow = session.follow.wrapping_add(1);
        Some(session.follow)
    }

    pub(super) fn tab_mut_for_page(&mut self, page: gpui::EntityId) -> Option<&mut BrowserTab> {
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

    pub(super) fn pages(&self) -> Vec<Entity<WebPage>> {
        let mut pages = self.scratch.tabs.pages();
        for session in self.sessions.values() {
            pages.extend(session.tabs.pages());
        }
        pages
    }

    pub(super) fn sync_page(&mut self, shown: Option<&ThreadId>, visible: bool, cx: &mut App) {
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

    pub(super) fn leave_thread(&mut self, window: &mut Window, cx: &mut App) {
        self.set_shown(None, false, cx);
        self.menu = None;
        self.address.update(cx, |address, cx| {
            address.set_value(String::new(), window, cx);
        });
    }

    fn remove_session(&mut self, id: &ThreadId, cx: &mut App) {
        if let Some(mut session) = self.sessions.remove(id) {
            session.sync_page(false, cx);
            session.follow = session.follow.wrapping_add(1);
        }
        self.touched.remove(id);
    }

    pub(super) fn close(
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

    pub(super) fn retain_threads(&mut self, live: &BTreeSet<ThreadId>, cx: &mut App) {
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
    pub(super) fn address(&self, cx: &App) -> String {
        self.address.read(cx).value().to_string()
    }

    pub(super) fn holds_focus(&self, shown: Option<&ThreadId>, window: &Window, cx: &App) -> bool {
        self.address.focus_handle(cx).contains_focused(window, cx)
            || self.menu.as_ref().is_some_and(|(menu, _)| {
                menu.read(cx).focus_handle(cx).contains_focused(window, cx)
            })
            || self.current(shown).driven() && self.driven_focus.contains_focused(window, cx)
    }

    pub(super) fn focus(&self, shown: Option<&ThreadId>, window: &mut Window, cx: &mut App) {
        if self.current(shown).driven() {
            window.focus(&self.driven_focus, cx);
            return;
        }
        window.focus(&self.address.focus_handle(cx), cx);
    }
}

pub(crate) fn chat_links(view: TextView, kagan: &WeakEntity<Kagan>) -> TextView {
    let kagan = kagan.clone();
    view.on_link_click(move |url, _, window, cx| {
        _ = kagan.update(cx, |kagan, cx| {
            let in_tab = kagan.prefs.read(cx).chat_links_in_browser;
            kagan.open_link(url, in_tab, window, cx);
        });
    })
}

pub(super) fn page_url(typed: &str) -> Option<url::Url> {
    let typed = typed.trim();
    let text = if typed.contains("://") {
        typed.to_owned()
    } else if super::tabs::local_host(&format!("http://{typed}")).is_some() {
        format!("http://{typed}")
    } else {
        format!("https://{typed}")
    };
    url::Url::parse(&text)
        .ok()
        .filter(|url| is_web(url.as_str()))
}

// What the Linux load retry does on one tick.
#[cfg(any(test, target_os = "linux"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Retry {
    // The page committed, or a newer address took this one's place: nothing to ask for.
    Stop,
    // A navigation is on its way and may still commit: give it time.
    Wait,
    // Nothing is in flight and nothing arrived: ask for the address again.
    Ask,
}

// A newer address, or one that committed, ends the asking, and a navigation in flight is never
// restarted: WebKitGTK drops a navigation that starts at 0×0, and a dropped one is not loading.
#[cfg(any(test, target_os = "linux"))]
fn ask(first: u64, requests: u64, committed: bool, in_flight: bool) -> Retry {
    if requests != first || committed {
        Retry::Stop
    } else if in_flight {
        Retry::Wait
    } else {
        Retry::Ask
    }
}

pub(super) fn is_web(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

fn may_navigate(url: &str) -> bool {
    is_web(url)
        || url.strip_prefix("blob:").is_some_and(is_web)
        || matches!(url, "about:blank" | "about:srcdoc")
}

pub(super) fn secure(typed: &str) -> bool {
    page_url(typed).is_some_and(|url| url.scheme() == "https")
}

impl Kagan {
    pub(super) fn shown_browser(&self, cx: &App) -> &ThreadBrowser {
        self.browser.current(self.shown_thread(cx).as_ref())
    }

    pub(super) fn shown_browser_mut(&mut self, cx: &App) -> &mut ThreadBrowser {
        let shown = self.shown_thread(cx);
        match shown.as_ref() {
            Some(id) => self.browser.session_mut(id),
            None => &mut self.browser.scratch,
        }
    }

    pub(super) fn browser_driven(&self, cx: &App) -> bool {
        self.shown_browser(cx).driven()
    }

    pub(super) fn browser_drawn(&self, cx: &App) -> bool {
        self.right_drawn()
            && super::right::selected_tab(self, cx) == Some(super::right::Tab::Browser)
    }

    pub(super) fn sync_browser(&mut self, cx: &mut App) {
        if self.browser.menu.is_some() && !self.browser_narrow(cx) {
            self.browser.menu = None;
        }
        let drawn = self.browser_drawn(cx);
        let shown = self.shown_thread(cx);
        self.browser.sync_page(shown.as_ref(), drawn, cx);
    }

    // Hides the page in the step that stops drawing it. Showing waits for the render, which places
    // the page at its final bounds.
    pub(super) fn hide_browser(&mut self, cx: &mut App) {
        self.browser.menu = None;
        if !self.browser_drawn(cx) {
            let shown = self.shown_thread(cx);
            self.browser.sync_page(shown.as_ref(), false, cx);
        }
    }

    pub(super) fn stop_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.shown_thread(cx);
        self.end_agent(shown.as_ref(), window, cx);
        self.sync_browser(cx);
        self.focus_right_tab(window, cx);
        cx.notify();
    }

    // A link opened in the Browser tab when `in_tab` is on. A link that is not a web address, or
    // a page that cannot open, goes to the system browser. Other schemes are ignored.
    pub(crate) fn open_link(
        &mut self,
        link: &str,
        in_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let url = match link_target(link, in_tab) {
            LinkTarget::Tab(url) => url,
            LinkTarget::System => return cx.open_url(link),
            LinkTarget::Blocked => return,
        };
        #[cfg(test)]
        TAB_OPENS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let key = self.shown_thread(cx);
        let opened = {
            let session = match key.as_ref() {
                Some(id) => self.browser.session_mut(id),
                None => &mut self.browser.scratch,
            };
            let id = session.tabs.active_id();
            let page = session.page_for(id, &url, window, cx).ok();
            if let Some(page) = &page
                && let Some(tab) = session.tabs.find_mut(id)
            {
                tab.page.open(page.clone());
                url.as_str().clone_into(&mut tab.url);
                tab.note = None;
                tab.passkey_blocked = false;
            }
            page
        };
        let Some(page) = opened else {
            cx.open_url(link);
            return;
        };
        self.open_browser(window, cx);
        self.follow_address(page, cx);
        cx.notify();
    }

    fn open_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.browser.address.read(cx).value().to_string();
        let shown = self.shown_thread(cx);
        if let Some(url) = page_url(&typed) {
            let page = {
                let session = match shown.as_ref() {
                    Some(id) => self.browser.session_mut(id),
                    None => &mut self.browser.scratch,
                };
                let id = session.tabs.active_id();
                let page = session.tabs.find(id).and_then(BrowserTab::page_cloned);
                if let Some(tab) = session.tabs.find_mut(id) {
                    tab.note = None;
                    tab.passkey_blocked = false;
                }
                if let Some(page) = &page {
                    page.read(cx).arm();
                }
                session.open(&url, window, cx);
                if session.tabs.find(id).is_some_and(|tab| tab.note.is_none()) {
                    session.tabs.find(id).and_then(BrowserTab::page_cloned)
                } else {
                    None
                }
            };
            if let Some(page) = page {
                self.follow_address(page, cx);
            }
        } else {
            let session = match shown.as_ref() {
                Some(id) => self.browser.session_mut(id),
                None => &mut self.browser.scratch,
            };
            session.tabs.active_mut().note =
                Some("Type a web address, such as example.com.".into());
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;

/// How many links were sent to the Browser tab; the tests read it to tell the switch apart.
#[cfg(test)]
pub(crate) static TAB_OPENS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LinkTarget {
    Blocked,
    System,
    Tab(url::Url),
}

pub(crate) fn link_target(link: &str, in_tab: bool) -> LinkTarget {
    let Ok(url) = url::Url::parse(link) else {
        return LinkTarget::Blocked;
    };
    match (kg_core::link_scheme(link), in_tab) {
        (kg_core::LinkScheme::Web, true) => LinkTarget::Tab(url),
        (kg_core::LinkScheme::Blocked, _) => LinkTarget::Blocked,
        _ => LinkTarget::System,
    }
}

#[cfg(test)]
mod link_tests {
    use super::{LinkTarget, link_target};

    #[test]
    fn a_web_link_goes_to_the_tab_when_the_switch_is_on() {
        assert!(matches!(
            link_target("https://example.com/x", true),
            LinkTarget::Tab(_)
        ));
        assert!(matches!(
            link_target("http://localhost:4321/x", true),
            LinkTarget::Tab(_)
        ));
    }

    #[test]
    fn a_mail_link_goes_to_the_system_browser() {
        let mail = "mailto:someone@example.com";
        assert_eq!(link_target(mail, true), LinkTarget::System);
        assert_eq!(link_target(mail, false), LinkTarget::System);
    }

    #[test]
    fn other_schemes_are_ignored() {
        for link in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ssh://host/repo",
            "smb://host/share",
            "not a link",
        ] {
            assert_eq!(link_target(link, true), LinkTarget::Blocked, "{link}");
        }
    }

    #[test]
    fn the_switch_off_keeps_every_link_in_the_system_browser() {
        assert_eq!(
            link_target("https://example.com/x", false),
            LinkTarget::System
        );
    }
}
