use super::Kagan;
#[cfg(feature = "desktop")]
use crate::kagan::surface::slot::find_declared;
use crate::kagan::surface::slot::{Declared, Slot, panels};
use crate::kagan::surface::state::ClosePage;
#[cfg(feature = "desktop")]
use gpui::AppContext as _;
use gpui::{App, Entity, KeyBinding, Window};
#[cfg(feature = "desktop")]
use kg_core::RuntimeTask;
#[cfg(feature = "desktop")]
use kg_domain::SurfaceOp;
use kg_domain::{OpError, OpResult, PluginId, SurfacePlacement};
#[cfg(feature = "desktop")]
use kg_plugins::{Follows, Placement, PluginHost};

#[cfg(feature = "desktop")]
pub(crate) fn warm_surface(
    op: &SurfaceOp,
    cx: &mut App,
) -> Option<RuntimeTask<Result<(), String>>> {
    let SurfaceOp::Open { plugin, id } = op else {
        return None;
    };
    find_declared(plugin, id, cx)?;
    let host = PluginHost::try_global(cx)?;
    host.update(cx, |host, cx| host.ensure_loaded(plugin, cx))
}

impl Clone for Slot {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            plugin: self.plugin.clone(),
            contribution: self.contribution.clone(),
            title: self.title.clone(),
            details: self.details,
            follows_thread: self.follows_thread,
            web: self.web.clone(),
            error: self.error.clone(),
            generation: self.generation,
            focus: self.focus.clone(),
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
            follows_thread: declared.follows_thread,
            _mount: None,
            web: None,
            error: None,
            generation: {
                #[cfg(feature = "desktop")]
                {
                    PluginHost::global(cx)
                        .read(cx)
                        .generation(&declared.plugin)
                        .unwrap_or(0)
                }
                #[cfg(not(feature = "desktop"))]
                {
                    let _ = &declared.plugin;
                    0
                }
            },
            focus: cx.focus_handle(),
        }
    }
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
    let extra_frame = kagan
        .read(cx)
        .slots
        .surface_check
        .as_ref()
        .is_some_and(|check| matches!(check.expect.focus, state::Focus::Footer));
    let frames = if extra_frame { 2 } else { 1 };
    for _ in 0..frames {
        #[cfg(feature = "desktop")]
        crate::ui_dispatch::render_frame(window, cx);
        #[cfg(not(feature = "desktop"))]
        {
            window.refresh();
            window.draw(cx).clear(cx);
        }
    }
    let settled = kagan.update(cx, |kagan, cx| kagan.settle(window, cx));
    if settled.is_err() {
        #[cfg(feature = "desktop")]
        crate::ui_dispatch::render_frame(window, cx);
        #[cfg(not(feature = "desktop"))]
        {
            window.refresh();
            window.draw(cx).clear(cx);
        }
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
            #[cfg(feature = "desktop")]
            {
                let waiting = kagan.update(cx, |kagan, cx| awaiting_mount(kagan, window, cx));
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
            }
            #[cfg(not(feature = "desktop"))]
            done(paint_then_settle(&kagan, window, cx));
        });
    });
}

#[cfg(feature = "desktop")]
fn awaiting_mount(kagan: &Kagan, window: &Window, cx: &App) -> Option<PluginId> {
    let check = kagan.slots.surface_check.as_ref()?;
    if mount::painted(window, &check.expect.id) == check.expect.present {
        return None;
    }
    let plugin = check.expect.plugin.clone()?;
    PluginHost::try_global(cx)
        .and_then(|host| host.read(cx).is_loading(&plugin).then(|| plugin.clone()))
}

pub(crate) fn bindings() -> Vec<KeyBinding> {
    let mut keys = Vec::new();
    for key in ["enter", "space"] {
        keys.push(KeyBinding::new(key, ClosePage, Some("SurfaceClose")));
    }
    keys.push(KeyBinding::new("escape", ClosePage, Some("Page")));
    keys
}

impl Declared {
    #[cfg(feature = "desktop")]
    pub(super) fn from(plugin: PluginId, panel: &kg_plugins::PanelContribution) -> Self {
        Self {
            plugin,
            id: panel.id.clone(),
            title: panel.title.clone(),
            placement: drawn(panel.placement),
            follows_thread: matches!(panel.follows, Some(Follows::Thread)),
        }
    }

    pub(in crate::kagan) fn surface_id(&self) -> String {
        crate::kagan::right::state::plugin_panel_id(&self.plugin, &self.id)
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
            if matches!(
                placement,
                SurfacePlacement::Right | SurfacePlacement::Footer
            ) {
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

#[cfg(feature = "desktop")]
pub(in crate::kagan) fn footer_panels(cx: &App) -> Vec<slot::Declared> {
    panels(cx)
        .into_iter()
        .filter(|item| item.placement == SurfacePlacement::Footer)
        .collect()
}

pub(super) fn plugin_title(plugin: &PluginId, cx: &App) -> String {
    #[cfg(feature = "desktop")]
    {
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
    #[cfg(not(feature = "desktop"))]
    {
        let _ = cx;
        plugin.0.clone()
    }
}

#[cfg(feature = "desktop")]
fn drawn(placement: Placement) -> SurfacePlacement {
    match placement {
        Placement::Left => SurfacePlacement::Left,
        Placement::Center => SurfacePlacement::Center,
        Placement::Right => SurfacePlacement::Right,
        Placement::Footer => SurfacePlacement::Footer,
    }
}

fn reuse(slot: &Slot, declared: &Declared, cx: &App) -> bool {
    #[cfg(feature = "desktop")]
    {
        let generation =
            PluginHost::try_global(cx).and_then(|host| host.read(cx).generation(&declared.plugin));
        slot.is(declared) && generation == Some(slot.generation)
    }
    #[cfg(not(feature = "desktop"))]
    {
        let _ = cx;
        slot.is(declared)
    }
}

mod commit;
mod focus;
mod mount;
pub(super) mod ops;
pub(super) mod slot;
pub(super) mod state;
mod sync;

#[cfg(feature = "desktop")]
pub(super) use mount::footer_row_id;
pub(super) use mount::{footer_region, mount, page, tool_region};
