use crate::kagan::right::state::{
    ActivatePanelHeader, DOOR_CONTEXT, FULL_CONTEXT, Fill, OpenPanel, Panel, Sidebar, ToggleFill,
};
use crate::kagan::right::tab::selected_tab;
use crate::kagan::screen::state::Side;
use crate::kagan::shell::ground;
use std::collections::BTreeMap;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Context, InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _,
    Styled as _, Window, div, px,
};
use kg_domain::ThreadId;
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::v_flex;

use super::Kagan;
use super::surface;
use super::tabs;
use crate::ui_observe::UiObserveExt as _;

pub(super) mod tab;
pub(super) use crate::kagan::right::state::Tab;

pub(super) const WIDTH_RANGE: (f32, f32) = kg_domain::prefs::RIGHT_WIDTH_RANGE;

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

    pub(super) fn prune<'a>(&mut self, live: impl IntoIterator<Item = &'a ThreadId>) {
        let live: std::collections::HashSet<&ThreadId> = live.into_iter().collect();
        self.parked
            .retain(|thread, _| thread.as_ref().is_none_or(|id| live.contains(id)));
    }
}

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

pub(super) fn render(
    kagan: &mut Kagan,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) -> impl IntoElement {
    let selected = selected_tab(kagan, cx);
    let empty = selected.is_none();
    let body = match selected
        .as_ref()
        .and_then(|tab| tab_body(kagan, tab, window, cx))
    {
        Some(body) => body,
        None if empty => v_flex()
            .size_full()
            .justify_center()
            .child(crate::design::Empty::new(
                "right-empty",
                "No panels open",
                "Open a thread or add a panel.",
                kg_kit::icons::IconName::PanelRight,
            ))
            .into_any_element(),
        None => div().into_any_element(),
    };
    // A view that fills its frame gets the sidebar's whole height: a scroll of its own would
    // measure it as content, and its flex children would collapse.
    let whole = empty
        || selected.as_ref().is_some_and(|tab| match tab {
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
            body_row.overflow_hidden().child(body).into_any_element()
        } else {
            body_row
                .child(crate::design::scroll_port(
                    "right-scroll",
                    "right-rows",
                    "right-scrollbar",
                    vec![body],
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
                .bg(ground::page_ground(cx))
                .rounded(px(crate::design::radius(cx)))
                .border_1()
                .border_color(cx.theme().border)
        })
        .child(tab_bar(kagan, selected.as_ref(), window, cx))
        .child(body_row)
        .when(
            fill != Fill::Window && !kagan.screen.drawn(Side::Right),
            |panel| panel.child(ground::corner_masks("right-corners", cx)),
        )
}

pub(in crate::kagan) fn right_pane_width(kagan: &Kagan, cx: &App) -> f32 {
    if kagan.full_screen() {
        f32::from(kagan.viewport) - crate::design::geometry::shell::RAIL_WIDTH
    } else if kagan.screen.drawn(Side::Right) && !kagan.panes.right {
        crate::design::geometry::shell::RIGHT_DEFAULT_WIDTH
    } else {
        kagan.drawer_width(cx)
    }
}

// Parks the panel of the thread being left and brings back the one belonging to the thread
// now shown, mounting its plugin tabs again for that thread. The host names the next thread
// after the leaving views are gone and before the next ones mount, so a view that reads
// `context()` once in `init` reads its own thread.
pub(in crate::kagan) fn switch_panel(
    kagan: &mut Kagan,
    thread: Option<ThreadId>,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    if kagan.right.thread == thread {
        return;
    }
    let leaving = std::mem::replace(&mut kagan.right.thread, thread);
    let panel = Panel {
        open: kagan.right.open,
        tab: kagan.right.tab.clone(),
        tabs: kagan
            .right
            .slots
            .iter()
            .map(|slot| OpenPanel {
                plugin: slot.plugin.clone(),
                contribution: slot.contribution.clone(),
                details: slot.details,
            })
            .collect(),
        worktrees: std::mem::take(&mut kagan.right.worktrees),
    };
    kagan.right.parked.insert(leaving, panel);
    let next = kagan
        .right
        .parked
        .remove(&kagan.right.thread)
        .unwrap_or_else(|| Panel {
            open: kagan.right.default_open,
            ..Panel::default()
        });
    kagan.right.open = next.open;
    kagan.right.tab = next.tab;
    kagan.right.worktrees = next.worktrees;
    kagan.right.slots = Vec::new();
    kagan.tell_host(window, cx);
    kagan.right.slots = next
        .tabs
        .into_iter()
        .filter_map(|open| {
            let declared =
                crate::kagan::surface::slot::find_declared(&open.plugin, &open.contribution, cx)?;
            Some(surface::mount(&declared, open.details, window, cx, None))
        })
        .collect();
    super::layout::panels::sync_panels(kagan, cx);
}

mod actions;
mod bar;
#[cfg(feature = "desktop")]
mod plugin;
pub(super) mod state;

use crate::kagan::surface::slot::fills;
use bar::{tab_bar, tab_body};
#[cfg(feature = "desktop")]
pub(super) use plugin::plugin_body;

#[cfg(test)]
mod tests;
