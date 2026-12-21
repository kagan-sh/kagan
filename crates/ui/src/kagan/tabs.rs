use std::time::Duration;

use crate::HostClient;
use crate::theme::{FOCUS_WIDTH, SpaceStep, TypeScale as _, radius, space};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, actions, div, px,
};
use kg_core::Workspace;
use kg_domain::{Op, OpResult, SurfaceOp, TerminalOp, ThreadId, ThreadOp, WindowOp};
use kg_kit::component::{ActiveTheme as _, IconName, h_flex};

use super::controls::{control, dispatch, tip};
use super::right::{ActivatePanelHeader, Tab};
use super::throttle::Throttle;
use super::{Kagan, Shown, window};
use crate::terminal::{TerminalView, Typed};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

actions!(
    kagan,
    [
        NewTerminal,
        CloseTerminal,
        NextTerminal,
        PreviousTerminal,
        FocusTerminal,
        OpenLocalLink
    ]
);

pub(super) fn bind(cx: &mut App) {
    window::bind::<NextTerminal>(cx, WindowOp::NextTerminal);
    window::bind::<PreviousTerminal>(cx, WindowOp::PreviousTerminal);
    window::bind::<FocusTerminal>(cx, WindowOp::FocusTerminal);
    window::bind::<OpenLocalLink>(cx, WindowOp::OpenLocalLink);
}

pub(super) fn perform(op: WindowOp, cx: &mut App) {
    window::with_front(cx, |this, window, cx| match (op, this.tabs.local.clone()) {
        (WindowOp::OpenLocalLink, Some(link)) => cx.open_url(&link),
        (WindowOp::OpenLocalLink, None) => {
            this.say("This thread has not printed a local link.", cx);
        }
        (WindowOp::FocusTerminal, _) => this.focus_terminal(window, cx),
        _ => this.step_tab(op == WindowOp::NextTerminal, window, cx),
    });
}

const LINK_REFRESH: Duration = Duration::from_millis(100);

pub(super) struct Tabs {
    thread: Option<ThreadId>,
    views: Vec<(u32, Entity<TerminalView>, Subscription)>,
    pub(super) browser: bool,
    pub(super) preview: Option<super::preview::Preview>,
    local: Option<String>,
    looking: Option<Task<()>>,
    link_throttle: Throttle,
    #[cfg(all(test, unix))]
    pub(super) link_loads: usize,
}

impl Tabs {
    pub(super) fn new(thread: Option<ThreadId>) -> Self {
        Self {
            thread,
            views: Vec::new(),
            browser: false,
            preview: None,
            local: None,
            looking: None,
            link_throttle: Throttle::new(LINK_REFRESH),
            #[cfg(all(test, unix))]
            link_loads: 0,
        }
    }

    pub(super) fn set_font_size(&self, size: u8, cx: &mut App) {
        for (_, view, _) in &self.views {
            view.update(cx, |view, cx| view.set_font_size(size, cx));
        }
    }

    pub(super) fn numbers(&self) -> impl Iterator<Item = u32> + '_ {
        self.views.iter().map(|(number, ..)| *number)
    }

    pub(super) fn view(&self, number: u32) -> Option<&Entity<TerminalView>> {
        self.views
            .iter()
            .find(|(open, ..)| *open == number)
            .map(|(_, view, _)| view)
    }
}

impl Kagan {
    pub(super) fn sync_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let thread = self.screen.covered_thread(cx);
        self.switch_panel(thread.clone(), window, cx);
        if self.tabs.thread != thread {
            self.tabs = Tabs::new(thread.clone());
            self.browser.leave_thread(window, cx);
            self.tabs.browser = thread
                .as_ref()
                .is_some_and(|id| self.browser.has_session(id));
            self.sync_browser_address(window, cx);
            self.load_local_link(cx);
        }
        let Some(id) = thread else {
            return;
        };
        let numbers: Vec<u32> = Workspace::global(cx)
            .read(cx)
            .extras(&id)
            .into_iter()
            .map(|extra| extra.number)
            .collect();
        let held = self.tabs.views.iter().any(|(number, view, _)| {
            !numbers.contains(number) && view.focus_handle(cx).contains_focused(window, cx)
        });
        self.tabs
            .views
            .retain(|(number, ..)| numbers.contains(number));
        for number in &numbers {
            if self.tabs.view(*number).is_none() {
                let size = self.terminal_font_size;
                let view = cx.new(|cx| TerminalView::new(id.clone(), Some(*number), size, cx));
                let typed = cx.subscribe(&view, |this, _, _: &Typed, cx| this.typed(cx));
                self.tabs.views.push((*number, view, typed));
            }
        }
        if self.right.tab.as_ref().is_some_and(
            |shown| matches!(shown, Tab::Terminal(number) if !numbers.contains(number)),
        ) {
            self.right.tab = self.default_right_tab(cx);
        }
        if held {
            self.focus_right_tab(window, cx);
        }
    }

    pub(super) fn show_right_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        self.select_right_tab(tab, cx);
        if !self.right_drawn() {
            self.show_right(window, cx);
        }
        self.focus_right_tab(window, cx);
    }

    fn step_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let order: Vec<Option<u32>> = std::iter::once(None)
            .chain(self.tabs.numbers().map(Some))
            .collect();
        if self.shown_thread(cx).is_none() {
            self.say("Open a thread first.", cx);
            return;
        }
        if order.len() < 2 {
            self.say("This thread has no other terminal.", cx);
            return;
        }
        let shown = self.focused_terminal(window, cx);
        let at = order.iter().position(|at| *at == shown).unwrap_or(0);
        let next = if forward {
            (at + 1) % order.len()
        } else {
            (at + order.len() - 1) % order.len()
        };
        match order[next] {
            Some(number) => self.show_right_tab(Tab::Terminal(number), window, cx),
            None => self.focus_work(window, cx),
        }
    }

    pub(super) fn new_terminal(&mut self, _: &NewTerminal, _: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self.shown_open_thread(cx) else {
            self.say("Open a thread first.", cx);
            return;
        };
        self.run_then(
            Op::Thread(ThreadOp::Terminal(TerminalOp::New { id: thread.id })),
            cx,
            |this, result, window, cx| match result {
                Ok(OpResult::Terminals(opened)) => {
                    this.note = None;
                    this.sync_tabs(window, cx);
                    if let Some(extra) = opened.first() {
                        this.show_right_tab(Tab::Terminal(extra.number), window, cx);
                    }
                }
                Ok(_) => {}
                Err(error) => {
                    this.note = Some(format!("Could not open a terminal: {error}").into());
                    cx.notify();
                }
            },
        );
    }

    pub(super) fn close_terminal(
        &mut self,
        _: &CloseTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.focused_terminal(window, cx) {
            Some(number) => self.close_right_terminal(number, window, cx),
            None => self.say("This thread has no terminal to close.", cx),
        }
    }

    pub(super) fn right_holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.right.overflow_focus.is_focused(window)
            || self.right.add_focus.is_focused(window)
            || self.right.toggle_focus.is_focused(window)
            || self.right.header_holds_focus(window, cx)
            || self
                .browser
                .holds_focus(self.shown_thread(cx).as_ref(), window, cx)
            || self
                .tabs
                .preview
                .as_ref()
                .is_some_and(|preview| preview.holds_focus(window, cx))
            || self.focused_terminal(window, cx).is_some()
            || self
                .right
                .slots
                .iter()
                .any(|slot| slot.focus.contains_focused(window, cx))
    }

    fn focused_terminal(&self, window: &Window, cx: &App) -> Option<u32> {
        self.tabs
            .views
            .iter()
            .find(|(_, view, _)| view.focus_handle(cx).contains_focused(window, cx))
            .map(|(number, ..)| *number)
    }

    // The terminal key means the program's terminal in the center; a covering page or review closes
    // first, as a window key would.
    fn focus_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_pending_over_web_panel(window, cx) {
            return;
        }
        if self.in_settings() {
            self.leave_settings(window, cx);
        }
        if self.screen.review().is_some() {
            self.leave_review(window, cx);
        }
        if let Some(slot) = self.screen.page().cloned() {
            self.run_surface(
                SurfaceOp::Close {
                    plugin: slot.plugin,
                    id: slot.contribution,
                },
                window,
                cx,
            );
        }
        match self.screen.shown() {
            Shown::Thread(_) | Shown::Chat(_) => {
                self.note = None;
                self.focus_work(window, cx);
            }
            Shown::Nothing | Shown::Start(_) => {
                self.note = Some("Open a thread first.".into());
            }
        }
        cx.notify();
    }

    fn close_right_terminal(&mut self, number: u32, _: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.shown_thread(cx) else {
            return;
        };
        self.run_then(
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

    pub(super) fn can_open_browser(&self, cx: &App) -> bool {
        self.thread_visible(cx) && !self.tabs.browser
    }

    pub(super) fn can_open_terminal(&self, cx: &App) -> bool {
        self.shown_open_thread(cx).is_some()
    }

    pub(super) fn open_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.browser = true;
        self.shown_browser_mut(cx);
        self.sync_browser_address(window, cx);
        self.show_right_tab(Tab::Browser, window, cx);
    }

    fn close_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tabs.browser = false;
        self.hide_browser(cx);
        let shown = self.shown_thread(cx);
        self.browser.close(shown.as_ref(), window, cx);
        if self.right.tab == Some(Tab::Browser) {
            self.right.tab = self.default_right_tab(cx);
        }
        self.focus_right_tab(window, cx);
        cx.notify();
    }

    pub(super) fn right_tabs(
        &self,
        selected: Option<&Tab>,
        cx: &mut Context<Self>,
    ) -> Vec<(Tab, SharedString, AnyElement)> {
        let browser = self.tabs.browser.then(|| {
            let close: CloseTab = (
                "right-tab-close-browser".into(),
                Box::new(Kagan::close_browser),
            );
            let title = SharedString::from("Browser");
            (
                Tab::Browser,
                title.clone(),
                tab(
                    "right-tab-browser",
                    title,
                    selected == Some(&Tab::Browser),
                    |this, window, cx| this.show_right_tab(Tab::Browser, window, cx),
                    Some(close),
                    None,
                    cx,
                ),
            )
        });
        let terminals: Vec<(Tab, SharedString, AnyElement)> = self
            .tabs
            .numbers()
            .map(|number| {
                let id = Tab::Terminal(number).id().into_owned();
                let close: CloseTab = (
                    format!("right-tab-close-{id}").into(),
                    Box::new(move |this, window, cx| this.close_right_terminal(number, window, cx)),
                );
                let selected = selected == Some(&Tab::Terminal(number));
                let title = SharedString::from(format!("Terminal {number}"));
                (
                    Tab::Terminal(number),
                    title.clone(),
                    tab(
                        format!("right-tab-{id}"),
                        title,
                        selected,
                        move |this, window, cx| {
                            this.show_right_tab(Tab::Terminal(number), window, cx);
                        },
                        Some(close),
                        None,
                        cx,
                    ),
                )
            })
            .collect();
        let preview = self.tabs.preview.is_some().then(|| {
            let close: CloseTab = (
                "right-tab-close-preview".into(),
                Box::new(Kagan::close_preview),
            );
            let title = SharedString::from("Preview");
            (
                Tab::Preview,
                title.clone(),
                tab(
                    "right-tab-preview",
                    title,
                    selected == Some(&Tab::Preview),
                    |this, window, cx| this.show_right_tab(Tab::Preview, window, cx),
                    Some(close),
                    None,
                    cx,
                ),
            )
        });
        browser
            .into_iter()
            .chain(terminals)
            .chain(preview)
            .collect()
    }

    pub(super) fn render_strip(&self, cx: &App) -> Option<AnyElement> {
        let chip = self.local_link_chip(cx)?;
        Some(
            h_flex()
                .id("terminal-strip")
                .ui_container()
                .flex_none()
                .w_full()
                .min_w_0()
                .h(px(crate::design::fixed::BAR_HEIGHT))
                .px(px(space(SpaceStep::Sm, cx)))
                .border_b_1()
                .border_color(cx.theme().border)
                .child(div().flex_1())
                .child(chip)
                .into_any_element(),
        )
    }
}

impl Kagan {
    pub(super) fn refresh_local_link(&mut self, cx: &mut Context<Self>) {
        if !self.tabs.link_throttle.fire(
            |this| &mut this.tabs.link_throttle,
            Self::refresh_local_link,
            cx,
        ) {
            return;
        }
        self.load_local_link(cx);
    }

    pub(super) fn load_local_link(&mut self, cx: &mut Context<Self>) {
        #[cfg(all(test, unix))]
        {
            self.tabs.link_loads += 1;
        }
        let Some(id) = self.tabs.thread.clone() else {
            return;
        };
        let read = match HostClient::try_global(cx) {
            Some(host) => host.dispatch(Op::Thread(ThreadOp::Links { id: id.clone() }), cx),
            None => Workspace::dispatch(Op::Thread(ThreadOp::Links { id: id.clone() }), cx),
        };
        self.tabs.looking = Some(cx.spawn(async move |this, cx| {
            let Ok(OpResult::Links(links)) = read.await else {
                return;
            };
            _ = this.update(cx, |this, cx| {
                let local = links
                    .into_iter()
                    .rev()
                    .find(|link| local_host(link).is_some());
                if this.tabs.thread.as_ref() == Some(&id) && this.tabs.local != local {
                    this.tabs.local = local;
                    cx.notify();
                }
            });
        }));
    }

    fn local_link_chip(&self, cx: &App) -> Option<AnyElement> {
        let host = local_host(self.tabs.local.as_deref()?)?;
        let label = format!("Open {host}");
        Some(
            crate::design::Button::secondary("open-local-link", label.clone())
                .tooltip(tip(&label, &OpenLocalLink, cx))
                .on_click(dispatch(OpenLocalLink))
                .into_any_element(),
        )
    }
}

pub(super) fn local_host(link: &str) -> Option<&str> {
    let (_, rest) = link.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    let name = match host.strip_prefix('[') {
        Some(inner) => &host[..inner.find(']')? + 2],
        None => host.split(':').next()?,
    };
    matches!(
        name,
        "localhost" | "127.0.0.1" | "0.0.0.0" | "[::1]" | "[::]"
    )
    .then_some(host)
}

pub(super) type CloseTab = (
    SharedString,
    Box<dyn Fn(&mut Kagan, &mut Window, &mut Context<Kagan>)>,
);

#[derive(Clone)]
pub(super) struct TabLabel {
    title: SharedString,
    count: Option<usize>,
}

impl TabLabel {
    pub(super) fn counted(title: impl Into<SharedString>, count: usize) -> Self {
        Self {
            title: title.into(),
            count: Some(count),
        }
    }
}

impl From<SharedString> for TabLabel {
    fn from(title: SharedString) -> Self {
        Self { title, count: None }
    }
}

impl From<&str> for TabLabel {
    fn from(title: &str) -> Self {
        Self {
            title: title.into(),
            count: None,
        }
    }
}

impl From<String> for TabLabel {
    fn from(title: String) -> Self {
        Self {
            title: title.into(),
            count: None,
        }
    }
}

pub(super) fn tab(
    id: impl Into<SharedString>,
    label: impl Into<TabLabel>,
    selected: bool,
    on_select: impl Fn(&mut Kagan, &mut Window, &mut Context<Kagan>) + Clone + 'static,
    close: Option<CloseTab>,
    focus: Option<FocusHandle>,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let id: SharedString = id.into();
    let TabLabel { title, count } = label.into();
    let select = on_select.clone();
    let (ink, muted) = (cx.theme().foreground, cx.theme().muted_foreground);
    let hover = cx.theme().list_hover;
    let needs = crate::theme::Tone::Needs.color(cx);
    let mono = cx.theme().mono_font_family.clone();
    let name: SharedString = match count {
        Some(count) => format!("{title}, {count} waiting").into(),
        None => title.clone(),
    };
    let close = close.map(|(close_id, close)| {
        let name = format!("Close {title}");
        control(
            close_id.clone(),
            Facts::button(name.clone()),
            crate::design::IconButton::new(format!("{close_id}-button"), IconName::Close, name)
                .tooltip(format!("Close {title}"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    close(this, window, cx);
                })),
        )
    });
    let face = h_flex()
        .id(SharedString::from(format!("{id}-face")))
        .ui_container()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .h(px(crate::theme::row_height(cx)))
        .pl(px(crate::design::geometry::shell::RIGHT_TAB_INSET))
        .pr(px(crate::design::geometry::shell::RIGHT_TAB_INSET))
        .rounded(px(radius(cx)))
        .when(selected, |face| face.bg(cx.theme().secondary))
        .when(!selected, move |face| {
            face.hover(move |face| face.bg(hover))
        })
        .child(
            div()
                .type_body(cx)
                .font_weight(if selected {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if selected { ink } else { muted })
                .child(title.clone()),
        )
        .children(count.map(|count| {
            div()
                .id(SharedString::from(format!("{id}-count")))
                .ui_observe_as(Facts::label("Waiting", count.to_string()))
                .type_caption(cx)
                .font_family(mono.clone())
                .text_color(needs)
                .child(count.to_string())
        }))
        .children(close)
        .on_click(cx.listener(move |this, _, window, cx| on_select(this, window, cx)));
    let tab = h_flex()
        .flex_none()
        .items_center()
        .rounded(px(radius(cx)))
        .type_caption(cx)
        .child(control(
            id,
            Facts {
                role: Role::Tab,
                selected: Some(selected),
                focus: focus.clone(),
                ..Facts::button(name)
            },
            face,
        ));
    match focus {
        None => tab.into_any_element(),
        Some(focus) => tab
            .track_focus(&focus)
            .tab_stop(true)
            .key_context("PanelHeader")
            .border(px(FOCUS_WIDTH))
            .border_color(cx.theme().transparent)
            .focus_visible(|tab| tab.border_color(cx.theme().ring))
            .on_action(
                cx.listener(move |this, _: &ActivatePanelHeader, window, cx| {
                    select(this, window, cx);
                }),
            )
            .into_any_element(),
    }
}
