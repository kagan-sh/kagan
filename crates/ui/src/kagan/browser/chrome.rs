use gpui::prelude::FluentBuilder as _;

use super::Kagan;
use {
    crate::kagan::controls::{control, menu_popup},
    crate::theme::{SpaceStep, space},
    crate::ui_observe::UiObserveExt as _,
    crate::ui_registry::Facts,
    crate::web_page::WebPage,
    gpui::{
        AnyElement, App, Context, DismissEvent, Entity, Focusable as _, InteractiveElement as _,
        IntoElement, ParentElement as _, Role, Styled as _, Window, div, px,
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
        let Some(generation) = self.browser.follow_page(&page) else {
            return;
        };
        let Some(key) = self.browser.session_for(&page) else {
            return;
        };
        let mut anchor = self.browser.address.read(cx).value().to_string();
        cx.spawn(async move |this, cx| {
            const POLLS: u8 = 20;
            const WAIT: Duration = Duration::from_millis(500);
            for _ in 0..POLLS {
                let step = this.update_in(cx, |this, window, cx| {
                    let shown = this.shown_thread(cx);
                    let url = page.read(cx).url(cx);
                    let current = this.browser.address.read(cx).value().to_string();
                    let focused = this
                        .browser
                        .address
                        .read(cx)
                        .focus_handle(cx)
                        .contains_focused(window, cx);
                    let session = this.browser.session_mut_for(&key)?;
                    if session.follow != generation {
                        return None;
                    }
                    if url.is_empty() {
                        return Some(None);
                    }
                    let tab_id = session.tabs.tab_id_for_page(&page)?;
                    let mut changed = false;
                    let active = session.tabs.active_id();
                    if let Some(tab) = session.tabs.find_mut(tab_id)
                        && tab.url != url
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
                    let mine = key.is_shown(shown.as_ref());

                    let wrote = active == tab_id
                        && mine
                        && (!focused || current == anchor)
                        && current != url;
                    if wrote {
                        this.browser.address.update(cx, |address, cx| {
                            address.set_value(url.clone(), window, cx);
                        });
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                    Some(wrote.then_some(url))
                });
                match step {
                    Ok(None) | Err(_) => return,
                    Ok(Some(Some(url))) => anchor = url,
                    Ok(Some(None)) => {}
                }
                cx.background_executor().timer(WAIT).await;
            }
        })
        .detach();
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
        self.show_toast(
            super::super::toast::Toast::said("Browser data cleared.".to_owned()),
            cx,
        );
        self.follow_address(page.clone(), cx);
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
        super::page_url(&self.live_url(cx))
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

// The same wait and reply for any web view: the Browser's page, or a plugin web panel's.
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
    .map_err(|_| OpError::NotFound(super::agent::ENDED.into()))??;
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        let _ = sender.try_send(None); // The waiter may have stopped listening; then there is nothing to tell.
    })
    .detach();
    match receiver.recv().await {
        Ok(Some(text)) if !text.trim().is_empty() => Ok(text),
        Ok(Some(_)) | Err(_) => Err(OpError::Failed(super::snapshot::UNREADABLE.into())),
        Ok(None) => Err(OpError::Failed(
            "the page did not answer within 10 seconds".into(),
        )),
    }
}
