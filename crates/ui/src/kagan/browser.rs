use super::Kagan;
use crate::kagan::browser::state::ThreadBrowser;
#[cfg(target_os = "linux")]
use gpui::Task;
use gpui::{App, Context, Entity, Window};
use kg_domain::ThreadId;
#[cfg(target_os = "linux")]
use std::time::Duration;

use crate::web_page::WebPage;

pub(super) mod links {
    use super::Kagan;
    use crate::design::{SpaceStep, space};
    use crate::kagan::browser::state::LinkMenu;
    use crate::kagan::chat::view::{ChatRequest, ChatView};
    use crate::kagan::controls::{control, menu_item};
    use crate::ui_registry::Facts;
    use gpui::{
        Anchor, AnyElement, App, ClickEvent, Context, DismissEvent, Edges, Focusable as _,
        InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point, Role,
        StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, anchored, deferred, div,
        px,
    };
    use kg_kit::base::TextView;
    use kg_kit::component::menu::{PopupMenu, PopupMenuItem};
    use std::path::PathBuf;
    pub(crate) fn chat_links(view: TextView, chat: &WeakEntity<ChatView>) -> TextView {
        let chat = chat.clone();
        view.on_link_click(move |url, event, _, cx| {
            if event.is_secondary() && file_link_path(url).is_none() {
                return false;
            }
            let request = ChatRequest::Link {
                url: url.clone(),
                event: event.clone(),
            };
            chat.update(cx, |_, cx| cx.emit(request)).is_ok()
        })
    }
    pub(super) fn file_link_path(link: &str) -> Option<PathBuf> {
        let url = url::Url::parse(link).ok()?;
        if url.scheme() != "file" {
            return None;
        }
        if url
            .host_str()
            .is_some_and(|host| !host.is_empty() && !host.eq_ignore_ascii_case("localhost"))
        {
            return None;
        }
        url.to_file_path().ok()
    }
    pub(in crate::kagan) fn layer(kagan: &Kagan, cx: &App) -> Option<AnyElement> {
        let link = kagan.link_menu.as_ref()?;
        let popup = div()
            .id("chat-file-menu-layer")
            .absolute()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(control(
                "chat-file-menu",
                Facts {
                    role: Role::Menu,
                    ..Facts::button("File link")
                },
                link.menu.clone(),
            ));
        Some(
            div()
                .absolute()
                .inset_0()
                .child(deferred(
                    anchored()
                        .position(link.at)
                        .anchor(Anchor::TopLeft)
                        .snap_to_window_with_margin(Edges::all(px(space(SpaceStep::Sm, cx))))
                        .child(popup),
                ))
                .into_any_element(),
        )
    }
    fn reveal_label() -> &'static str {
        if cfg!(target_os = "macos") {
            "Reveal in Finder"
        } else if cfg!(target_os = "windows") {
            "Show in Explorer"
        } else {
            "Show in File Manager"
        }
    }
    impl Kagan {
        pub(in crate::kagan) fn activate_chat_link(
            &mut self,
            link: &str,
            event: &ClickEvent,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if let Some(path) = file_link_path(link) {
                if event.is_secondary() {
                    let at = event.mouse_position().unwrap_or_default();
                    self.open_file_link_menu(path, at, window, cx);
                } else {
                    self.open_file_link(&path, window, cx);
                }
                return;
            }
            let in_tab = self.prefs.read(cx).chat_links_in_browser;
            self.open_link(link, in_tab, window, cx);
        }
        fn open_file_link(
            &mut self,
            path: &std::path::Path,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if kg_core::preview_supports(path) {
                self.show_preview(None, path.display().to_string(), window, cx);
            } else {
                cx.open_with_system(path);
            }
        }
        fn open_file_link_menu(
            &mut self,
            path: PathBuf,
            at: Point<Pixels>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let previewable = kg_core::preview_supports(&path);
            let kagan = cx.entity().downgrade();
            let default = path.clone();
            let reveal = path.clone();
            let copied = path.display().to_string();
            let preview = path;
            let menu = PopupMenu::build(window, cx, move |menu, _, _| {
                let menu = if previewable {
                    let kagan = kagan.clone();
                    let preview = preview.display().to_string();
                    menu.item(
                        PopupMenuItem::element(|_, _| {
                            menu_item("chat-file-open-preview", "Open in Preview")
                        })
                        .on_click(move |_, window, cx| {
                            let preview = preview.clone();
                            _ = kagan.update(cx, |this, cx| {
                                this.show_preview(None, preview, window, cx);
                            });
                        }),
                    )
                } else {
                    menu
                };
                menu.item(
                    PopupMenuItem::element(|_, _| {
                        menu_item("chat-file-open-default", "Open with Default App")
                    })
                    .on_click(move |_, _, cx| cx.open_with_system(&default)),
                )
                .item(
                    PopupMenuItem::element(|_, _| menu_item("chat-file-reveal", reveal_label()))
                        .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                )
                .item(
                    PopupMenuItem::element(|_, _| menu_item("chat-file-copy-path", "Copy Path"))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.clone()));
                        }),
                )
            });
            let dismiss = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, _, cx| {
                this.link_menu = None;
                cx.notify();
            });
            menu.read(cx).focus_handle(cx).focus(window, cx);
            self.link_menu = Some(LinkMenu {
                menu,
                at,
                _dismiss: dismiss,
            });
            cx.notify();
        }
    }
}
mod page {
    use crate::web_page::WebPage;
    use gpui::{Entity, EntityId};
    #[derive(Default)]
    pub(in crate::kagan) enum BrowserPage {
        #[default]
        Closed,
        Open(Entity<WebPage>),
        #[cfg(test)]
        Fake(EntityId),
    }
    impl BrowserPage {
        pub(super) fn entity(&self) -> Option<&Entity<WebPage>> {
            match self {
                Self::Closed => None,
                Self::Open(page) => Some(page),
                #[cfg(test)]
                Self::Fake(_) => None,
            }
        }
        pub(super) fn entity_cloned(&self) -> Option<Entity<WebPage>> {
            self.entity().cloned()
        }
        pub(super) fn id(&self) -> Option<EntityId> {
            match self {
                Self::Closed => None,
                Self::Open(page) => Some(page.entity_id()),
                #[cfg(test)]
                Self::Fake(id) => Some(*id),
            }
        }
        pub(super) fn open(&mut self, page: Entity<WebPage>) {
            *self = Self::Open(page);
        }
        pub(super) fn take(&mut self) -> Option<Entity<WebPage>> {
            match std::mem::replace(self, Self::Closed) {
                Self::Open(page) => Some(page),
                Self::Closed => None,
                #[cfg(test)]
                Self::Fake(_) => None,
            }
        }
        pub(super) fn restore(&mut self, previous: Option<Entity<WebPage>>) {
            *self = match previous {
                Some(page) => Self::Open(page),
                None => Self::Closed,
            };
        }
    }
}
mod store {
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
}
mod strip {
    use super::Kagan;
    use crate::design::{Button, IconButton, SpaceStep, radius, space};
    use crate::kagan::controls::control;
    use crate::kagan::tabs::{self, CloseTab};
    use crate::theme::TypeScale as _;
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::{
        AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
        StatefulInteractiveElement as _, Styled as _, div, px,
    };
    use kg_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
    const PASSKEY_TEXT: &str = "Passkeys may not work here. Continue in your system browser.";
    pub(super) fn tab_strip(kagan: &Kagan, cx: &mut Context<Kagan>) -> AnyElement {
        let session = kagan.shown_browser(cx);
        let active = session.tabs.active_id();
        let entries: Vec<(u32, String)> = session
            .tabs
            .tabs()
            .iter()
            .map(|tab| (tab.id, tab.label()))
            .collect();
        let mut strip = h_flex()
            .id("browser-tabs")
            .ui_container()
            .role(Role::TabList)
            .flex_none()
            .h(px(crate::theme::row_height(cx)))
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .overflow_hidden();
        for (id, title) in entries {
            let close: CloseTab = (
                format!("browser-tab-close-{id}").into(),
                Box::new(move |this, window, cx| {
                    this.close_browser_tab(id, window, cx);
                }),
            );
            strip = strip.child(tabs::tab(
                format!("browser-tab-{id}"),
                title,
                id == active,
                move |this, window, cx| {
                    this.select_browser_tab(id, window, cx);
                },
                Some(close),
                None,
                cx,
            ));
        }
        strip
            .child(
                div()
                    .id("browser-tab-add")
                    .flex_shrink_0()
                    .ui_observe_as(Facts::button("New tab"))
                    .child(
                        IconButton::new("browser-tab-add-button", IconName::Plus, "New tab")
                            .tooltip("New tab")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_browser_tab(window, cx);
                                this.focus_browser_address(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
    pub(super) fn passkey_banner(kagan: &Kagan, cx: &mut Context<Kagan>) -> Option<AnyElement> {
        if !kagan.shown_browser(cx).displayed_tab().passkey_blocked {
            return None;
        }
        let off = kagan.external_url(cx).is_none();
        let mut continue_button =
            Button::secondary("browser-passkey-continue", "Continue in System Browser")
                .fill()
                .on_click(cx.listener(|this, _, _, cx| this.open_in_browser(cx)));
        if off {
            continue_button = continue_button.disabled("No page to open");
        }
        Some(
            v_flex()
                .id("browser-passkey")
                .ui_container()
                .flex_none()
                .w_full()
                .gap(px(space(SpaceStep::Xs, cx)))
                .px(px(space(SpaceStep::Sm, cx)))
                .py(px(space(SpaceStep::Xs, cx)))
                .rounded(px(radius(cx)))
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(space(SpaceStep::Xs, cx)))
                        .child(
                            div()
                                .id("browser-passkey-text")
                                .ui_observe_as(Facts::label("Passkey", PASSKEY_TEXT))
                                .flex_1()
                                .min_w_0()
                                .type_caption(cx)
                                .text_color(cx.theme().foreground)
                                .child(PASSKEY_TEXT),
                        )
                        .child(control(
                            "browser-passkey-dismiss",
                            Facts::button("Dismiss"),
                            IconButton::new(
                                "browser-passkey-dismiss-button",
                                IconName::Close,
                                "Dismiss",
                            )
                            .tooltip("Dismiss")
                            .on_click(
                                cx.listener(|this, _, _, cx| this.dismiss_browser_passkey(cx)),
                            ),
                        )),
                )
                .child(continue_button)
                .into_any_element(),
        )
    }
}
mod tab {
    use super::page::BrowserPage;
    use crate::web_page::WebPage;
    #[cfg(target_os = "linux")]
    use gpui::Task;
    use gpui::{Entity, EntityId};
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
    pub(super) enum LinkTab {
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
}
mod tabs_ops {
    use super::tab::LinkTab;
    use super::{BrowserTab, Kagan};
    use crate::kagan::browser::state::ThreadBrowser;
    use crate::web_page::{BrowserEvent, WebPage};
    use gpui::{App, AppContext as _, Context, Entity, EntityId, Focusable as _, Window};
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
        pub(super) fn new_browser_tab(
            &mut self,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> u32 {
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
}
mod view {
    use super::{Kagan, secure, strip};
    use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, space};
    use crate::ui_observe::UiObserveExt as _;
    use crate::ui_registry::Facts;
    use gpui::prelude::FluentBuilder as _;
    use gpui::{
        AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
        Styled as _, div, px,
    };
    use kg_kit::component::ActiveTheme as _;
    use kg_kit::component::h_flex;
    use kg_kit::component::v_flex;
    const HINT: &str = "Type an address and press Enter.";
    impl Kagan {
        pub(in crate::kagan) fn render_browser(&self, cx: &mut Context<Self>) -> AnyElement {
            if self.browser_driven(cx) {
                return self.render_driven(cx);
            }
            let session = self.shown_browser(cx);
            let note = session.tabs.active().note.clone().map(|note| {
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
            let page = session.tabs.active_page_cloned();
            let banner = strip::passkey_banner(self, cx);
            v_flex()
                .id("browser")
                .ui_container()
                .size_full()
                .gap_sm(cx)
                .p(px(space(SpaceStep::Sm, cx)))
                .child(strip::tab_strip(self, cx))
                .child(self.address_row(cx))
                .children(banner)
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
        fn render_driven(&self, cx: &mut Context<Self>) -> AnyElement {
            let session = self.shown_browser(cx);
            let Some(agent) = &session.agent else {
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
                                crate::design::Button::secondary(
                                    "browser-take-back",
                                    "Take back page",
                                )
                                .tooltip("Take the page back from this thread")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.stop_agent(window, cx)),
                                ),
                            ),
                        ),
                );
            let page = self.shown_browser(cx).displayed_page_cloned();
            let banner = strip::passkey_banner(self, cx)
                .map(|banner| div().px(px(space(SpaceStep::Sm, cx))).child(banner));
            v_flex()
                .id("browser")
                .ui_container()
                .size_full()
                .min_h_0()
                .child(
                    div()
                        .px(px(space(SpaceStep::Sm, cx)))
                        .pt(px(space(SpaceStep::Sm, cx)))
                        .child(strip::tab_strip(self, cx)),
                )
                .child(row)
                .children(banner)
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
    }
}

use crate::kagan::browser::address::{LinkTarget, is_web, link_target, page_url};
use page::BrowserPage;
use tab::BrowserTab;

pub(crate) mod act {
    use kg_domain::{DropSide, PageAction};
    pub(super) const FILE_REFUSAL: &str = "a page cannot choose a file; the person uploads it";
    const KEYS: &str = "press enter, escape, tab, space, backspace, delete, up, down, left, right, home, end, pageup, pagedown, or one printable character";
    const HEAD: &str = r#"(() => {
  try {
    const store = window[Symbol.for("kagan.browser")];
    const refs = store && store.refs ? store.refs : [];
    const missing = (ref) => ({ ok: false, code: "not-found", message: "ref " + ref + " is not on the page; take a fresh snapshot" });
    const refuse = (message) => ({ ok: false, code: "invalid", message: message });
    const ok = () => ({ ok: true, url: location.href, title: document.title || "" });
    const send = (element, type, options) => element.dispatchEvent(new (window.PointerEvent || MouseEvent)(type, options));
    const change = (element) => {
      element.dispatchEvent(new Event("input", { bubbles: true }));
      element.dispatchEvent(new Event("change", { bubbles: true }));
    };
    const put = (element, value) => {
      const tag = element.tagName.toLowerCase();
      const proto = tag === "textarea" ? HTMLTextAreaElement.prototype : tag === "input" ? HTMLInputElement.prototype : null;
      const setter = proto && Object.getOwnPropertyDescriptor(proto, "value");
      if (setter && setter.set) setter.set.call(element, value); else element.value = value;
    };
    const file = (element) => element.tagName === "INPUT" && (element.getAttribute("type") || "").toLowerCase() === "file";
"#;
    const TAIL: &str = r#"
  } catch (error) {
    return { ok: false, code: "failed", message: String(error && error.message || error) };
  }
})()"#;
    const TEXT_TAIL: &str = r#"
  } catch (error) {
    return { ok: false, code: "failed", message: "the page refused the text" };
  }
})()"#;
    fn finish(body: &str) -> String {
        format!("{HEAD}{body}{TAIL}").replace("__FILE__", &quoted(FILE_REFUSAL))
    }
    fn finish_text(body: &str) -> String {
        format!("{HEAD}{body}{TEXT_TAIL}").replace("__FILE__", &quoted(FILE_REFUSAL))
    }
    fn quoted(text: &str) -> String {
        serde_json::Value::String(text.to_owned()).to_string()
    }
    pub(crate) fn script(action: &PageAction<'_>) -> Result<String, String> {
        Ok(match action {
            PageAction::Click { ref_id } => click(*ref_id),
            PageAction::Hover { ref_id } => hover(*ref_id),
            PageAction::Fill { ref_id, text } => fill(*ref_id, text),
            PageAction::Type { text } => type_text(text),
            PageAction::Press { key } => press(key)?,
            PageAction::Select { ref_id, option } => select(*ref_id, option),
            PageAction::Scroll { dy } => scroll(*dy),
        })
    }
    pub(super) fn click(ref_id: u32) -> String {
        let body = r#"
    const ref = __REF__;
    const element = refs[ref - 1];
    if (!element || !element.isConnected) return missing(ref);
    if (file(element)) return refuse(__FILE__);
    element.focus({ preventScroll: true });
    const options = { bubbles: true, cancelable: true, composed: true };
    send(element, "pointerdown", options);
    element.dispatchEvent(new MouseEvent("mousedown", options));
    send(element, "pointerup", options);
    element.dispatchEvent(new MouseEvent("mouseup", options));
    element.dispatchEvent(new MouseEvent("click", options));
    return ok();
"#
        .replace("__REF__", &ref_id.to_string());
        finish(&body)
    }
    pub(super) fn hover(ref_id: u32) -> String {
        let body = r#"
    const ref = __REF__;
    const element = refs[ref - 1];
    if (!element || !element.isConnected) return missing(ref);
    const rect = element.getBoundingClientRect();
    const x = rect.left + rect.width / 2;
    const y = rect.top + rect.height / 2;
    const options = { bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, screenX: x, screenY: y };
    const direct = { bubbles: false, cancelable: true, composed: true, clientX: x, clientY: y, screenX: x, screenY: y };
    send(element, "pointerover", options);
    send(element, "pointerenter", direct);
    send(element, "pointermove", options);
    element.dispatchEvent(new MouseEvent("mouseover", options));
    element.dispatchEvent(new MouseEvent("mouseenter", direct));
    element.dispatchEvent(new MouseEvent("mousemove", options));
    return ok();
"#
    .replace("__REF__", &ref_id.to_string());
        finish(&body)
    }
    pub(crate) fn drag(from_ref: u32, to_ref: u32, side: DropSide) -> String {
        let share = side.fraction().to_string();
        let body = r#"
    const from = __FROM__;
    const to = __TO__;
    const source = refs[from - 1];
    const target = refs[to - 1];
    if (!source || !source.isConnected) return missing(from);
    if (!target || !target.isConnected) return missing(to);
    if (file(source)) return refuse(__FILE__);
    const a = source.getBoundingClientRect();
    const b = target.getBoundingClientRect();
    const start = { x: a.left + a.width / 2, y: a.top + a.height / 2 };
    const end = { x: b.left + b.width / 2, y: b.top + b.height * __SHARE__ };
    const init = (x, y, buttons) => ({ bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, screenX: x, screenY: y, button: 0, buttons: buttons, pointerId: 1, pointerType: "mouse", isPrimary: true });
    const pointer = (element, type, x, y, buttons) => send(element, type, init(x, y, buttons));
    const mouse = (element, type, x, y, buttons) => element.dispatchEvent(new MouseEvent(type, init(x, y, buttons)));
    pointer(source, "pointerdown", start.x, start.y, 1);
    mouse(source, "mousedown", start.x, start.y, 1);
    for (const fraction of [0.25, 0.5, 0.75, 1]) {
      const x = start.x + (end.x - start.x) * fraction;
      const y = start.y + (end.y - start.y) * fraction;
      const element = fraction === 1 ? target : document.elementFromPoint(x, y) || target;
      pointer(element, "pointermove", x, y, 1);
      mouse(element, "mousemove", x, y, 1);
    }
    if (source.draggable) {
      const transfer = typeof DataTransfer === "function" ? new DataTransfer() : null;
      const dragged = (type, x, y) => new DragEvent(type, { bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, screenX: x, screenY: y, dataTransfer: transfer });
      source.dispatchEvent(dragged("dragstart", start.x, start.y));
      target.dispatchEvent(dragged("dragenter", end.x, end.y));
      target.dispatchEvent(dragged("dragover", end.x, end.y));
      target.dispatchEvent(dragged("drop", end.x, end.y));
      source.dispatchEvent(dragged("dragend", end.x, end.y));
    }
    pointer(target, "pointerup", end.x, end.y, 0);
    mouse(target, "mouseup", end.x, end.y, 0);
    return ok();
"#
    .replace("__FROM__", &from_ref.to_string())
    .replace("__TO__", &to_ref.to_string())
    .replace("__SHARE__", &share);
        finish(&body)
    }
    pub(super) fn fill(ref_id: u32, text: &str) -> String {
        let body = r#"
    const ref = __REF__;
    const element = refs[ref - 1];
    if (!element || !element.isConnected) return missing(ref);
    if (file(element)) return refuse(__FILE__);
    element.focus({ preventScroll: true });
    if (element.isContentEditable) {
      document.execCommand("insertText", false, __TEXT__);
    } else {
      put(element, __TEXT__);
      change(element);
    }
    return ok();
"#
        .replace("__REF__", &ref_id.to_string())
        .replace("__TEXT__", &quoted(text));
        finish_text(&body)
    }
    pub(super) fn type_text(text: &str) -> String {
        let body = r#"
    const element = document.activeElement;
    if (!element) return ok();
    const text = __TEXT__;
    if (element.isContentEditable || element.tagName === "INPUT" || element.tagName === "TEXTAREA") {
      element.focus({ preventScroll: true });
      if (!document.execCommand("insertText", false, text) && (element.tagName === "INPUT" || element.tagName === "TEXTAREA")) {
        put(element, String(element.value == null ? "" : element.value) + text);
        change(element);
      }
    }
    return ok();
"#
    .replace("__TEXT__", &quoted(text));
        finish_text(&body)
    }
    pub(super) fn press(key: &str) -> Result<String, String> {
        let typed = if key == " " { key } else { key.trim() };
        let lower = typed.to_ascii_lowercase();
        let (key, code, key_code) = match lower.as_str() {
            "enter" => ("Enter".to_owned(), "Enter".to_owned(), 13),
            "escape" => ("Escape".to_owned(), "Escape".to_owned(), 27),
            "tab" => ("Tab".to_owned(), "Tab".to_owned(), 9),
            "space" => (" ".to_owned(), "Space".to_owned(), 32),
            "backspace" => ("Backspace".to_owned(), "Backspace".to_owned(), 8),
            "delete" => ("Delete".to_owned(), "Delete".to_owned(), 46),
            "up" | "arrowup" => ("ArrowUp".to_owned(), "ArrowUp".to_owned(), 38),
            "down" | "arrowdown" => ("ArrowDown".to_owned(), "ArrowDown".to_owned(), 40),
            "left" | "arrowleft" => ("ArrowLeft".to_owned(), "ArrowLeft".to_owned(), 37),
            "right" | "arrowright" => ("ArrowRight".to_owned(), "ArrowRight".to_owned(), 39),
            "home" => ("Home".to_owned(), "Home".to_owned(), 36),
            "end" => ("End".to_owned(), "End".to_owned(), 35),
            "pageup" => ("PageUp".to_owned(), "PageUp".to_owned(), 33),
            "pagedown" => ("PageDown".to_owned(), "PageDown".to_owned(), 34),
            _ => {
                let mut chars = typed.chars();
                let (Some(ch), None) = (chars.next(), chars.next()) else {
                    return Err(format!("unknown key {typed}; {KEYS}"));
                };
                if ch.is_control() {
                    return Err(format!("unknown key {typed}; {KEYS}"));
                }
                let code = if ch.is_ascii_alphabetic() {
                    format!("Key{}", ch.to_ascii_uppercase())
                } else if ch.is_ascii_digit() {
                    format!("Digit{ch}")
                } else {
                    String::new()
                };
                let key_code = ch.to_uppercase().next().map_or(0, |upper| upper as u32);
                (ch.to_string(), code, key_code)
            }
        };
        let body = r#"
    const element = document.activeElement || document.body;
    if (!element) return ok();
    const options = { bubbles: true, cancelable: true, composed: true, key: __KEY__, code: __CODE__, keyCode: __KEYCODE__, which: __KEYCODE__ };
    const down = new KeyboardEvent("keydown", options);
    element.dispatchEvent(down);
    const pressed = new KeyboardEvent("keypress", options);
    element.dispatchEvent(pressed);
    element.dispatchEvent(new KeyboardEvent("keyup", options));
    if (!down.defaultPrevented && !pressed.defaultPrevented && __KEY__ === "Tab") {
      const focusable = Array.from(document.querySelectorAll("a[href],button,input:not([type=hidden]),select,textarea,[tabindex]:not([tabindex='-1']),[contenteditable]"))
        .filter((item) => item.getClientRects().length > 0 && !item.disabled);
      const next = focusable[(focusable.indexOf(element) + 1) % focusable.length];
      if (next) next.focus();
    }
    if (!down.defaultPrevented && !pressed.defaultPrevented && __KEY__ === "Enter") {
      const tag = element.tagName;
      const form = element.form || element.closest("form");
      if (tag === "BUTTON" || (tag === "INPUT" && /^(submit|button)$/i.test(element.type || ""))) {
        element.click();
      } else if (tag === "INPUT" && form) {
        const submit = form.querySelector("button[type=submit],input[type=submit],button:not([type])");
        // A submit button runs validation and the submit event; `requestSubmit` does the same;
        // `submit` skips both, and is the fallback for macOS 11 and 12, whose WebKit predates it.
        if (submit) submit.click();
        else if (form.requestSubmit) form.requestSubmit();
        else form.submit();
      }
    }
    return ok();
"#
    .replace("__KEY__", &quoted(&key))
    .replace("__CODE__", &quoted(&code))
    .replace("__KEYCODE__", &key_code.to_string());
        Ok(finish(&body))
    }
    pub(super) fn select(ref_id: u32, option: &str) -> String {
        let body = r#"
    const ref = __REF__;
    const element = refs[ref - 1];
    if (!element || !element.isConnected) return missing(ref);
    if (element.tagName !== "SELECT") return refuse("ref " + ref + " is not a select");
    const options = Array.from(element.options);
    const option = options.find((item) => item.value === __OPTION__ || (item.label || item.text) === __OPTION__);
    if (!option) {
      const labels = options.slice(0, 10).map((item) => item.label || item.text);
      return refuse("no option " + __OPTION__ + "; choose one of: " + labels.join(", "));
    }
    element.value = option.value;
    change(element);
    return ok();
"#
    .replace("__REF__", &ref_id.to_string())
    .replace("__OPTION__", &quoted(option));
        finish(&body)
    }
    pub(super) fn scroll(dy: f32) -> String {
        let dy = if dy.is_finite() {
            dy.to_string()
        } else {
            "0".to_owned()
        };
        let body = r#"
    window.scrollBy({ top: __DY__, left: 0, behavior: "instant" });
    return ok();
"#
        .replace("__DY__", &dy);
        finish(&body)
    }
    pub(super) fn wait_check(text: Option<&str>, selector: Option<&str>) -> String {
        let args = format!(
            "[{},{}]",
            text.map_or_else(|| "null".to_owned(), quoted),
            selector.map_or_else(|| "null".to_owned(), quoted)
        );
        r#"(() => {
  try {
    const [text, selector] = __ARGS__;
    let found = null;
    if (selector !== null) {
      try {
        found = document.querySelector(selector);
      } catch (error) {
        return { ok: false, code: "invalid", message: "invalid CSS selector " + JSON.stringify(selector) + ": " + String(error && error.message || error) };
      }
    }
    let ready = true;
    if (text !== null) {
      const body = (document.body && document.body.innerText) || "";
      if (!body.includes(text)) ready = false;
    }
    if (selector !== null && !found) ready = false;
    if (text === null && selector === null) {
      ready = false;
      if (document.readyState === "complete") {
        const key = Symbol.for("kagan.browser.wait");
        const state = window[key] || (window[key] = { frames: 0, scheduled: false });
        if (!state.scheduled) {
          state.scheduled = true;
          requestAnimationFrame(() => requestAnimationFrame(() => { state.frames = 2; }));
        }
        if (state.frames >= 2) {
          delete window[key];
          ready = true;
        }
      }
    }
    return { ok: true, url: location.href, title: document.title || "", ready };
  } catch (error) {
    return { ok: false, code: "failed", message: String(error && error.message || error) };
  }
})()"#
        .replace("__ARGS__", &args)
    }
    pub(super) fn console(clear: bool) -> String {
        r#"(() => {
  try {
    const store = window[Symbol.for("kagan.browser.console")];
    const entries = store && Array.isArray(store.entries) ? store.entries.slice() : [];
    if (__CLEAR__ && store && typeof store.clear === "function") store.clear();
    return { ok: true, entries };
  } catch (error) {
    return { ok: false, code: "failed", message: String(error && error.message || error) };
  }
})()"#
            .replace("__CLEAR__", if clear { "true" } else { "false" })
    }
    pub(super) const EVAL_MAX: usize = 64 * 1024;
    pub(super) const EVAL_TOO_LARGE: &str = "the result is over 64 KiB";
    pub(super) const EVAL_ASYNC: &str = "eval is synchronous and does not await promises; await the result or use a synchronous expression";
    pub(super) fn eval(js: &str) -> String {
        r#"(() => {
  try {
    const value = (0, eval)(__JS__);
    if (value && typeof value.then === "function") return { ok: false, code: "failed", message: __ASYNC__ };
    const json = JSON.stringify(value);
    const serialized = json === undefined ? "null" : json;
    if (serialized.length > __LIMIT__) return { ok: false, code: "too-large", message: __TOO_LARGE__ };
    return { ok: true, json: serialized };
  } catch (error) {
    const message = String(error && error.message || error);
    return { ok: false, code: "failed", message: message.length > 1000 ? message.slice(0, 1000) + "\u2026" : message };
  }
})()"#
        .replace("__LIMIT__", &EVAL_MAX.to_string())
        .replace("__TOO_LARGE__", &quoted(EVAL_TOO_LARGE))
        .replace("__ASYNC__", &quoted(EVAL_ASYNC))
        .replace("__JS__", &quoted(js))
    }
    #[cfg(test)]
    mod tests;
}
pub(crate) mod agent {
    use super::snapshot::{INFO, SNAPSHOT, parse_info, parse_snapshot};
    use crate::kagan::browser::agent::session::{
        ENDED, NEEDS_WINDOW, WAIT, on_window, require_page, target_tab, touch, typed_url,
        wait_for_load,
    };
    use crate::kagan::browser::state::{Agent, ThreadBrowser};
    use crate::ui_driver::png;
    use gpui::{AnyWindowHandle, AppContext as _, AsyncApp, Context, Entity, Window};
    use kg_domain::{BrowserOp, BrowserView, OpError, OpResult, ThreadId};
    use std::path::{Path, PathBuf};
    use std::time::{Instant, SystemTime, UNIX_EPOCH};
    mod drive {
        use super::{CaptureTarget, open_in_session};
        use crate::kagan::Kagan;
        use crate::kagan::browser::agent::session::{
            ENDED, IDLE_ENDED, NO_SESSION, idle, target_tab,
        };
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
            pub(super) fn clear_page_state(
                &mut self,
                thread_id: &ThreadId,
                page: &Entity<WebPage>,
            ) {
                if let Some(session) = self.browser.sessions.get_mut(thread_id)
                    && let Some(index) = session.tabs.index_of_page(page)
                {
                    let tab = &mut session.tabs.tabs_mut()[index];
                    tab.passkey_blocked = false;
                    tab.note = None;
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
                    self.select_right_tab(crate::kagan::right::Tab::Browser, cx);
                    self.show_right_quiet(window, cx);
                }
            }
            fn show_right_quiet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
                if self.right_drawn() {
                    return;
                }
                if self.screen.review().is_none()
                    && self.room_panes(self.layout.left_open, true).right
                {
                    self.force_sidebar(false, true, window, cx);
                } else {
                    self.open_overlay(Side::Right, Activation::Quiet, window, cx);
                }
            }
        }
    }
    mod script {
        use crate::kagan::Kagan;
        use crate::kagan::browser::act;
        use crate::kagan::browser::agent::session::{ENDED, WAIT, require_page, touch};
        use crate::kagan::browser::snapshot::{parse_console, parse_eval, parse_info};
        use crate::web_page::WebPage;
        use gpui::{AnyWindowHandle, AsyncApp, Entity};
        use kg_domain::{BrowserOp, OpError, OpResult, ThreadId};
        use std::time::{Duration, Instant};
        const WAIT_MAX_MS: u64 = 30_000;
        const WAIT_POLL: Duration = Duration::from_millis(100);
        struct Wait<'a> {
            text: Option<&'a str>,
            selector: Option<&'a str>,
            timeout_ms: u64,
        }
        pub(super) async fn run(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            op: BrowserOp,
            cx: &mut AsyncApp,
        ) -> Result<OpResult, OpError> {
            match op {
                BrowserOp::Wait {
                    text,
                    selector,
                    timeout_ms,
                    tab,
                    thread_id,
                } => {
                    let condition = Wait {
                        text: text.as_deref(),
                        selector: selector.as_deref(),
                        timeout_ms,
                    };
                    wait(kagan, handle, &thread_id, tab, condition, cx).await
                }
                BrowserOp::Console {
                    clear,
                    tab,
                    thread_id,
                } => console(kagan, handle, &thread_id, tab, clear, cx).await,
                BrowserOp::Eval { js, tab, thread_id } => {
                    eval(kagan, handle, &thread_id, tab, &js, cx).await
                }
                _ => Err(OpError::Invalid(
                    "this browser verb does not inspect the page".into(),
                )),
            }
        }
        pub(super) fn bounded_timeout(timeout_ms: u64) -> Duration {
            Duration::from_millis(timeout_ms.min(WAIT_MAX_MS))
        }
        async fn wait(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            thread_id: &ThreadId,
            tab: Option<u32>,
            condition: Wait<'_>,
            cx: &mut AsyncApp,
        ) -> Result<OpResult, OpError> {
            let original = require_page(kagan, handle, thread_id, tab, cx)?.entity_id();
            let script = act::wait_check(condition.text, condition.selector);
            let timeout = bounded_timeout(condition.timeout_ms);
            let deadline = Instant::now() + timeout;
            loop {
                let page = match require_page(kagan, handle, thread_id, tab, cx) {
                    Ok(page) if page.entity_id() == original => page,
                    _ => return Err(OpError::NotFound(ENDED.into())),
                };
                let remaining = deadline.saturating_duration_since(Instant::now());
                let ready = match evaluate(
                    thread_id,
                    &page,
                    &script,
                    handle,
                    remaining.min(WAIT),
                    cx,
                )
                .await
                {
                    Ok(raw) => parse_info(&raw).map(|(_, _, ready)| ready),
                    Err(error) => Err(error),
                };
                match ready {
                    Ok(true) => {
                        touch(kagan, handle, thread_id, &page, cx)?;
                        return Ok(OpResult::Done);
                    }
                    Ok(false) | Err(OpError::Failed(_)) => {}
                    Err(error) => return Err(error),
                }
                let now = Instant::now();
                if now >= deadline {
                    return Err(OpError::Failed(format!(
                        "wait timed out after {} ms",
                        timeout.as_millis()
                    )));
                }
                let pause = WAIT_POLL.min(deadline.saturating_duration_since(now));
                cx.background_executor().timer(pause).await;
            }
        }
        async fn evaluate(
            thread_id: &ThreadId,
            page: &Entity<WebPage>,
            script: &str,
            handle: AnyWindowHandle,
            wait: Duration,
            cx: &mut AsyncApp,
        ) -> Result<String, OpError> {
            #[cfg(test)]
            if let Some(reply) = super::tests::run_fake_page_eval(thread_id, script, wait) {
                return reply;
            }
            #[cfg(not(test))]
            let _ = thread_id;
            crate::kagan::browser::evaluate::evaluate(page, script, handle, wait, cx).await
        }
        async fn console(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            thread_id: &ThreadId,
            tab: Option<u32>,
            clear: bool,
            cx: &mut AsyncApp,
        ) -> Result<OpResult, OpError> {
            let page = require_page(kagan, handle, thread_id, tab, cx)?;
            let script = act::console(clear);
            let raw = evaluate(thread_id, &page, &script, handle, WAIT, cx).await?;
            let entries = parse_console(&raw)?;
            touch(kagan, handle, thread_id, &page, cx)?;
            Ok(OpResult::BrowserConsole(entries))
        }
        async fn eval(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            thread_id: &ThreadId,
            tab: Option<u32>,
            js: &str,
            cx: &mut AsyncApp,
        ) -> Result<OpResult, OpError> {
            let page = require_page(kagan, handle, thread_id, tab, cx)?;
            let script = act::eval(js);
            let raw = evaluate(thread_id, &page, &script, handle, WAIT, cx).await?;
            let value = parse_eval(&raw)?;
            touch(kagan, handle, thread_id, &page, cx)?;
            Ok(OpResult::BrowserEval(value))
        }
    }
    mod tabs {
        use crate::kagan::Kagan;
        use crate::kagan::browser::agent::session::{on_window, typed_url, wait_for_load};
        use crate::kagan::browser::state::ThreadBrowser;
        use gpui::{AnyWindowHandle, AsyncApp, Entity};
        use kg_domain::{BrowserTabView, OpError, OpResult, ThreadId};
        use std::time::Instant;
        pub(super) fn list(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            thread_id: &ThreadId,
            cx: &mut AsyncApp,
        ) -> Result<OpResult, OpError> {
            let list = on_window(kagan, handle, cx, |kagan, window, cx| {
                let now = Instant::now();
                kagan.check_driver(thread_id, now, window, cx)?;
                let session = kagan.browser.session_mut(thread_id);
                if let Some(agent) = &mut session.agent {
                    agent.used = now;
                }
                Ok::<_, OpError>(views(session))
            })??;
            Ok(OpResult::BrowserTabs(list))
        }
        pub(super) async fn new(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            thread_id: &ThreadId,
            typed: Option<&str>,
            cx: &mut AsyncApp,
        ) -> Result<OpResult, OpError> {
            let url = typed.map(typed_url).transpose()?;
            let page = on_window(kagan, handle, cx, |kagan, window, cx| {
                let now = Instant::now();
                kagan.check_driver(thread_id, now, window, cx)?;
                let shown = kagan.shown_thread(cx).as_ref() == Some(thread_id);
                let (previous, id) = {
                    let session = kagan.browser.session_mut(thread_id);
                    let previous = session.tabs.active_id();
                    let id = session.tabs.push_new();
                    (previous, id)
                };
                if shown {
                    kagan.browser.menu = None;
                    kagan.sync_browser_address(window, cx);
                }
                if let Some(url) = &url {
                    let page = match kagan
                        .browser
                        .session_mut(thread_id)
                        .agent_page_for(id, url, window, cx)
                    {
                        Ok(page) => page,
                        Err(error) => {
                            let session = kagan.browser.session_mut(thread_id);
                            session.tabs.close(id);
                            session.tabs.select(previous);
                            if shown {
                                kagan.sync_browser_address(window, cx);
                            }
                            kagan.sync_browser(cx);
                            cx.notify();
                            return Err(OpError::Failed(error));
                        }
                    };
                    {
                        let session = kagan.browser.session_mut(thread_id);
                        if let Some(tab) = session.tabs.find_mut(id) {
                            tab.page.open(page.clone());
                            url.as_str().clone_into(&mut tab.url);
                            tab.note = None;
                            tab.passkey_blocked = false;
                        }
                        if let Some(agent) = &mut session.agent {
                            agent.used = now;
                            url.as_str().clone_into(&mut agent.url);
                        }
                    }
                    kagan.show_browser_for(thread_id, window, cx);
                    kagan.follow_address(page.clone(), cx);
                    kagan.sync_browser(cx);
                    cx.notify();
                    Ok(Some(page))
                } else {
                    {
                        let session = kagan.browser.session_mut(thread_id);
                        if let Some(agent) = &mut session.agent {
                            agent.used = now;
                            agent.url.clear();
                        }
                    }
                    kagan.show_browser_for(thread_id, window, cx);
                    kagan.sync_browser(cx);
                    cx.notify();
                    Ok(None)
                }
            })??;
            if let Some(page) = page {
                wait_for_load(kagan, handle, &page, cx).await;
            }
            Ok(OpResult::Done)
        }
        pub(super) fn select(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            thread_id: &ThreadId,
            tab: u32,
            cx: &mut AsyncApp,
        ) -> Result<OpResult, OpError> {
            on_window(kagan, handle, cx, |kagan, window, cx| {
                let now = Instant::now();
                kagan.check_driver(thread_id, now, window, cx)?;
                let shown = kagan.shown_thread(cx).as_ref() == Some(thread_id);
                if shown {
                    if !kagan.select_browser_tab(tab, window, cx) {
                        return Err(OpError::NotFound(format!("tab {tab} does not exist")));
                    }
                } else {
                    let session = kagan.browser.session_mut(thread_id);
                    if !session.tabs.select(tab) {
                        return Err(OpError::NotFound(format!("tab {tab} does not exist")));
                    }
                }
                {
                    let session = kagan.browser.session_mut(thread_id);
                    let url = session.tabs.active().url.clone();
                    if let Some(agent) = &mut session.agent {
                        agent.used = now;
                        agent.url = url;
                    }
                }
                kagan.show_browser_for(thread_id, window, cx);
                kagan.sync_browser(cx);
                cx.notify();
                Ok(OpResult::Done)
            })?
        }
        pub(super) fn close(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            thread_id: &ThreadId,
            tab: Option<u32>,
            cx: &mut AsyncApp,
        ) -> Result<OpResult, OpError> {
            on_window(kagan, handle, cx, |kagan, window, cx| {
                let now = Instant::now();
                kagan.check_driver(thread_id, now, window, cx)?;
                let shown = kagan.shown_thread(cx).as_ref() == Some(thread_id);
                let id = {
                    let session = kagan.browser.session_mut(thread_id);
                    tab.unwrap_or_else(|| session.tabs.active_id())
                };
                if shown {
                    if !kagan.close_browser_tab(id, window, cx) {
                        return Err(OpError::NotFound(format!("tab {id} does not exist")));
                    }
                } else {
                    let session = kagan.browser.session_mut(thread_id);
                    if session.tabs.index_of(id).is_none() {
                        return Err(OpError::NotFound(format!("tab {id} does not exist")));
                    }
                    let was_active = session.tabs.active_id() == id;
                    if was_active {
                        session.sync_page(false, cx);
                    }
                    session.tabs.close(id);
                }
                {
                    let session = kagan.browser.session_mut(thread_id);
                    let url = session.tabs.active().url.clone();
                    if let Some(agent) = &mut session.agent {
                        agent.used = now;
                        agent.url = url;
                    }
                }
                kagan.sync_browser(cx);
                cx.notify();
                Ok(OpResult::Done)
            })?
        }
        fn views(session: &ThreadBrowser) -> Vec<BrowserTabView> {
            let active = session.tabs.active_id();
            session
                .tabs
                .tabs()
                .iter()
                .map(|tab| BrowserTabView {
                    id: tab.id,
                    active: tab.id == active,
                    url: tab.url.clone(),
                    title: tab.label(),
                })
                .collect()
        }
    }
    use crate::kagan::Kagan;
    use crate::web_page::WebPage;
    pub(crate) async fn run(op: BrowserOp, cx: &mut AsyncApp) -> Result<OpResult, OpError> {
        let Some((handle, kagan)) = cx.update(|cx| crate::kagan::front(cx)) else {
            return Err(OpError::Failed(NEEDS_WINDOW.into()));
        };
        match op {
            BrowserOp::Open {
                url,
                tab,
                thread_id,
            } => open(&kagan, handle, &thread_id, tab, &url, cx).await,
            BrowserOp::Status { tab, thread_id } => {
                status(&kagan, handle, &thread_id, tab, cx).await
            }
            BrowserOp::Snapshot { tab, thread_id } => {
                snapshot(&kagan, handle, &thread_id, tab, cx).await
            }
            BrowserOp::Goto {
                url,
                tab,
                thread_id,
            } => goto(&kagan, handle, &thread_id, tab, &url, cx).await,
            BrowserOp::Back { tab, thread_id } => {
                history(&kagan, handle, &thread_id, tab, true, cx)
            }
            BrowserOp::Forward { tab, thread_id } => {
                history(&kagan, handle, &thread_id, tab, false, cx)
            }
            BrowserOp::Reload { tab, thread_id } => {
                reload(&kagan, handle, &thread_id, tab, cx).await
            }
            op @ (BrowserOp::Click { .. }
            | BrowserOp::Hover { .. }
            | BrowserOp::Fill { .. }
            | BrowserOp::Type { .. }
            | BrowserOp::Press { .. }
            | BrowserOp::Select { .. }
            | BrowserOp::Scroll { .. }) => act(&kagan, handle, op, cx).await,
            op @ (BrowserOp::Wait { .. } | BrowserOp::Console { .. } | BrowserOp::Eval { .. }) => {
                script::run(&kagan, handle, op, cx).await
            }
            BrowserOp::Screenshot {
                path,
                tab,
                thread_id,
            } => screenshot(&kagan, handle, &thread_id, tab, path, cx).await,
            BrowserOp::Close { thread_id } => close(&kagan, handle, &thread_id, cx),
            BrowserOp::Tabs { thread_id } => tabs::list(&kagan, handle, &thread_id, cx),
            BrowserOp::TabNew { url, thread_id } => {
                tabs::new(&kagan, handle, &thread_id, url.as_deref(), cx).await
            }
            BrowserOp::TabSelect { tab, thread_id } => {
                tabs::select(&kagan, handle, &thread_id, tab, cx)
            }
            BrowserOp::TabClose { tab, thread_id } => {
                tabs::close(&kagan, handle, &thread_id, tab, cx)
            }
        }
    }
    async fn open(
        kagan: &Entity<Kagan>,
        handle: AnyWindowHandle,
        thread_id: &ThreadId,
        tab: Option<u32>,
        typed: &str,
        cx: &mut AsyncApp,
    ) -> Result<OpResult, OpError> {
        let url = typed_url(typed)?;
        let page = on_window(kagan, handle, cx, |kagan, window, cx| {
            kagan.begin_open(thread_id, tab, &url, Instant::now(), window, cx)
        })??;
        wait_for_load(kagan, handle, &page, cx).await;
        Ok(OpResult::Browser(
            info_view(kagan, handle, thread_id, &page, cx).await?,
        ))
    }
    async fn status(
        kagan: &Entity<Kagan>,
        handle: AnyWindowHandle,
        thread_id: &ThreadId,
        tab: Option<u32>,
        cx: &mut AsyncApp,
    ) -> Result<OpResult, OpError> {
        let page = require_page(kagan, handle, thread_id, tab, cx)?;
        Ok(OpResult::Browser(
            info_view(kagan, handle, thread_id, &page, cx).await?,
        ))
    }
    async fn info_view(
        kagan: &Entity<Kagan>,
        handle: AnyWindowHandle,
        thread_id: &ThreadId,
        page: &Entity<WebPage>,
        cx: &mut AsyncApp,
    ) -> Result<BrowserView, OpError> {
        let text = crate::kagan::browser::evaluate::evaluate(page, INFO, handle, WAIT, cx).await?;
        let (url, title, _) = parse_info(&text)?;
        on_window(kagan, handle, cx, |kagan, _, cx| {
            kagan.view(thread_id, page, (url, title), cx)
        })?
    }
    async fn snapshot(
        kagan: &Entity<Kagan>,
        handle: AnyWindowHandle,
        thread_id: &ThreadId,
        tab: Option<u32>,
        cx: &mut AsyncApp,
    ) -> Result<OpResult, OpError> {
        let page = require_page(kagan, handle, thread_id, tab, cx)?;
        let text =
            crate::kagan::browser::evaluate::evaluate(&page, SNAPSHOT, handle, WAIT, cx).await?;
        let snapshot = parse_snapshot(&text)?;
        on_window(kagan, handle, cx, |kagan, _, cx| {
            kagan.touch(thread_id, &page, cx)?;
            Ok::<(), OpError>(())
        })??;
        Ok(OpResult::BrowserSnapshot(snapshot))
    }
    async fn goto(
        kagan: &Entity<Kagan>,
        handle: AnyWindowHandle,
        thread_id: &ThreadId,
        tab: Option<u32>,
        typed: &str,
        cx: &mut AsyncApp,
    ) -> Result<OpResult, OpError> {
        let url = typed_url(typed)?;
        let page = require_page(kagan, handle, thread_id, tab, cx)?;
        let url = url.as_str().to_owned();
        on_window(kagan, handle, cx, |kagan, _, cx| {
            page.read(cx).arm();
            page.update(cx, |page, cx| page.load_url(&url, cx));
            kagan.clear_page_state(thread_id, &page);
            kagan.follow_address(page.clone(), cx);
        })?;
        wait_for_load(kagan, handle, &page, cx).await;
        touch(kagan, handle, thread_id, &page, cx)?;
        Ok(OpResult::Done)
    }
    fn history(
        kagan: &Entity<Kagan>,
        handle: AnyWindowHandle,
        thread_id: &ThreadId,
        tab: Option<u32>,
        back: bool,
        cx: &mut AsyncApp,
    ) -> Result<OpResult, OpError> {
        let page = require_page(kagan, handle, thread_id, tab, cx)?;
        on_window(kagan, handle, cx, |kagan, _, cx| {
            page.read(cx).arm();
            let moved = if back {
                page.update(cx, |page, cx| page.back(cx))
            } else {
                page.update(cx, |page, cx| page.forward(cx))
            };
            if moved.is_ok() {
                kagan.clear_page_state(thread_id, &page);
                kagan.follow_address(page.clone(), cx);
            }
            moved.map_err(OpError::Failed)
        })??;
        Ok(OpResult::Done)
    }
    async fn reload(
        kagan: &Entity<Kagan>,
        handle: AnyWindowHandle,
        thread_id: &ThreadId,
        tab: Option<u32>,
        cx: &mut AsyncApp,
    ) -> Result<OpResult, OpError> {
        let page = require_page(kagan, handle, thread_id, tab, cx)?;
        on_window(kagan, handle, cx, |kagan, _, cx| {
            page.read(cx).arm();
            let moved = page.read(cx).reload(cx).map_err(OpError::Failed);
            if moved.is_ok() {
                kagan.clear_page_state(thread_id, &page);
                kagan.follow_address(page.clone(), cx);
            }
            moved
        })??;
        wait_for_load(kagan, handle, &page, cx).await;
        touch(kagan, handle, thread_id, &page, cx)?;
        Ok(OpResult::Done)
    }
    enum CaptureTarget {
        View(Entity<kg_webview::WebView>),
        #[cfg(test)]
        Fake(kg_webview::Image),
    }
    enum ShotPath {
        Explicit(PathBuf),
        Default(PathBuf),
    }
    async fn screenshot(
        kagan: &Entity<Kagan>,
        handle: AnyWindowHandle,
        thread_id: &ThreadId,
        tab: Option<u32>,
        path: Option<PathBuf>,
        cx: &mut AsyncApp,
    ) -> Result<OpResult, OpError> {
        cx.update_window(handle, |_, window, cx| {
            crate::ui_dispatch::render_frame(window, cx);
        })
        .map_err(|_| OpError::NotFound(ENDED.into()))?;
        let target = on_window(kagan, handle, cx, |kagan, window, cx| {
            kagan.capture_target(thread_id, tab, Instant::now(), window, cx)
        })??;
        let destination = match path {
            Some(path) => ShotPath::Explicit(path),
            None => ShotPath::Default(
                cx.update(|cx| crate::HostClient::global(cx).data_dir(cx))
                    .ok_or_else(|| {
                        OpError::Invalid(
                        "default browser screenshot paths over a remote host are not supported yet"
                            .into(),
                    )
                    })?,
            ),
        };
        let image = match target {
            CaptureTarget::View(view) => cx
                .update(|cx| view.read(cx).capture())
                .await
                .map_err(|error| OpError::Failed(error.to_string()))?,
            #[cfg(test)]
            CaptureTarget::Fake(image) => image,
        };
        let thread_id = thread_id.clone();
        let written = cx
            .background_spawn(async move {
                let path = match destination {
                    ShotPath::Explicit(path) => path,
                    ShotPath::Default(data_dir) => default_path(&data_dir, &thread_id)?,
                };
                png::write_png(&image, &path)?;
                Ok::<PathBuf, OpError>(path)
            })
            .await?;
        Ok(OpResult::Capture {
            path: written.display().to_string(),
            current: true,
        })
    }
    fn default_path(data_dir: &Path, thread_id: &ThreadId) -> Result<PathBuf, OpError> {
        let dir = data_dir.join("screenshots");
        kg_core::local::create_dir_all(&dir)?;
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| time.as_millis());
        let stem = format!("browser-{}-{millis}", thread_id.0);
        for index in 1..50 {
            let name = if index == 1 {
                format!("{stem}.png")
            } else {
                format!("{stem}-{index}.png")
            };
            let path = dir.join(name);
            if !path.exists() {
                return Ok(path);
            }
        }
        Err(OpError::Failed(
            "could not choose a screenshot file name".into(),
        ))
    }
    fn close(
        kagan: &Entity<Kagan>,
        handle: AnyWindowHandle,
        thread_id: &ThreadId,
        cx: &mut AsyncApp,
    ) -> Result<OpResult, OpError> {
        on_window(kagan, handle, cx, |kagan, window, cx| {
            kagan.check_driver(thread_id, Instant::now(), window, cx)?;
            kagan.end_agent(Some(thread_id), window, cx);
            kagan.sync_browser(cx);
            cx.notify();
            Ok::<(), OpError>(())
        })??;
        Ok(OpResult::Done)
    }
    async fn act(
        kagan: &Entity<Kagan>,
        handle: AnyWindowHandle,
        op: BrowserOp,
        cx: &mut AsyncApp,
    ) -> Result<OpResult, OpError> {
        let thread_id = op.thread();
        let page = require_page(kagan, handle, thread_id, op.tab(), cx)?;
        let action = op
            .action()
            .ok_or_else(|| OpError::Invalid("this browser verb does not act on the page".into()))?;
        let script = super::act::script(&action).map_err(OpError::Invalid)?;
        let text =
            crate::kagan::browser::evaluate::evaluate(&page, &script, handle, WAIT, cx).await?;
        parse_info(&text)?;
        touch(kagan, handle, thread_id, &page, cx)?;
        Ok(OpResult::Done)
    }
    const REUSES_NATIVE_PAGE: bool = cfg!(target_os = "linux");
    fn reuses_existing_page(reuses_native_page: bool, existing: bool) -> bool {
        reuses_native_page && existing
    }
    fn open_in_session(
        session: &mut ThreadBrowser,
        thread_id: &ThreadId,
        tab: Option<u32>,
        url: &url::Url,
        now: Instant,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) -> Result<Entity<WebPage>, OpError> {
        let active = session.tabs.active_id();
        let id = target_tab(session, tab)?;
        let Some(index) = session.tabs.index_of(id) else {
            return Err(OpError::NotFound(ENDED.into()));
        };
        let page = if session.agent.is_some() {
            let existing = session.tabs.tabs()[index].page.entity_cloned();
            let page = if let Some(page) = existing {
                page.read(cx).arm();
                page.update(cx, |page, cx| page.load_url(url.as_str(), cx));
                page
            } else {
                let page = session
                    .agent_page_for(id, url, window, cx)
                    .map_err(OpError::Failed)?;
                session.tabs.tabs_mut()[index].page.open(page.clone());
                page
            };
            let tab = &mut session.tabs.tabs_mut()[index];
            url.as_str().clone_into(&mut tab.url);
            tab.note = None;
            tab.passkey_blocked = false;
            if let Some(agent) = &mut session.agent {
                agent.used = now;
                if id == active {
                    url.as_str().clone_into(&mut agent.url);
                }
            }
            page
        } else {
            session.follow = session.follow.wrapping_add(1);
            let existing = session.tabs.tabs()[index].page.entity_cloned();
            let previous = if reuses_existing_page(REUSES_NATIVE_PAGE, existing.is_some()) {
                if let Some(page) = existing {
                    #[cfg(target_os = "linux")]
                    page.read(cx).reset_session(cx).map_err(OpError::Failed)?;
                    page.read(cx).arm();
                }
                None
            } else {
                session.sync_page(false, cx);
                session.tabs.tabs_mut()[index].page.take()
            };
            let page = match session.agent_page_for(id, url, window, cx) {
                Ok(page) => page,
                Err(error) => {
                    session.tabs.tabs_mut()[index].page.restore(previous);
                    return Err(OpError::Failed(error));
                }
            };
            {
                let tab = &mut session.tabs.tabs_mut()[index];
                tab.page.open(page.clone());
                url.as_str().clone_into(&mut tab.url);
                tab.note = None;
                tab.passkey_blocked = false;
            }
            session.agent = Some(Agent {
                thread: thread_id.clone(),
                url: session.tabs.active().url.clone(),
                used: now,
            });
            page
        };
        Ok(page)
    }
    pub(super) mod session {
        use crate::kagan::browser::address;
        use crate::{
            kagan::{Kagan, browser::state::ThreadBrowser},
            web_page::WebPage,
        };
        use gpui::{AnyWindowHandle, AppContext as _, AsyncApp, Context, Entity, Window};
        use kg_domain::{OpError, ThreadId};
        use std::time::{Duration, Instant};
        pub(super) const NEEDS_WINDOW: &str = "browser control needs a kagan window";
        pub(super) const NO_SESSION: &str = "no browser session; run kg browser open <url> first";
        pub(in crate::kagan::browser) const ENDED: &str = "the browser session ended";
        pub(super) const IDLE_ENDED: &str = "the browser session ended after 30 idle minutes";
        const BAD_URL: &str = "type a web address, such as example.com";
        const IDLE: Duration = Duration::from_mins(30);
        pub(super) const WAIT: Duration = Duration::from_secs(10);
        pub(super) fn typed_url(typed: &str) -> Result<url::Url, OpError> {
            address::page_url(typed).ok_or_else(|| OpError::Invalid(BAD_URL.into()))
        }
        pub(super) fn require_page(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            thread_id: &ThreadId,
            tab: Option<u32>,
            cx: &mut AsyncApp,
        ) -> Result<Entity<WebPage>, OpError> {
            on_window(kagan, handle, cx, |kagan, window, cx| {
                kagan.require(thread_id, tab, Instant::now(), window, cx)
            })?
        }
        pub(super) fn on_window<R>(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            cx: &mut AsyncApp,
            job: impl FnOnce(&mut Kagan, &mut Window, &mut Context<Kagan>) -> R,
        ) -> Result<R, OpError> {
            cx.update_window(handle, |_, window, cx| {
                kagan.update(cx, |kagan, cx| job(kagan, window, cx))
            })
            .map_err(|_| OpError::NotFound(ENDED.into()))
        }
        pub(super) async fn wait_for_load(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            page: &Entity<WebPage>,
            cx: &mut AsyncApp,
        ) {
            let Ok((signal, wait, epoch)) =
                on_window(kagan, handle, cx, |_, _, cx| page.read(cx).loading())
            else {
                return;
            };
            cx.spawn(async move |cx| {
                cx.background_executor().timer(WAIT).await;
                let _ = signal.try_send(epoch);
            })
            .detach();
            while let Ok(got) = wait.recv().await {
                if got == epoch {
                    return;
                }
            }
        }
        pub(super) fn touch(
            kagan: &Entity<Kagan>,
            handle: AnyWindowHandle,
            thread_id: &ThreadId,
            page: &Entity<WebPage>,
            cx: &mut AsyncApp,
        ) -> Result<(), OpError> {
            on_window(kagan, handle, cx, |kagan, _, cx| {
                kagan.touch(thread_id, page, cx)
            })?
        }
        pub(super) fn target_tab(
            session: &ThreadBrowser,
            tab: Option<u32>,
        ) -> Result<u32, OpError> {
            let id = tab.unwrap_or_else(|| session.tabs.active_id());
            if session.tabs.index_of(id).is_none() {
                return Err(OpError::NotFound(format!("tab {id} does not exist")));
            }
            Ok(id)
        }
        pub(super) fn idle(used: Instant, now: Instant) -> bool {
            now.saturating_duration_since(used) > IDLE
        }
    }
    #[cfg(test)]
    mod tests;
}
pub(crate) mod chrome {
    use super::Kagan;
    use crate::kagan::toast::state::Toast;
    use gpui::prelude::FluentBuilder as _;
    use {
        crate::kagan::controls::{control, menu_popup},
        crate::theme::{SpaceStep, space},
        crate::ui_observe::UiObserveExt as _,
        crate::ui_registry::Facts,
        crate::web_page::WebPage,
        gpui::{
            AnyElement, App, Context, DismissEvent, Entity, Focusable as _,
            InteractiveElement as _, IntoElement, ParentElement as _, Role, Styled as _, Window,
            div, px,
        },
        kg_kit::component::input::Input,
        kg_kit::component::menu::{PopupMenu, PopupMenuItem},
        kg_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex},
        kg_kit::icons::IconName,
        std::time::Duration,
    };
    #[derive(Clone, Copy)]
    enum Nav {
        Back,
        Forward,
        Reload,
    }
    impl Kagan {
        pub(super) fn browser_narrow(&self, cx: &App) -> bool {
            self.right_pane_width(cx) < crate::design::geometry::shell::BROWSER_ADDRESS_WIDE
        }
        pub(super) fn address_row(&self, cx: &mut Context<Self>) -> AnyElement {
            let typed = self.browser.address.read(cx).value().to_string();
            let mut field = Input::new(&self.browser.address).w_full();
            if super::secure(&typed) {
                field = field.prefix(Self::secure_mark(cx));
            }
            let row = h_flex()
                .id("browser-chrome")
                .w_full()
                .items_center()
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(self.browser_nav(cx))
                .child(div().flex_1().min_w_0().child(field));
            if self.browser_narrow(cx) {
                row.child(self.actions_button(cx)).into_any_element()
            } else {
                row.child(self.clear_button(cx))
                    .child(self.external_button(cx))
                    .into_any_element()
            }
        }
        fn actions_button(&self, cx: &mut Context<Self>) -> AnyElement {
            let menu = self.browser.menu.as_ref().map(|(menu, _)| menu.clone());
            div()
                .relative()
                .flex_shrink_0()
                .child(control(
                    "browser-actions",
                    Facts {
                        hint: Some("More browser actions".into()),
                        selected: Some(menu.is_some()),
                        ..Facts::button("More browser actions")
                    },
                    crate::design::IconButton::new(
                        "browser-actions-button",
                        IconName::Ellipsis,
                        "More browser actions",
                    )
                    .tooltip("More browser actions")
                    .when(menu.is_some(), crate::design::IconButton::selected)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_browser_menu(window, cx);
                    })),
                ))
                .when_some(menu, |wrap, menu| {
                    wrap.child(menu_popup(
                        &menu,
                        "browser-actions-layer",
                        "browser-actions-menu",
                        "More browser actions",
                    ))
                })
                .into_any_element()
        }
        fn open_browser_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if self.browser.menu.is_some() {
                return;
            }
            let external_off = self.external_url(cx).is_none();
            let clear_off = self.shown_browser(cx).tabs.first_page().is_none();
            let kagan = cx.entity().downgrade();
            let menu = PopupMenu::build(window, cx, move |menu, _, _| {
                let external = kagan.clone();
                let clear = kagan.clone();
                menu.item(
                    PopupMenuItem::element(move |_, _| {
                        action_item("browser-external", "Open in external browser", external_off)
                    })
                    .disabled(external_off)
                    .on_click(move |_, _, cx| {
                        _ = external.update(cx, Kagan::open_in_browser);
                    }),
                )
                .item(
                    PopupMenuItem::element(move |_, _| {
                        action_item("browser-clear", "Clear browser data", clear_off)
                    })
                    .disabled(clear_off)
                    .on_click(move |_, _, cx| {
                        _ = clear.update(cx, Kagan::clear_browser_data);
                    }),
                )
            });
            let dismiss = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, _, cx| {
                this.browser.menu = None;
                cx.notify();
            });
            menu.read(cx).focus_handle(cx).focus(window, cx);
            self.browser.menu = Some((menu, dismiss));
            cx.notify();
        }
        pub(super) fn browser_nav(&self, cx: &mut Context<Self>) -> AnyElement {
            let idle = self.shown_browser(cx).displayed_page().is_none();
            let mut row = h_flex()
                .flex_none()
                .gap(px(space(SpaceStep::Xs, cx)))
                .items_center();
            for (id, icon, label, nav) in [
                ("browser-back", IconName::ChevronLeft, "Back", Nav::Back),
                (
                    "browser-forward",
                    IconName::ChevronRight,
                    "Forward",
                    Nav::Forward,
                ),
                ("browser-reload", IconName::RotateCw, "Reload", Nav::Reload),
            ] {
                row = row.child(Self::nav_button(id, icon, label, nav, idle, cx));
            }
            row.into_any_element()
        }
        pub(super) fn external_button(&self, cx: &mut Context<Self>) -> AnyElement {
            let off = self.external_url(cx).is_none();
            let mut button = crate::design::IconButton::new(
                "browser-external-button",
                IconName::ExternalLink,
                "Open in external browser",
            )
            .tooltip("Open in external browser")
            .on_click(cx.listener(|this, _, _, cx| this.open_in_browser(cx)));
            if off {
                button = button.disabled("No page to open");
            }
            control(
                "browser-external",
                Facts {
                    disabled: off,
                    hint: Some("Open in external browser".into()),
                    ..Facts::button("Open in external browser")
                },
                button,
            )
            .into_any_element()
        }
        pub(super) fn clear_button(&self, cx: &mut Context<Self>) -> AnyElement {
            let off = self.shown_browser(cx).tabs.first_page().is_none();
            let mut button = crate::design::IconButton::new(
                "browser-clear-button",
                IconName::Trash,
                "Clear browser data",
            )
            .tooltip("Clear browser data")
            .on_click(cx.listener(|this, _, _, cx| this.clear_browser_data(cx)));
            if off {
                button = button.disabled("Open a page to clear browser data");
            }
            control(
                "browser-clear",
                Facts {
                    disabled: off,
                    hint: Some("Clear browser data".into()),
                    ..Facts::button("Clear browser data")
                },
                button,
            )
            .into_any_element()
        }
        pub(super) fn secure_mark(cx: &App) -> AnyElement {
            div()
                .id("browser-secure")
                .flex_none()
                .ui_observe_as(Facts {
                    role: gpui::Role::Label,
                    ..Facts::button("Secure")
                })
                .text_color(cx.theme().success)
                .child(
                    Icon::new(IconName::Lock)
                        .small()
                        .text_color(cx.theme().success),
                )
                .into_any_element()
        }
        pub(super) fn follow_address(&mut self, page: Entity<WebPage>, cx: &mut Context<Self>) {
            let id = page.entity_id();
            drop(page);
            self.sync_page_url(id, cx);
        }
        fn nav_button(
            id: &'static str,
            icon: IconName,
            label: &'static str,
            nav: Nav,
            disabled: bool,
            cx: &mut Context<Self>,
        ) -> AnyElement {
            let mut button = crate::design::IconButton::new(format!("button-{id}"), icon, label)
                .tooltip(label)
                .on_click(cx.listener(move |this, _, _, cx| this.step(nav, cx)));
            if disabled {
                button = button.disabled("No page loaded");
            }
            control(
                id,
                Facts {
                    disabled,
                    hint: Some(label.into()),
                    ..Facts::button(label)
                },
                button,
            )
            .into_any_element()
        }
        fn step(&mut self, nav: Nav, cx: &mut Context<Self>) {
            let Some(page) = self.shown_browser(cx).displayed_page_cloned() else {
                return;
            };
            page.read(cx).arm();
            let moved = match nav {
                Nav::Back => page.update(cx, |page, cx| page.back(cx)),
                Nav::Forward => page.update(cx, |page, cx| page.forward(cx)),
                Nav::Reload => page.read(cx).reload(cx),
            };
            let note = moved.err();
            let session = self.shown_browser_mut(cx);
            let tab_id = session.tabs.tab_id_for_page(&page);
            if let Some(tab) = tab_id.and_then(|id| session.tabs.find_mut(id)) {
                tab.note.clone_from(&note);
                if note.is_none() {
                    tab.passkey_blocked = false;
                }
            }
            if note.is_some() {
                cx.notify();
                return;
            }
            self.follow_address(page, cx);
        }
        pub(super) fn open_in_browser(&mut self, cx: &mut Context<Self>) {
            if let Some(url) = self.external_url(cx) {
                cx.open_url(url.as_str());
            }
        }
        fn clear_browser_data(&mut self, cx: &mut Context<Self>) {
            let page = self
                .shown_browser(cx)
                .displayed_page_cloned()
                .or_else(|| self.shown_browser(cx).tabs.first_page());
            let Some(page) = page else {
                return;
            };
            if let Err(error) = page.read(cx).clear_data(cx) {
                self.shown_browser_mut(cx).tabs.active_mut().note = Some(error);
                cx.notify();
                return;
            }
            self.shown_browser_mut(cx).tabs.active_mut().note = None;
            page.read(cx).arm();
            self.show_toast(Toast::said("Browser data cleared.".to_owned()), cx);
            self.follow_address(page, cx);
            cx.spawn(async move |this, cx| {
                const WIPE_SETTLE: Duration = Duration::from_secs(1);
                cx.background_executor().timer(WIPE_SETTLE).await;
                this.update(cx, |this, cx| {
                    let mut error = None;
                    for page in this.browser.pages() {
                        page.read(cx).arm();
                        if let Err(failure) = page.read(cx).reload(cx) {
                            error = Some(failure);
                        }
                    }
                    if let Some(error) = error {
                        this.shown_browser_mut(cx).tabs.active_mut().note = Some(error);
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        pub(super) fn live_url(&self, cx: &App) -> String {
            let session = self.shown_browser(cx);
            let page_url = session
                .displayed_page()
                .map(|page| page.read(cx).url(cx))
                .filter(|url| !url.is_empty());
            if let Some(url) = page_url {
                return url;
            }
            if let Some(agent) = &session.agent
                && !agent.url.is_empty()
            {
                return agent.url.clone();
            }
            self.browser.address.read(cx).value().to_string()
        }
        pub(super) fn external_url(&self, cx: &App) -> Option<url::Url> {
            crate::kagan::browser::address::page_url(&self.live_url(cx))
        }
    }
    fn action_item(id: &'static str, label: &'static str, disabled: bool) -> impl IntoElement {
        control(
            id,
            Facts {
                role: Role::MenuItem,
                disabled,
                hint: Some(label.into()),
                ..Facts::button(label)
            },
            label,
        )
    }
}
pub(crate) mod snapshot {
    use super::act;
    use kg_domain::{BrowserConsoleEntry, BrowserControl, BrowserSnapshot, OpError};
    use serde::Deserialize;
    pub(crate) const UNREADABLE: &str =
        "the page could not be read; take the page over or try again";
    const CONSOLE_ENTRIES_MAX: usize = 200;
    const CONSOLE_MESSAGE_MAX: usize = 2000;
    #[derive(Deserialize)]
    struct Wire {
        ok: bool,
        #[serde(default)]
        code: Option<String>,
        #[serde(default)]
        message: Option<String>,
        #[serde(default)]
        url: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        ready: bool,
        #[serde(default)]
        controls: Vec<WireControl>,
        #[serde(default)]
        text: String,
        #[serde(default)]
        truncated: bool,
        #[serde(default)]
        entries: Vec<BrowserConsoleEntry>,
        #[serde(default)]
        json: Option<String>,
    }
    #[derive(Deserialize)]
    struct WireControl {
        #[serde(rename = "ref")]
        ref_id: u32,
        role: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        value: Option<String>,
        #[serde(default)]
        secret: bool,
        #[serde(default)]
        focused: bool,
        #[serde(default)]
        disabled: bool,
        #[serde(default)]
        checked: Option<bool>,
    }
    fn wire(raw: &str) -> Result<Wire, OpError> {
        if raw.trim().is_empty() {
            return Err(OpError::Failed(UNREADABLE.into()));
        }
        serde_json::from_str(raw).map_err(|_| OpError::Failed(UNREADABLE.into()))
    }
    fn answered(raw: &str) -> Result<Wire, OpError> {
        let wire = wire(raw)?;
        if wire.ok {
            return Ok(wire);
        }
        let message = wire.message.unwrap_or_else(|| UNREADABLE.into());
        Err(match wire.code.as_deref() {
            Some("not-found") => OpError::NotFound(message),
            Some("invalid") => OpError::Invalid(message),
            _ => OpError::Failed(message),
        })
    }
    pub(crate) fn parse_info(raw: &str) -> Result<(String, String, bool), OpError> {
        let wire = answered(raw)?;
        Ok((wire.url, wire.title, wire.ready))
    }
    pub(crate) fn parse_snapshot(raw: &str) -> Result<BrowserSnapshot, OpError> {
        let wire = answered(raw)?;
        let controls = wire
            .controls
            .into_iter()
            .map(|control| {
                let password = control.secret || control.role == "password";
                BrowserControl {
                    ref_id: control.ref_id,
                    role: control.role,
                    name: control.name,
                    value: control.value.filter(|_| !password),
                    focused: control.focused,
                    disabled: control.disabled,
                    checked: control.checked,
                }
            })
            .collect();
        Ok(BrowserSnapshot {
            url: wire.url,
            title: wire.title,
            controls,
            text: wire.text,
            truncated: wire.truncated,
        })
    }
    pub(crate) fn parse_console(raw: &str) -> Result<Vec<BrowserConsoleEntry>, OpError> {
        let wire = answered(raw)?;
        let skip = wire.entries.len().saturating_sub(CONSOLE_ENTRIES_MAX);
        Ok(wire
            .entries
            .into_iter()
            .skip(skip)
            .map(|entry| BrowserConsoleEntry {
                level: entry.level,
                message: clip_message(&entry.message),
            })
            .collect())
    }
    fn clip_message(message: &str) -> String {
        if message.chars().count() <= CONSOLE_MESSAGE_MAX {
            return message.to_owned();
        }
        let mut text: String = message.chars().take(CONSOLE_MESSAGE_MAX).collect();
        text.push('\u{2026}');
        text
    }
    pub(crate) fn parse_eval(raw: &str) -> Result<serde_json::Value, OpError> {
        let wire = answered(raw)?;
        let json = wire
            .json
            .ok_or_else(|| OpError::Failed(UNREADABLE.into()))?;
        if json.len() > act::EVAL_MAX {
            return Err(OpError::Failed(act::EVAL_TOO_LARGE.into()));
        }
        serde_json::from_str(&json).map_err(|_| OpError::Failed(UNREADABLE.into()))
    }
    pub(super) const INFO: &str = r#"(() => {
  try {
    return { ok: true, url: location.href, title: document.title || "", ready: document.readyState === "complete" };
  } catch (error) {
    return { ok: false, code: "failed", message: String(error && error.message || error) };
  }
})()"#;
    pub(crate) const SNAPSHOT: &str = r#"(() => {
  const LIMIT = { controls: 300, name: 120, value: 200, text: 8192, json: 24576 };
  const clip = (text, limit) => {
    const flat = String(text == null ? "" : text).replace(/\s+/g, " ").trim();
    return flat.length > limit ? flat.slice(0, limit) + "\u2026" : flat;
  };
  const marker = (count) => "\u2026 " + count + " more controls not shown";
  const size = (value) => new TextEncoder().encode(JSON.stringify(value)).length;
  try {
    const store = window[Symbol.for("kagan.browser")] || (window[Symbol.for("kagan.browser")] = { refs: [] });
    const refs = [];
    store.refs = refs;
    const nameOf = (element) => {
      const aria = (element.getAttribute("aria-label") || "").trim();
      if (aria) return aria;
      const labelled = (element.getAttribute("aria-labelledby") || "").split(/\s+/).filter(Boolean)
        .map((id) => { const node = document.getElementById(id); return node ? (node.innerText || node.textContent || "") : ""; })
        .join(" ");
      if (labelled.trim()) return labelled;
      if (element.labels && element.labels.length) {
        const labels = Array.from(element.labels).map((label) => label.innerText || label.textContent || "").join(" ");
        if (labels.trim()) return labels;
      }
      for (const attribute of ["alt", "title", "placeholder"]) {
        const value = (element.getAttribute(attribute) || "").trim();
        if (value) return value;
      }
      return element.innerText || element.textContent || "";
    };
    const roleOf = (element) => {
      const explicit = (element.getAttribute("role") || "").trim();
      if (explicit) return explicit.split(/\s+/)[0];
      const tag = element.tagName.toLowerCase();
      if (tag === "a") return "link";
      if (tag === "button" || tag === "summary") return "button";
      if (tag === "select") return "combobox";
      if (tag === "textarea" || element.isContentEditable) return "textbox";
      if (tag === "iframe") return "iframe";
      if (/^h[1-6]$/.test(tag)) return "heading";
      if (tag === "input") {
        const type = (element.getAttribute("type") || "text").toLowerCase();
        const roles = { checkbox: "checkbox", radio: "radio", range: "slider", file: "file", password: "password", submit: "button", reset: "button", button: "button" };
        return roles[type] || "textbox";
      }
      return "generic";
    };
    // A password field is found by its input type, so an explicit role cannot make it readable.
    const secretOf = (element) =>
      element.tagName.toLowerCase() === "input" && (element.getAttribute("type") || "").toLowerCase() === "password";
    const valueOf = (element, role, secret) => {
      if (secret || role === "password" || role === "file") return null;
      const tag = element.tagName.toLowerCase();
      if (tag === "select") {
        const option = element.options[element.selectedIndex];
        return option ? clip(option.label || option.text || "", LIMIT.value) : null;
      }
      if (tag === "input") {
        const type = (element.type || "text").toLowerCase();
        if (type === "checkbox" || type === "radio") return null;
        return element.value == null ? null : clip(element.value, LIMIT.value);
      }
      if (tag === "textarea") return element.value == null ? null : clip(element.value, LIMIT.value);
      if (element.isContentEditable) return clip(element.innerText, LIMIT.value);
      return null;
    };
    const checkedOf = (element, role) => {
      const aria = element.getAttribute("aria-checked");
      if (aria === "true") return true;
      if (aria === "false") return false;
      if (role !== "checkbox" && role !== "radio" && role !== "switch") return null;
      return typeof element.checked === "boolean" ? element.checked : null;
    };
    const selector = "a[href],button,input,select,textarea,summary,iframe,[contenteditable],[tabindex],[role],h1,h2,h3,h4,h5,h6";
    const found = [];
    for (const element of document.querySelectorAll(selector)) {
      const tag = element.tagName.toLowerCase();
      if (tag === "input" && (element.getAttribute("type") || "").toLowerCase() === "hidden") continue;
      if (element.getAttribute("aria-hidden") === "true") continue;
      if (element.getClientRects().length === 0) continue;
      found.push(element);
    }
    let cut = Math.max(0, found.length - LIMIT.controls);
    const controls = found.slice(0, LIMIT.controls).map((element, index) => {
      const role = roleOf(element);
      const secret = secretOf(element);
      const name = clip(nameOf(element), LIMIT.name);
      refs.push(element);
      return {
        ref: index + 1,
        role,
        name: role === "iframe" ? name + " (not inspected)" : name,
        value: valueOf(element, role, secret),
        secret,
        focused: document.activeElement === element,
        disabled: Boolean(element.disabled) || element.getAttribute("aria-disabled") === "true",
        checked: checkedOf(element, role),
      };
    });
    const whole = String((document.body && document.body.innerText) || "").replace(/\s+/g, " ").trim();
    let text = whole.slice(0, LIMIT.text);
    const result = { ok: true, url: location.href, title: document.title || "", controls, text, truncated: cut > 0 || whole.length > LIMIT.text };
    let shortened = false;
    while (size(result) > LIMIT.json) {
      if (result.text.length > 0) {
        result.text = result.text.slice(0, Math.floor(result.text.length / 2));
        shortened = true;
      } else if (result.controls.length > 0) {
        result.controls.pop();
        cut += 1;
      } else {
        result.title = "";
        break;
      }
      result.truncated = true;
    }
    if (cut > 0 || shortened) {
      result.truncated = true;
      for (;;) {
        const suffix = cut > 0 ? marker(cut) : "\u2026 text cut at the size limit";
        const next = (result.text ? result.text + "\n" : "") + suffix;
        if (size({ ...result, text: next }) <= LIMIT.json) {
          result.text = next;
          break;
        }
        if (result.text.length > 0) {
          result.text = result.text.slice(0, Math.floor(result.text.length / 2));
        } else if (result.controls.length > 0) {
          result.controls.pop();
          cut += 1;
        } else {
          result.text = suffix;
          break;
        }
      }
    }
    return result;
  } catch (error) {
    return { ok: false, code: "failed", message: String(error && error.message || error) };
  }
})()"#;
    #[cfg(test)]
    mod tests;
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
        self.agent = Some(state::Agent {
            thread,
            url: url.to_owned(),
            used: std::time::Instant::now(),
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
            && crate::kagan::right::tab::selected_tab(self, cx) == Some(super::right::Tab::Browser)
    }

    pub(super) fn sync_browser(&mut self, cx: &mut App) {
        if self.browser.menu.is_some() && !self.browser_narrow(cx) {
            self.browser.menu = None;
        }
        let drawn =
            self.browser_drawn(cx) && !crate::web_page::window_covered(self.window.window_id(), cx);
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
            session.open_link(&url, window, cx)
        };
        let Some(page) = opened else {
            cx.open_url(link);
            return;
        };
        self.browser.menu = None;
        self.open_browser(window, cx);
        self.sync_browser(cx);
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

pub(crate) mod address {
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
        match (kg_domain::link_scheme(link), in_tab) {
            (kg_domain::LinkScheme::Web, true) => LinkTarget::Tab(url),
            (kg_domain::LinkScheme::Blocked, _) => LinkTarget::Blocked,
            _ => LinkTarget::System,
        }
    }
    pub(in crate::kagan) use crate::kagan::tabs::local_host;
    pub(in crate::kagan) fn page_url(typed: &str) -> Option<url::Url> {
        let typed = typed.trim();
        let text = if typed.contains("://") {
            typed.to_owned()
        } else if local_host(&format!("http://{typed}")).is_some() {
            format!("http://{typed}")
        } else {
            format!("https://{typed}")
        };
        url::Url::parse(&text)
            .ok()
            .filter(|url| is_web(url.as_str()))
    }
    pub(in crate::kagan) use crate::kagan::tabs::is_web;
}
pub(super) mod evaluate {
    use crate::kagan::browser::agent::session::ENDED;
    use crate::kagan::browser::snapshot::UNREADABLE;
    use crate::web_page::WebPage;
    use gpui::Entity;
    use std::time::Duration;
    pub(super) async fn evaluate(
        page: &Entity<WebPage>,
        script: &str,
        handle: gpui::AnyWindowHandle,
        wait: Duration,
        cx: &mut gpui::AsyncApp,
    ) -> Result<String, kg_domain::OpError> {
        let view = cx.update(|cx| page.read(cx).view().clone());
        evaluate_view(&view, script, handle, wait, cx).await
    }
    pub(crate) async fn evaluate_view(
        view: &Entity<kg_webview::WebView>,
        script: &str,
        handle: gpui::AnyWindowHandle,
        wait: Duration,
        cx: &mut gpui::AsyncApp,
    ) -> Result<String, kg_domain::OpError> {
        use gpui::AppContext as _;
        use kg_domain::OpError;
        let (sender, receiver) = async_channel::bounded::<Option<String>>(1);
        let reply = sender.clone();
        cx.update_window(handle, |_, _, cx| {
            crate::web_page::eval_script(view, script, reply, cx).map_err(OpError::Failed)
        })
        .map_err(|_| OpError::NotFound(ENDED.into()))??;
        cx.spawn(async move |cx| {
            cx.background_executor().timer(wait).await;
            let _ = sender.try_send(None);
        })
        .detach();
        match receiver.recv().await {
            Ok(Some(text)) if !text.trim().is_empty() => Ok(text),
            Ok(Some(_)) | Err(_) => Err(OpError::Failed(UNREADABLE.into())),
            Ok(None) => Err(OpError::Failed(
                "the page did not answer within 10 seconds".into(),
            )),
        }
    }
}
pub(super) mod state {
    use crate::kagan::browser::tab::BrowserTabs;
    use gpui::{Entity, FocusHandle, Subscription};
    use gpui::{Pixels, Point};
    use kg_domain::ThreadId;
    use kg_kit::component::{input::InputState, menu::PopupMenu};
    use std::{collections::HashMap, time::Instant};
    pub(in crate::kagan) struct Agent {
        pub(in crate::kagan) thread: ThreadId,
        pub(in crate::kagan) url: String,
        pub(in crate::kagan) used: Instant,
    }
    #[derive(Default)]
    pub(in crate::kagan) struct ThreadBrowser {
        pub(in crate::kagan) tabs: BrowserTabs,
        pub(in crate::kagan) agent: Option<Agent>,
        pub(in crate::kagan) follow: u64,
    }
    pub(in crate::kagan) struct Browser {
        pub(super) address: Entity<InputState>,
        #[cfg(test)]
        pub(in crate::kagan) shown: bool,
        #[cfg(test)]
        pub(in crate::kagan) active: Option<ThreadId>,
        pub(super) driven_focus: FocusHandle,
        pub(in crate::kagan) menu: Option<(Entity<PopupMenu>, Subscription)>,
        pub(super) _enter: Subscription,
        pub(in crate::kagan) sessions: HashMap<ThreadId, ThreadBrowser>,
        pub(in crate::kagan) scratch: ThreadBrowser,
        pub(super) clock: u64,
        pub(super) touched: HashMap<ThreadId, u64>,
    }
    pub(in crate::kagan) struct LinkMenu {
        pub(super) menu: Entity<PopupMenu>,
        pub(super) at: Point<Pixels>,
        pub(super) _dismiss: Subscription,
    }
}
#[cfg(test)]
mod tests;

/// How many links were sent to the Browser tab; the tests read it to tell the switch apart.
#[cfg(test)]
pub(crate) static TAB_OPENS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[cfg(test)]
mod link_tests {
    use crate::kagan::browser::address::{LinkTarget, link_target};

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
