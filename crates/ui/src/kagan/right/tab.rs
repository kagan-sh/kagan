use crate::kagan::right::state::Tab;
use std::borrow::Cow;

use gpui::{AnyElement, App, Context, FocusHandle, Focusable as _, IntoElement, Window, div};
use kg_domain::{Op, TerminalOp, ThreadOp};

use crate::kagan::Kagan;
use crate::kagan::tabs::{self, CloseTab};

impl Tab {
    pub(in crate::kagan) fn id(&self) -> Cow<'_, str> {
        match self {
            Self::Questions => "needs-you".into(),
            Self::Changes => "changes".into(),
            Self::Details => "details".into(),
            Self::Browser => "browser".into(),
            Self::Terminal(number) => format!("terminal-{number}").into(),
            Self::Preview => "preview".into(),
            Self::Plugin(id) => id.as_str().into(),
        }
    }

    pub(in crate::kagan) fn closes(&self) -> bool {
        matches!(
            self,
            Self::Browser | Self::Terminal(_) | Self::Preview | Self::Plugin(_)
        )
    }

    pub(in crate::kagan) fn available(&self, kagan: &Kagan, cx: &App) -> bool {
        match self {
            Self::Questions => kagan.pane_count(cx) > 0,
            Self::Changes | Self::Details => kagan.shows_a_thread(cx),
            Self::Browser => kagan.tabs.browser && kagan.shows_a_thread(cx),
            Self::Preview => kagan.tabs.preview.is_some() && kagan.shows_a_thread(cx),
            Self::Terminal(number) => {
                kagan.tabs.view(*number).is_some() && kagan.shows_a_thread(cx)
            }
            Self::Plugin(id) => kagan.right.slots.iter().any(|slot| slot.id == *id),
        }
    }

    pub(in crate::kagan) fn focus(
        &self,
        kagan: &mut Kagan,
        window: &mut Window,
        cx: &mut Context<Kagan>,
    ) {
        let focus = match self {
            Self::Browser => {
                #[cfg(feature = "desktop")]
                {
                    let shown = kagan.shown_thread(cx);
                    kagan.browser.focus(shown.as_ref(), window, cx);
                    return;
                }
                #[cfg(not(feature = "desktop"))]
                {
                    None
                }
            }
            Self::Terminal(number) => kagan.tabs.view(*number).map(|view| view.focus_handle(cx)),
            Self::Preview => kagan
                .tabs
                .preview
                .as_ref()
                .map(crate::kagan::preview::state::Preview::focus_handle),
            Self::Plugin(id) => kagan
                .right
                .slots
                .iter()
                .find(|slot| slot.id == *id)
                .map(|slot| slot.focus.clone()),
            Self::Questions | Self::Changes | Self::Details => None,
        };
        window.focus(&focus.unwrap_or_else(|| kagan.door_focus(cx)), cx);
    }

    pub(in crate::kagan) fn header(&self, kagan: &Kagan) -> Option<FocusHandle> {
        kagan.right.tab_focus(self).cloned()
    }
}

impl Kagan {
    pub(in crate::kagan) fn focus_right_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = selected_tab(self, cx) else {
            return window.focus(&self.door_focus(cx), cx);
        };
        tab.focus(self, window, cx);
    }

    // The section key and the panel overlay land on the shown tab's own header.
    pub(in crate::kagan) fn focus_right_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let handle = selected_tab(self, cx)
            .filter(|tab| {
                !(self.screen.drawn(crate::kagan::screen::state::Side::Right)
                    && !self.panes.right
                    && matches!(tab, Tab::Terminal(_)))
            })
            .and_then(|tab| tab.header(self))
            .unwrap_or_else(|| self.door_focus(cx));
        window.focus(&handle, cx);
    }

    pub(in crate::kagan) fn default_right_tab(&self, cx: &App) -> Option<Tab> {
        if self.pane_count(cx) > 0 {
            return Some(Tab::Questions);
        }
        if self.thread_visible(cx) {
            // A thread with nothing to look at opens on Details: an empty or non-git Changes tab
            // is a dead end, and only a read with files in it earns the first tab.
            let nothing_to_show =
                self.changes.key == self.shown_key(cx) && self.changes.total_files() == 0;
            return Some(if nothing_to_show {
                Tab::Details
            } else {
                Tab::Changes
            });
        }
        self.right
            .slots
            .first()
            .map(|slot| Tab::Plugin(slot.id.clone()))
    }

    pub(in crate::kagan) fn select_right_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.right.tab.as_ref() == Some(&tab) {
            return;
        }
        match &tab {
            Tab::Changes => self.load_changes(cx),
            Tab::Details => self.load_details(cx),
            _ => {}
        }
        self.right.tab = Some(tab);
        self.hide_browser(cx);
        self.supersede_surface();
        cx.notify();
    }
}

pub(in crate::kagan) fn selected_tab(kagan: &Kagan, cx: &App) -> Option<Tab> {
    let want = kagan
        .right
        .tab
        .clone()
        .or_else(|| kagan.default_right_tab(cx))?;
    if want.available(kagan, cx) {
        Some(want)
    } else {
        kagan.default_right_tab(cx)
    }
}

pub(super) fn right_tab(
    tab: &Tab,
    title: &str,
    selected: Option<&Tab>,
    focus: gpui::FocusHandle,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let id = match tab {
        Tab::Browser => "right-tab-browser".to_owned(),
        Tab::Terminal(number) => format!("right-tab-terminal-{number}"),
        Tab::Preview => "right-tab-preview".to_owned(),
        Tab::Questions | Tab::Changes | Tab::Details | Tab::Plugin(_) => {
            return div().into_any_element();
        }
    };
    let close: CloseTab = match tab {
        Tab::Browser => (
            "right-tab-close-browser".into(),
            Box::new(close_browser_tab),
        ),
        Tab::Terminal(number) => {
            let number = *number;
            (
                format!("right-tab-close-terminal-{number}").into(),
                Box::new(move |this, _, cx| {
                    close_terminal_tab(this, number, cx);
                }),
            )
        }
        Tab::Preview => (
            "right-tab-close-preview".into(),
            Box::new(Kagan::close_preview),
        ),
        Tab::Questions | Tab::Changes | Tab::Details | Tab::Plugin(_) => {
            unreachable!("right tabs are browser, terminal and preview")
        }
    };
    let select = tab.clone();
    tabs::tab(
        id,
        title.to_owned(),
        selected == Some(tab),
        move |this, window, cx| this.show_right_tab(select.clone(), window, cx),
        Some(close),
        Some(focus),
        cx,
    )
}

#[cfg(feature = "desktop")]
fn close_browser_tab(this: &mut Kagan, window: &mut Window, cx: &mut Context<Kagan>) {
    this.tabs.browser = false;
    this.hide_browser(cx);
    let shown = this.shown_thread(cx);
    this.browser.close(shown.as_ref(), window, cx);
    if this.right.tab == Some(Tab::Browser) {
        this.right.tab = this.default_right_tab(cx);
    }
    this.focus_right_tab(window, cx);
    cx.notify();
}

#[cfg(not(feature = "desktop"))]
fn close_browser_tab(_: &mut Kagan, _: &mut Window, _: &mut Context<Kagan>) {}

fn close_terminal_tab(this: &mut Kagan, number: u32, cx: &mut Context<Kagan>) {
    let Some(id) = this.shown_thread(cx) else {
        return;
    };
    this.run_then(
        Op::Thread(ThreadOp::Terminal(TerminalOp::Close { id, number })),
        cx,
        |this, result, window, cx| {
            if result.is_ok() {
                this.sync_tabs(window, cx);
                this.focus_right_tab(window, cx);
            }
        },
    );
}
