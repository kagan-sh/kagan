use std::collections::BTreeMap;

use gpui_kit::{
    App, AppContext as _, Entity, FocusHandle, KeyBinding, Subscription, Task, Window, actions,
};
use gpui_shell::ScriptView;
use kg_domain::{OpError, OpResult, PluginId, SurfaceOp, SurfacePlacement};
use kg_plugins::{Placement, PluginHost};
use serde_json::Value;

use super::Kagan;
use super::right::{self};
use super::{overlays, replace};

actions!(surface, [ClosePage]);

pub(crate) fn warm_surface(op: &SurfaceOp, cx: &mut App) -> Option<Task<Result<(), String>>> {
    let SurfaceOp::Open { plugin, id } = op else {
        return None;
    };
    find_declared(plugin, id, cx)?;
    let host = PluginHost::try_global(cx)?;
    host.update(cx, |host, cx| host.ensure_loaded(plugin, cx))
}

#[derive(Clone)]
pub(super) struct OpenSurface {
    pub plugin: PluginId,
    pub id: String,
}

#[derive(Default)]
pub(super) struct SlotState {
    pub(super) tool: Option<Slot>,
    pub(super) replaced: replace::Replaced,
    pub(super) overlays: Vec<overlays::Overlay>,
    pub(super) settings_views: BTreeMap<PluginId, (u64, Entity<ScriptView>)>,
    pub(super) settings_mounts: BTreeMap<PluginId, Task<()>>,
    pub(super) surface_check: Option<Check>,
    pub(super) surface_epoch: u64,
    // While a surface open or close waits for its frame, sidebar and collapse preferences stay as they were.
    pub(super) surface_hold: bool,
    pub(super) plugin_watch: Option<Subscription>,
    pub(super) host_events: Vec<Subscription>,
}

pub(super) struct Slot {
    pub(super) id: String,
    pub(super) plugin: PluginId,
    pub(super) contribution: String,
    pub(super) title: String,
    pub(super) details: bool,
    pub(super) view: Option<Entity<ScriptView>>,
    pub(super) web: Option<String>,
    pub(super) error: Option<String>,
    pub(super) generation: u64,
    pub(super) focus: FocusHandle,
    snapshot_watch: Option<std::rc::Rc<gpui_kit::Subscription>>,
    _mount: Option<Task<()>>,
}

impl Clone for Slot {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            plugin: self.plugin.clone(),
            contribution: self.contribution.clone(),
            title: self.title.clone(),
            details: self.details,
            view: self.view.clone(),
            web: self.web.clone(),
            error: self.error.clone(),
            generation: self.generation,
            focus: self.focus.clone(),
            snapshot_watch: self.snapshot_watch.clone(),
            _mount: None,
        }
    }
}

impl Slot {
    pub(super) fn is(&self, declared: &Declared) -> bool {
        self.plugin == declared.plugin && self.contribution == declared.id
    }

    pub(super) fn new(declared: &Declared, details: bool, cx: &mut App) -> Self {
        Self {
            id: declared.surface_id(),
            plugin: declared.plugin.clone(),
            contribution: declared.id.clone(),
            title: declared.title.clone(),
            details,
            view: None,
            snapshot_watch: None,
            _mount: None,
            web: None,
            error: None,
            generation: PluginHost::global(cx)
                .read(cx)
                .generation(&declared.plugin)
                .unwrap_or(0),
            focus: cx.focus_handle(),
        }
    }
}

struct Hold {
    tool: Option<Slot>,
    slots: Vec<Slot>,
    tab: Option<right::Tab>,
    open: bool,
    layout: super::layout::Layout,
}

pub(super) struct Check {
    hold: Hold,
    expect: Expect,
    epoch: u64,
}

pub(crate) enum Commit {
    Ready(Box<OpResult>),
    Paint,
}

pub(crate) fn paint_then_settle(
    kagan: &Entity<Kagan>,
    window: &mut Window,
    cx: &mut App,
) -> Result<OpResult, OpError> {
    crate::ui_dispatch::render_frame(window, cx);
    let settled = kagan.update(cx, |kagan, cx| kagan.settle(window, cx));
    if settled.is_err() {
        crate::ui_dispatch::render_frame(window, cx);
    }
    settled
}

pub(crate) fn schedule_settle(
    kagan: Entity<Kagan>,
    window: &mut Window,
    cx: &mut App,
    done: impl FnOnce(Result<OpResult, OpError>) + 'static,
) {
    // A later effect in this cycle can replace the open, and its notification is queued
    // behind that effect. Paint only after that notification has landed.
    window.defer(cx, move |window, cx| {
        window.defer(cx, move |window, cx| {
            let waiting = kagan.update(cx, |kagan, cx| kagan.awaiting_mount(window, cx));
            let Some(plugin) = waiting else {
                done(paint_then_settle(&kagan, window, cx));
                return;
            };
            let handle = window.window_handle();
            cx.spawn(async move |cx| {
                let waiter = cx.update(|cx| {
                    PluginHost::try_global(cx).and_then(|host| {
                        host.update(cx, |host, cx| host.ensure_loaded(&plugin, cx))
                    })
                });
                if let Some(waiter) = waiter {
                    let _ = waiter.await;
                }
                let _ = cx.update_window(handle, |_, window, cx| {
                    done(paint_then_settle(&kagan, window, cx));
                });
            })
            .detach();
        });
    });
}

impl Kagan {
    fn awaiting_mount(&self, window: &Window, cx: &App) -> Option<PluginId> {
        let check = self.slots.surface_check.as_ref()?;
        if mount::painted(window, &check.expect.id) == check.expect.present {
            return None;
        }
        let plugin = check.expect.plugin.clone()?;
        PluginHost::try_global(cx)
            .and_then(|host| host.read(cx).is_loading(&plugin).then(|| plugin.clone()))
    }
}

struct Expect {
    id: String,
    present: bool,
    plugin: Option<PluginId>,
    props: Option<Value>,
    focus: Focus,
}

enum Focus {
    Page,
    Tool,
    Right,
    Work,
}

// A panel that draws its own frame: a web page, or a view whose root fills one (a WebView, a
// chat). It takes no padding and no scroll of its own.
pub(in crate::kagan) fn fills(slot: &Slot, cx: &App) -> bool {
    slot.web.is_some()
        || slot
            .view
            .as_ref()
            .is_some_and(|view| crate::components::fills_panel(view, cx))
}

pub(crate) fn bindings() -> Vec<KeyBinding> {
    let mut keys = Vec::new();
    for key in ["enter", "space"] {
        keys.push(KeyBinding::new(key, ClosePage, Some("SurfaceClose")));
    }
    keys.push(KeyBinding::new("escape", ClosePage, Some("Page")));
    keys
}

pub(super) struct Declared {
    pub(super) plugin: PluginId,
    pub(super) id: String,
    pub(super) title: String,
    placement: SurfacePlacement,
}

impl Declared {
    pub(super) fn from(plugin: PluginId, panel: &kg_plugins::PanelContribution) -> Option<Self> {
        Some(Self {
            plugin,
            id: panel.id.clone(),
            title: panel.title.clone(),
            placement: drawn(panel.placement)?,
        })
    }

    fn surface_id(&self) -> String {
        right::plugin_panel_id(&self.plugin, &self.id)
    }
}

pub(super) struct NavItem {
    pub plugin: PluginId,
    pub id: String,
    pub title: String,
    pub page: bool,
}

pub(super) fn row_id(plugin: &PluginId, id: &str) -> String {
    format!("surface-item-{plugin}-{id}")
}

pub(super) fn nav_items(cx: &App) -> Vec<NavItem> {
    panels(cx)
        .into_iter()
        .filter_map(|item| {
            let placement = item.placement;
            if matches!(placement, SurfacePlacement::Right) {
                return None;
            }
            let page = placement == SurfacePlacement::Center;
            Some(NavItem {
                plugin: item.plugin,
                id: item.id,
                title: item.title,
                page,
            })
        })
        .collect()
}

// Every door a plugin adds to the foot's shelf and the command list, grouped by plugin: its left
// tool once, however many tools it declares, then that plugin's pages. A right panel has its own
// tab.
pub(super) fn doors(cx: &App) -> Vec<NavItem> {
    let mut groups: Vec<(PluginId, Option<NavItem>, Vec<NavItem>)> = Vec::new();
    for item in nav_items(cx) {
        let index = groups
            .iter()
            .position(|(plugin, _, _)| *plugin == item.plugin)
            .unwrap_or_else(|| {
                groups.push((item.plugin.clone(), None, Vec::new()));
                groups.len() - 1
            });
        let (_, tool, pages) = &mut groups[index];
        if item.page {
            pages.push(item);
        } else if tool.is_none() {
            *tool = Some(item);
        }
    }
    groups
        .into_iter()
        .flat_map(|(_, tool, pages)| tool.into_iter().chain(pages))
        .collect()
}

pub(super) fn plugin_title(plugin: &PluginId, cx: &App) -> String {
    kg_plugins::PluginHost::try_global(cx)
        .and_then(|host| {
            host.read(cx)
                .status()
                .iter()
                .find(|status| status.id == *plugin)
                .map(|status| status.name.clone())
        })
        .unwrap_or_else(|| plugin.0.clone())
}

fn panels(cx: &App) -> Vec<Declared> {
    let Ok(list) = kg_plugins::contributions(cx) else {
        return Vec::new();
    };
    list.into_iter()
        .flat_map(|(plugin, ui)| {
            ui.panels
                .iter()
                .filter(|panel| panel.replaces.is_none())
                .filter_map(|panel| Declared::from(plugin.clone(), panel))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn drawn(placement: Placement) -> Option<SurfacePlacement> {
    match placement {
        Placement::Left => Some(SurfacePlacement::Left),
        Placement::Center => Some(SurfacePlacement::Center),
        Placement::Right => Some(SurfacePlacement::Right),
        Placement::Bottom => None,
    }
}

fn reuse(slot: &Slot, declared: &Declared, cx: &App) -> bool {
    let generation =
        PluginHost::try_global(cx).and_then(|host| host.read(cx).generation(&declared.plugin));
    slot.is(declared) && generation == Some(slot.generation)
}

pub(super) fn find_declared(plugin: &PluginId, id: &str, cx: &App) -> Option<Declared> {
    panels(cx)
        .into_iter()
        .find(|item| item.plugin == *plugin && item.id == id)
}

pub(super) fn body_id(id: &str) -> String {
    format!("{id}-body")
}

mod commit;
mod focus;
mod mount;
mod ops;
mod sync;

pub(super) use mount::{mount, mount_error, page, tool_region};
