use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, Context, DismissEvent, ElementId, Focusable as _, Role, Window};
use kg_core::Workspace;
use kg_domain::{Op, SurfaceOp};

use super::tabs::NewTerminal;
use super::{BUILT_IN, Fill, Tab, ToggleDetails};
use crate::kagan::Kagan;
use crate::kagan::controls::control;
use crate::ui_registry::Facts;
impl Kagan {
    pub(in crate::kagan) fn thread_visible(&self, cx: &App) -> bool {
        self.shown_thread(cx).is_some() && !self.shows_archived() && self.screen.page().is_none()
    }

    // The page is the thread's own, so the drawer and its tabs have something to say. A review is
    // its thread's page too: its file list and preview share the drawer.
    pub(in crate::kagan) fn shows_a_thread(&self, cx: &App) -> bool {
        matches!(
            self.screen.current(),
            crate::kagan::screen::Center::Work(_) | crate::kagan::screen::Center::Review(_)
        ) && self.shown_thread(cx).is_some()
    }

    // The drawer belongs to a thread: it is drawn beside that thread's page and leaves every page
    // that is not one, while a waiting question keeps its own door open there. A plugin's center
    // page and its right panel are one experience (390), so a plugin page stays out of the list.
    pub(in crate::kagan) fn has_right_content(&self, cx: &App) -> bool {
        self.waiting_count(cx) > 0
            || self.shows_a_thread(cx)
            || (!self.on_a_page()
                && (!self.right.slots.is_empty() || !self.right.panels.is_empty()))
    }

    fn on_a_page(&self) -> bool {
        matches!(
            self.screen.current(),
            crate::kagan::screen::Center::Archived(_)
                | crate::kagan::screen::Center::Skills(_)
                | crate::kagan::screen::Center::Project(_)
                | crate::kagan::screen::Center::Automations(_)
                | crate::kagan::screen::Center::Design(_)
                | crate::kagan::screen::Center::Settings
        )
    }
    /// Whether the `+N` gate has a panel door to offer, even when every tab fits.
    pub(in crate::kagan) fn right_panel_door(&self, cx: &App) -> bool {
        self.closed_right_panels().next().is_some()
            || self.can_open_browser(cx)
            || self.can_open_terminal(cx)
    }

    /// Where the keyboard lands when no tab has a header: the gate, or the panels door.
    pub(in crate::kagan) fn door_focus(&self, cx: &App) -> gpui_kit::FocusHandle {
        if self.right_panel_door(cx) {
            self.right.overflow_focus.clone()
        } else {
            self.right.toggle_focus.clone()
        }
    }

    pub(in crate::kagan) fn open_right_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.right.menu.is_some() {
            return;
        }
        let items: Vec<_> = self
            .closed_right_panels()
            .map(|item| (item.plugin.clone(), item.id.clone(), item.title.clone()))
            .collect();
        let (browser, terminal) = (self.can_open_browser(cx), self.can_open_terminal(cx));
        if items.is_empty() && !browser && !terminal {
            return;
        }
        let kagan = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let open =
                |id: &'static str,
                 title: &'static str,
                 add: fn(&mut Kagan, &mut Window, &mut Context<Kagan>)| {
                    let kagan = kagan.clone();
                    PopupMenuItem::element(move |_, _| {
                        control(
                            id,
                            Facts {
                                role: Role::MenuItem,
                                ..Facts::button(title)
                            },
                            title,
                        )
                    })
                    .on_click(move |_, window, cx| {
                        _ = kagan.update(cx, |this, cx| add(this, window, cx));
                    })
                };
            let menu = menu
                .when(browser, |menu| {
                    menu.item(open("right-add-browser", "Browser", Kagan::open_browser))
                })
                .when(terminal, |menu| {
                    menu.item(open(
                        "right-add-terminal",
                        "Terminal",
                        |this, window, cx| {
                            this.new_terminal(&NewTerminal, window, cx);
                        },
                    ))
                });
            items.into_iter().fold(menu, |menu, (plugin, id, title)| {
                let item_id = format!("right-add-{}-{id}", plugin.0);
                menu.item(
                    PopupMenuItem::element(move |_, _| {
                        control(
                            ElementId::Name(item_id.clone().into()),
                            Facts {
                                role: Role::MenuItem,
                                ..Facts::button(title.clone())
                            },
                            title.clone(),
                        )
                    })
                    .on_click(move |_, _, cx| {
                        Workspace::dispatch(
                            Op::Surface(SurfaceOp::Open {
                                plugin: plugin.clone(),
                                id: id.clone(),
                            }),
                            cx,
                        )
                        .detach();
                    }),
                )
            })
        });
        let dismiss = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, _, cx| {
            this.right.menu = None;
            cx.notify();
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.right.menu = Some((menu, dismiss));
        cx.notify();
    }
}

impl Kagan {
    // Every tab the row draws, in its order, with the name it goes by. The `+N` menu reads this,
    // so a tab that the strip cannot fit keeps its whole label.
    pub(in crate::kagan) fn right_tab_titles(&self, cx: &App) -> Vec<(Tab, String)> {
        let mut tabs = Vec::new();
        for (tab, title) in BUILT_IN {
            if tab.available(self, cx) {
                tabs.push((tab, title.to_owned()));
            }
        }
        for slot in &self.right.slots {
            tabs.push((Tab::Plugin(slot.id.clone()), slot.title.clone()));
        }
        if self.shows_a_thread(cx) {
            if self.tabs.browser {
                tabs.push((Tab::Browser, "Browser".to_owned()));
            }
            for number in self.tabs.numbers() {
                tabs.push((Tab::Terminal(number), format!("Terminal {number}")));
            }
            if self.tabs.preview.is_some() {
                tabs.push((Tab::Preview, "Preview".to_owned()));
            }
        }
        tabs
    }

    pub(in crate::kagan) fn open_right_overflow(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.right.overflow_menu.is_some() {
            return;
        }
        let tabs = self.right_tab_titles(cx);
        let panel = self.closed_right_panels().next().is_some()
            || self.can_open_browser(cx)
            || self.can_open_terminal(cx);
        if tabs.is_empty() && !panel {
            return;
        }
        let kagan = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let menu = tabs.into_iter().fold(menu, |menu, (tab, title)| {
                let id = format!("right-tab-all-{}", tab.id());
                let kagan = kagan.clone();
                menu.item(
                    PopupMenuItem::element(move |_, _| {
                        control(
                            ElementId::Name(id.clone().into()),
                            Facts {
                                role: Role::MenuItem,
                                ..Facts::button(title.clone())
                            },
                            title.clone(),
                        )
                    })
                    .on_click(move |_, window, cx| {
                        let tab = tab.clone();
                        _ = kagan.update(cx, |this, cx| {
                            this.select_right_tab(tab, cx);
                            this.focus_right_tab(window, cx);
                        });
                    }),
                )
            });
            let open = kagan.clone();
            menu.when(panel, |menu| {
                menu.item(
                    PopupMenuItem::element(|_, _| {
                        control(
                            "right-tab-add",
                            Facts {
                                role: Role::MenuItem,
                                ..Facts::button("Open a panel…")
                            },
                            "Open a panel…",
                        )
                    })
                    .on_click(move |_, window, cx| {
                        _ = open.update(cx, |this, cx| {
                            this.right.overflow_menu = None;
                            this.open_right_menu(window, cx);
                        });
                    }),
                )
            })
        });
        let dismiss = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, _, cx| {
            this.right.overflow_menu = None;
            cx.notify();
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.right.overflow_menu = Some((menu, dismiss));
        cx.notify();
    }
}

impl Kagan {
    // Full screen gives the drawer the window and takes the page away; pressing again gives the
    // page back. It is window state, not a preference.
    pub(in crate::kagan) fn toggle_fill(&mut self, cx: &mut Context<Self>) {
        self.right.fill = match self.right.fill {
            Fill::Column => Fill::Window,
            Fill::Window => Fill::Column,
        };
        cx.notify();
    }

    pub(in crate::kagan) fn toggle_details_action(
        &mut self,
        action: &ToggleDetails,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.flip_slot_details(&action.panel);
        cx.notify();
    }
}
