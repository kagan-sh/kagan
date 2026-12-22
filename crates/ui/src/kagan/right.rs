use std::collections::BTreeMap;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Action, AnyElement, App, Context, InteractiveElement as _, IntoElement, KeyBinding,
    ParentElement as _, Styled as _, Window, actions, div, px,
};
use kg_domain::{PluginId, ThreadId};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::v_flex;

use super::Kagan;
use super::surface;
use super::tabs;
use crate::ui_observe::UiObserveExt as _;

mod tab;
pub(super) use tab::Tab;

pub(super) const WIDTH_RANGE: (f32, f32) = kg_domain::prefs::RIGHT_WIDTH_RANGE;

pub(super) struct Sidebar {
    pub(super) slots: Vec<super::surface::Slot>,
    pub(super) tab: Option<Tab>,
    // Whether the column is drawn for the shown thread. A thread starts at `default_open`, and the
    // toggle opens or closes it for that thread alone.
    pub(super) open: bool,
    pub(super) default_open: bool,
    pub(super) worktrees: BTreeMap<String, std::path::PathBuf>,
    // The thread the live record belongs to, and the records of the threads left behind.
    thread: Option<ThreadId>,
    parked: BTreeMap<Option<ThreadId>, Panel>,
    pub(super) menu: Option<(
        gpui::Entity<kg_kit::component::menu::PopupMenu>,
        gpui::Subscription,
    )>,
    pub(super) scroll: gpui::ScrollHandle,
    pub(super) fill: Fill,
    pub(super) panels: Vec<super::surface::Declared>,
    pub(super) toggle_focus: gpui::FocusHandle,
    pub(super) overflow_menu: Option<(
        gpui::Entity<kg_kit::component::menu::PopupMenu>,
        gpui::Subscription,
    )>,
    pub(super) overflow_focus: gpui::FocusHandle,
    pub(super) add_focus: gpui::FocusHandle,
    // The whole panel, for the section keys, and the tab headers the keyboard can land on.
    pub(super) panel_focus: gpui::FocusHandle,
    pub(super) headers: std::collections::BTreeMap<String, gpui::FocusHandle>,
}

// One thread's right panel. Only its descriptors are kept while another thread is shown: the
// mounted views go with the thread, so no view is ever handed another thread's context, and a
// thread that comes back mounts its tabs again with its own.
#[derive(Default)]
struct Panel {
    open: bool,
    tab: Option<Tab>,
    tabs: Vec<OpenPanel>,
    worktrees: BTreeMap<String, std::path::PathBuf>,
}

struct OpenPanel {
    plugin: PluginId,
    contribution: String,
    details: bool,
}

pub(super) fn header_focus(id: &str) -> String {
    format!("{id}-header-focus")
}

impl Sidebar {
    pub(super) fn new(cx: &mut gpui::App) -> Self {
        Self {
            slots: Vec::new(),
            tab: None,
            open: false,
            default_open: false,
            worktrees: BTreeMap::new(),
            thread: None,
            parked: BTreeMap::new(),
            menu: None,
            scroll: gpui::ScrollHandle::default(),
            fill: Fill::Column,
            panels: Vec::new(),
            toggle_focus: cx.focus_handle().tab_stop(true),
            overflow_menu: None,
            overflow_focus: cx.focus_handle().tab_stop(true),
            add_focus: cx.focus_handle().tab_stop(true),
            panel_focus: cx.focus_handle(),
            headers: std::collections::BTreeMap::new(),
        }
    }

    pub(super) fn tab_focus(&self, tab: &Tab) -> Option<&gpui::FocusHandle> {
        self.headers.get(tab.id().as_ref())
    }

    pub(super) fn header_holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.headers
            .values()
            .any(|focus| focus.contains_focused(window, cx))
    }
}

#[derive(Clone, PartialEq, Eq, Action)]
#[action(namespace = right, no_json)]
pub(super) struct ToggleDetails {
    pub(super) panel: String,
}

actions!(right, [ActivatePanelHeader, ToggleFill]);

pub(in crate::kagan) const DOOR_CONTEXT: &str = "PanelsDoor";

pub(in crate::kagan) const FULL_CONTEXT: &str = "FullScreenDoor";

pub(crate) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("enter", ActivatePanelHeader, Some("PanelHeader")),
        KeyBinding::new("space", ActivatePanelHeader, Some("PanelHeader")),
        KeyBinding::new(
            "enter",
            crate::kagan::actions::ToggleRightSidebar,
            Some(DOOR_CONTEXT),
        ),
        KeyBinding::new(
            "space",
            crate::kagan::actions::ToggleRightSidebar,
            Some(DOOR_CONTEXT),
        ),
        KeyBinding::new("enter", ToggleFill, Some(FULL_CONTEXT)),
        KeyBinding::new("space", ToggleFill, Some(FULL_CONTEXT)),
    ]
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Fill {
    Column,
    Window,
}

pub(super) const BUILT_IN: [(Tab, &str); 3] = [
    (Tab::Questions, "Questions"),
    (Tab::Changes, "Changes"),
    (Tab::Details, "Details"),
];

pub(super) fn plugin_panel_id(plugin: &PluginId, panel: &str) -> String {
    format!("panel-{}-{panel}", plugin.0)
}

pub(super) fn render(
    kagan: &mut Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> impl IntoElement {
    let selected = selected_tab(kagan, cx);
    let body = selected
        .as_ref()
        .and_then(|tab| tab_body(kagan, tab, window, cx));
    // A view that fills its frame gets the sidebar's whole height: a scroll of its own would
    // measure it as content, and its flex children would collapse.
    let whole = selected.as_ref().is_some_and(|tab| match tab {
        Tab::Browser | Tab::Terminal(_) | Tab::Preview => true,
        Tab::Plugin(id) => kagan
            .right
            .slots
            .iter()
            .find(|slot| &slot.id == id)
            .is_some_and(|slot| fills(slot, cx)),
        Tab::Questions | Tab::Changes | Tab::Details => false,
    });
    let fill = kagan.right.fill;
    let body_row = {
        let body_row = div()
            .id("right-sidebar-body")
            .ui_container()
            .flex_1()
            .min_h_0();
        if whole {
            body_row.overflow_hidden().children(body).into_any_element()
        } else {
            let lines: Vec<AnyElement> = body.into_iter().collect();
            body_row
                .child(crate::design::scroll_port(
                    "right-scroll",
                    "right-rows",
                    "right-scrollbar",
                    lines,
                    &kagan.right.scroll,
                    cx,
                ))
                .into_any_element()
        }
    };
    v_flex()
        .size_full()
        .ui_observe_as(crate::ui_registry::Facts {
            role: gpui::Role::Group,
            focus: Some(kagan.right.panel_focus.clone()),
            ..crate::ui_registry::Facts::button("Panels")
        })
        .id("right-sidebar")
        .when(fill != Fill::Window, |panel| {
            panel
                .bg(super::shell::page_ground(cx))
                .rounded(px(crate::design::radius(cx)))
                .border_1()
                .border_color(cx.theme().border)
        })
        .child(tab_bar(kagan, selected.as_ref(), window, cx))
        .child(body_row)
        .when(
            fill != Fill::Window && !kagan.screen.drawn(super::screen::Side::Right),
            |panel| panel.child(super::shell::corner_masks("right-corners", cx)),
        )
}

pub(super) fn selected_tab(kagan: &Kagan, cx: &App) -> Option<Tab> {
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

impl Kagan {
    pub(in crate::kagan) fn right_pane_width(&self, cx: &App) -> f32 {
        if self.full_screen() {
            f32::from(self.viewport) - crate::design::geometry::shell::RAIL_WIDTH
        } else if self.screen.drawn(super::screen::Side::Right) && !self.panes.right {
            crate::design::geometry::shell::RIGHT_DEFAULT_WIDTH
        } else {
            self.drawer_width(cx)
        }
    }

    // Parks the panel of the thread being left and brings back the one belonging to the thread
    // now shown, mounting its plugin tabs again for that thread. The host names the next thread
    // after the leaving views are gone and before the next ones mount, so a view that reads
    // `context()` once in `init` reads its own thread.
    pub(in crate::kagan) fn switch_panel(
        &mut self,
        thread: Option<ThreadId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.right.thread == thread {
            return;
        }
        let leaving = std::mem::replace(&mut self.right.thread, thread);
        let panel = Panel {
            open: self.right.open,
            tab: self.right.tab.clone(),
            tabs: self
                .right
                .slots
                .iter()
                .map(|slot| OpenPanel {
                    plugin: slot.plugin.clone(),
                    contribution: slot.contribution.clone(),
                    details: slot.details,
                })
                .collect(),
            worktrees: std::mem::take(&mut self.right.worktrees),
        };
        self.right.parked.insert(leaving, panel);
        let next = self
            .right
            .parked
            .remove(&self.right.thread)
            .unwrap_or_else(|| Panel {
                open: self.right.default_open,
                ..Panel::default()
            });
        self.right.open = next.open;
        self.right.tab = next.tab;
        self.right.worktrees = next.worktrees;
        self.right.slots = Vec::new();
        self.tell_host(window, cx);
        self.right.slots = next
            .tabs
            .into_iter()
            .filter_map(|open| {
                let declared = surface::find_declared(&open.plugin, &open.contribution, cx)?;
                Some(surface::mount(&declared, open.details, window, cx, None))
            })
            .collect();
        self.sync_panels(cx);
    }
}

mod actions;
mod bar;
mod plugin;

use super::surface::fills;
use bar::{tab_bar, tab_body};
pub(super) use plugin::plugin_body;
