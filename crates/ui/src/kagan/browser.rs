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
#[cfg(target_os = "linux")]
use std::time::Duration;
use std::time::Instant;

use crate::web_page::WebPage;

mod page;
mod strip;
mod tab;
mod tabs_ops;
mod view;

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

pub(super) struct Browser {
    address: Entity<InputState>,
    tabs: BrowserTabs,
    // Whether the page was last told to show. Tests read it, since they build no native page.
    #[cfg(test)]
    pub(super) shown: bool,
    pub(super) agent: Option<Agent>,
    driven_focus: FocusHandle,
    pub(super) follow: u64,
    pub(super) menu: Option<(Entity<PopupMenu>, Subscription)>,
    _enter: Subscription,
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
            tabs: BrowserTabs::default(),
            #[cfg(test)]
            shown: false,
            agent: None,
            driven_focus: cx.focus_handle().tab_stop(true),
            follow: 0,
            menu: None,
            _enter: enter,
        }
    }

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
        Self::watch_page(&page, cx);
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

    pub(super) fn owner(&self) -> Option<&ThreadId> {
        self.agent.as_ref().map(|agent| &agent.thread)
    }

    pub(super) fn displayed_tab_id(&self) -> u32 {
        self.tabs.active_id()
    }

    fn displayed_tab(&self) -> &BrowserTab {
        self.tabs.active()
    }

    pub(super) fn displayed_page(&self) -> Option<&Entity<WebPage>> {
        self.displayed_tab().page.entity()
    }

    pub(super) fn displayed_page_cloned(&self) -> Option<Entity<WebPage>> {
        self.displayed_tab().page.entity_cloned()
    }

    fn sync_page(&mut self, shown: bool, cx: &mut App) {
        #[cfg(test)]
        {
            self.shown = shown;
        }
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

    // Closing the tab ends the drive. The thread's page goes with it.
    pub(super) fn close(&mut self, window: &mut Window, cx: &mut App) {
        self.sync_page(false, cx);
        self.tabs.reset();
        self.agent = None;
        self.follow = self.follow.wrapping_add(1);
        self.clear_state(window, cx);
    }

    pub(super) fn leave_thread(&mut self, window: &mut Window, cx: &mut App) {
        self.sync_page(false, cx);
        self.follow = self.follow.wrapping_add(1);
        if self.agent.is_none() {
            self.tabs.reset();
        }
        self.clear_state(window, cx);
    }

    fn clear_state(&mut self, window: &mut Window, cx: &mut App) {
        self.tabs.active_mut().note = None;
        self.menu = None;
        self.address.update(cx, |address, cx| {
            address.set_value(String::new(), window, cx);
        });
    }

    #[cfg(test)]
    #[cfg(unix)]
    pub(super) fn address(&self, cx: &App) -> String {
        self.address.read(cx).value().to_string()
    }

    pub(super) fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.address.focus_handle(cx).contains_focused(window, cx)
            || self.menu.as_ref().is_some_and(|(menu, _)| {
                menu.read(cx).focus_handle(cx).contains_focused(window, cx)
            })
            || self.driven() && self.driven_focus.contains_focused(window, cx)
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        if self.driven() {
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
    pub(super) fn browser_drawn(&self, cx: &App) -> bool {
        self.right_drawn()
            && super::right::selected_tab(self, cx) == Some(super::right::Tab::Browser)
            && self.held_elsewhere(cx).is_none()
    }

    // The thread driving the browser, when the thread on screen is not that one. Its page is not
    // this thread's to show or to navigate.
    pub(super) fn held_elsewhere(&self, cx: &App) -> Option<ThreadId> {
        let owner = self.browser.owner()?;
        (self.shown_thread(cx).as_ref() != Some(owner)).then(|| owner.clone())
    }

    pub(super) fn sync_browser(&mut self, cx: &mut App) {
        if self.browser.menu.is_some() && !self.browser_narrow(cx) {
            self.browser.menu = None;
        }
        let shown = self.browser_drawn(cx);
        self.browser.sync_page(shown, cx);
    }

    // Hides the page in the step that stops drawing it. Showing waits for the render, which places
    // the page at its final bounds.
    pub(super) fn hide_browser(&mut self, cx: &mut App) {
        self.browser.menu = None;
        if !self.browser_drawn(cx) {
            self.browser.sync_page(false, cx);
        }
    }

    pub(super) fn stop_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_agent(window, cx);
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
        if self.held_elsewhere(cx).is_some() {
            cx.open_url(link);
            return;
        }
        #[cfg(test)]
        TAB_OPENS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let id = self.browser.tabs.active_id();
        let Ok(page) = self.browser.page_for(id, &url, window, cx) else {
            cx.open_url(link);
            return;
        };
        if let Some(tab) = self.browser.tabs.find_mut(id) {
            tab.page.open(page.clone());
            url.as_str().clone_into(&mut tab.url);
            tab.note = None;
            tab.passkey_blocked = false;
        }
        self.open_browser(window, cx);
        self.follow_address(page, cx);
        cx.notify();
    }

    fn open_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.browser.address.read(cx).value().to_string();
        match page_url(&typed) {
            Some(url) => {
                let id = self.browser.tabs.active_id();
                let page = self.browser.tabs.find(id).and_then(BrowserTab::page_cloned);
                if let Some(tab) = self.browser.tabs.find_mut(id) {
                    tab.note = None;
                    tab.passkey_blocked = false;
                }
                if let Some(page) = &page {
                    page.read(cx).arm();
                }
                self.browser.open(&url, window, cx);
                if self
                    .browser
                    .tabs
                    .find(id)
                    .is_some_and(|tab| tab.note.is_none())
                    && let Some(page) = self.browser.tabs.find(id).and_then(BrowserTab::page_cloned)
                {
                    self.follow_address(page, cx);
                }
            }
            None => {
                self.browser.tabs.active_mut().note =
                    Some("Type a web address, such as example.com.".into());
            }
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
