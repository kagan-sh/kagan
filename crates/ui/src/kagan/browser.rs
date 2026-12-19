use super::Kagan;
use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::FocusHandle;
#[cfg(target_os = "linux")]
use gpui::Task;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, Styled as _, Subscription, Window, div, px,
};
use kg_domain::ThreadId;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::h_flex;
use kg_kit::component::input::{InputEvent, InputState};
use kg_kit::component::menu::PopupMenu;
use kg_kit::component::v_flex;
#[cfg(target_os = "linux")]
use std::time::Duration;
use std::time::Instant;

use crate::web_page::WebPage;

mod page;

pub(super) use page::BrowserPage;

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
    page: BrowserPage,
    // Whether the page was last told to show. Tests read it, since they build no native page.
    #[cfg(test)]
    pub(super) shown: bool,
    pub(super) agent: Option<Agent>,
    driven_focus: FocusHandle,
    follow: u64,
    // Asking a Linux page for its address again, held so closing the tab stops it.
    #[cfg(target_os = "linux")]
    asks: Option<Task<()>>,
    note: Option<String>,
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
            page: BrowserPage::Closed,
            #[cfg(test)]
            shown: false,
            agent: None,
            driven_focus: cx.focus_handle().tab_stop(true),
            follow: 0,
            #[cfg(target_os = "linux")]
            asks: None,
            note: None,
            menu: None,
            _enter: enter,
        }
    }

    fn open(&mut self, url: &url::Url, window: &mut Window, cx: &mut Context<Kagan>) {
        match self.page_for(url, window, cx) {
            Ok(page) => self.page.open(page),
            Err(error) => self.note = Some(error),
        }
    }

    pub(super) fn page_for(
        &mut self,
        url: &url::Url,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Result<Entity<WebPage>, String> {
        if let Some(page) = self.page.entity() {
            page.update(cx, |page, cx| page.load_url(url.as_str(), cx));
            return Ok(page.clone());
        }
        let url = url.as_str().to_owned();
        #[cfg(target_os = "linux")]
        let again = url.clone();
        let page = crate::web_page::open_browser(window, cx, move |builder| {
            builder
                .with_url(&url)
                .with_navigation_handler(|target| may_navigate(&target))
        })?;
        #[cfg(target_os = "linux")]
        {
            self.asks = Some(Self::load_when_idle(page.clone(), again, window, cx));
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

    pub(super) fn owner(&self) -> Option<&ThreadId> {
        self.agent.as_ref().map(|agent| &agent.thread)
    }

    fn sync_page(&mut self, shown: bool, cx: &mut App) {
        #[cfg(test)]
        {
            self.shown = shown;
        }
        let Some(page) = self.page.entity() else {
            return;
        };
        if page.read(cx).visible(cx) != shown {
            page.update(cx, |page, cx| {
                if shown {
                    page.show(cx);
                } else {
                    page.hide(cx);
                }
            });
        }
    }

    // Closing the tab ends the drive. The thread's page goes with it.
    pub(super) fn close(&mut self, window: &mut Window, cx: &mut App) {
        {
            self.sync_page(false, cx);
            self.page.close();
            self.agent = None;
            self.follow = self.follow.wrapping_add(1);
            #[cfg(target_os = "linux")]
            {
                self.asks = None;
            }
        }
        self.clear_state(window, cx);
    }

    pub(super) fn leave_thread(&mut self, window: &mut Window, cx: &mut App) {
        {
            self.sync_page(false, cx);
            self.follow = self.follow.wrapping_add(1);
            if self.agent.is_none() {
                self.page.close();
            }
            #[cfg(target_os = "linux")]
            {
                self.asks = None;
            }
        }
        self.clear_state(window, cx);
    }

    fn clear_state(&mut self, window: &mut Window, cx: &mut App) {
        self.note = None;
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

const HINT: &str = "Type an address and press Enter.";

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

    pub(super) fn render_browser(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(owner) = self.held_elsewhere(cx) {
            return self.render_held(&owner, cx);
        }
        if self.browser.agent.is_some() {
            return self.render_driven(cx);
        }
        let note = self.browser.note.clone().map(|note| {
            div()
                .id("browser-note")
                .ui_observe_as(Facts {
                    role: Role::Label,
                    ..Facts::button(note.clone())
                })
                .type_caption(cx)
                .text_color(cx.theme().danger)
                .child(note)
        });
        let page = self.browser.page.entity_cloned();
        v_flex()
            .id("browser")
            .ui_container()
            .size_full()
            .gap_sm(cx)
            .p(px(space(SpaceStep::Sm, cx)))
            .child(self.address_row(cx))
            .children(note)
            .child(match page {
                Some(page) => div().flex_1().min_h_0().child(page).into_any_element(),
                None => crate::design::Empty::new(
                    "browser-hint",
                    "No page open.",
                    HINT,
                    kg_kit::icons::IconName::Globe,
                )
                .into_any_element(),
            })
            .into_any_element()
    }

    fn render_held(&self, owner: &ThreadId, cx: &mut Context<Self>) -> AnyElement {
        let thread = self
            .record(owner, cx)
            .map_or_else(|| owner.to_string(), |thread| thread.title.clone());
        let text =
            format!("Thread {thread} is driving the browser. Stop its agent there to use it here.");
        v_flex()
            .id("browser")
            .ui_container()
            .size_full()
            .p(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .id("browser-held")
                    .ui_observe_as(Facts {
                        role: Role::Label,
                        ..Facts::button(text.clone())
                    })
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(text),
            )
            .into_any_element()
    }

    fn render_driven(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(agent) = &self.browser.agent else {
            return div().into_any_element();
        };
        let thread = self
            .record(&agent.thread, cx)
            .map_or_else(|| agent.thread.to_string(), |thread| thread.title.clone());
        let url = self.live_url(cx);
        let row = v_flex()
            .id("browser-driven")
            .flex_none()
            .gap(px(space(SpaceStep::Xs, cx)))
            .px(px(space(SpaceStep::Sm, cx)))
            .pt(px(space(SpaceStep::Sm, cx)))
            .track_focus(&self.browser.driven_focus)
            .tab_stop(true)
            // The thread takes the width it has, so its name is not cut short.
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .child(self.browser_nav(cx))
                    .child(
                        div()
                            .id("browser-driven-thread")
                            .ui_container()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("Driven by {thread}")),
                    )
                    .child(self.clear_button(cx))
                    .child(self.external_button(cx)),
            )
            // The address keeps a line of its own under the name, with the one control that gives
            // the page back at its end: the words it needs fit here and not beside the name.
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .child(
                        div()
                            .id("browser-driven-url")
                            .ui_container()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .type_caption(cx)
                            .text_color(cx.theme().muted_foreground)
                            .child(url.clone()),
                    )
                    .when(secure(&url), |line| line.child(Self::secure_mark(cx)))
                    .child(
                        div().flex_none().child(
                            crate::design::Button::secondary("browser-take-back", "Take back page")
                                .tooltip("Take the page back from this thread")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.stop_agent(window, cx)),
                                ),
                        ),
                    ),
            );
        let page = self.browser.page.entity_cloned();
        v_flex()
            .id("browser")
            .ui_container()
            .size_full()
            .min_h_0()
            .child(row)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(px(space(SpaceStep::Sm, cx)))
                    .pb(px(space(SpaceStep::Sm, cx)))
                    .child(
                        div()
                            .id("browser-page")
                            .size_full()
                            .children(page)
                            .ui_observe_as(Facts {
                                role: Role::Unknown,
                                ..Facts::button("Browser page")
                            }),
                    )
                    .into_any_element(),
            )
            .into_any_element()
    }

    // A terminal link opened in the Browser tab. A link that is not a web address, or a page that
    // cannot open, goes to the system browser. Other schemes are ignored.
    pub(crate) fn open_link(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        let url = match link_target(link, true) {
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
        let Ok(page) = self.browser.page_for(&url, window, cx) else {
            cx.open_url(link);
            return;
        };
        self.browser.page.open(page.clone());
        self.open_browser(window, cx);
        self.follow_address(page, cx);
        cx.notify();
    }
    fn open_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.browser.address.read(cx).value().to_string();
        match page_url(&typed) {
            Some(url) => {
                self.browser.note = None;
                if let Some(page) = self.browser.page.entity_cloned() {
                    page.read(cx).arm();
                }
                self.browser.open(&url, window, cx);
                if self.browser.note.is_none()
                    && let Some(page) = self.browser.page.entity_cloned()
                {
                    self.follow_address(page, cx);
                }
            }
            None => {
                self.browser.note = Some("Type a web address, such as example.com.".into());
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
