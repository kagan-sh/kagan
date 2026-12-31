use crate::kagan::screen::state::Side;
use crate::kagan::web_panel::frame;
use crate::kagan::web_panel::native::pages::{
    Pages, SlotHeld, SlotMeta, evaluate, find, next_seen, panel_view, release_page,
};
use gpui::{AnyElement, App, Entity, Window};
use kg_domain::PluginId;
use kg_plugins::PluginHost;

use super::page_watch;
use crate::kagan::surface::slot::Slot;
use crate::kagan::web_panel::frame::sentence;
use crate::kagan::{Kagan, right::state::Tab};
use crate::web;
use crate::web_page::{SyncAction, sync_global_visibility};

pub(super) mod ipc;
pub(super) mod page;
pub(super) mod pages;

use page::{close_page, page_live, place};

pub(super) fn body(slot: &Slot, file: &str, window: &mut Window, cx: &mut App) -> AnyElement {
    let shown = place(slot, file, window, cx);
    if shown.loading {
        return frame::loading(&slot.id, cx);
    }
    let has_page = shown.page.is_some();
    #[cfg(test)]
    let has_page = has_page || super::tests::fake_known(&slot.plugin, &slot.contribution);
    if has_page {
        bind_keyboard(slot, window, cx);
    }
    panel_body(
        &slot.id,
        shown.note.as_deref(),
        shown.page.map(|view| {
            gpui::IntoElement::into_any_element(crate::web_page::wrap_webview_edit_actions(view))
        }),
        cx,
    )
}

fn bind_keyboard(slot: &Slot, window: &mut Window, cx: &mut App) {
    let _ = slot.focus.clone().tab_stop(true);
    let Some(index) = find(cx, &slot.id) else {
        return;
    };
    let plugin = cx.default_global::<Pages>().pages[index]
        .meta
        .plugin
        .clone();
    let panel = cx.default_global::<Pages>().pages[index].meta.panel.clone();
    if cx.default_global::<Pages>().pages[index]
        .meta
        .focus
        .is_none()
    {
        let focus_plugin = plugin.clone();
        let focus_panel = panel.clone();
        let subscription = window.on_focus_in(&slot.focus, cx, move |_window, cx| {
            focus_page(&focus_plugin, &focus_panel, cx);
        });
        cx.default_global::<Pages>().pages[index].meta.focus = Some(subscription);
    }
    let focused = slot.focus.contains_focused(window, cx);
    let was = cx.default_global::<Pages>().pages[index]
        .meta
        .keyboard_focused
        .get();
    if focused && !was {
        cx.default_global::<Pages>().pages[index]
            .meta
            .keyboard_focused
            .set(true);
        focus_page(&plugin, &panel, cx);
    } else if !focused && was {
        cx.default_global::<Pages>().pages[index]
            .meta
            .keyboard_focused
            .set(false);
        release_page(&plugin, &panel, cx);
    }
}

fn focus_page(plugin: &PluginId, panel: &str, cx: &mut App) {
    #[cfg(test)]
    if super::tests::fake_known(plugin, panel) {
        super::tests::record_focus(plugin, panel);
        return;
    }
    let Some(view) = panel_view(plugin, panel, cx) else {
        return;
    };
    if let Err(error) = view.read(cx).focus() {
        kg_core::log::error(format_args!(
            "a web panel could not take keyboard focus: {error}"
        ));
    }
}

// A warning alone fills the panel. Over a page it takes its own height; the page gets the rest.
pub(super) fn panel_body(
    id: &str,
    note: Option<&str>,
    page: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let fill = page.is_none();
    let note = note.map(|note| sentence(id, note, fill, cx));
    crate::web_page::panel_body(note, page)
}

pub(crate) fn deliver(
    plugin: &PluginId,
    panel: &str,
    message: &str,
    cx: &mut App,
) -> Result<(), String> {
    let script = web::page_event(message).ok_or("a page message must be JSON")?;
    evaluate(plugin, panel, &script, cx)
}

pub(crate) fn load(
    plugin: &PluginId,
    panel: &str,
    url: Option<&str>,
    kagan: &mut Kagan,
    cx: &mut App,
) -> Result<(), String> {
    let Some((file, view)) = cx.try_global::<Pages>().and_then(|pages| {
        pages
            .pages
            .iter()
            .find(|page| page.meta.plugin == *plugin && page.meta.panel == panel)
            .map(|page| (page.meta.file.clone(), page.state.view_cloned()))
    }) else {
        return Err("the web panel is not open".into());
    };
    kagan
        .panel_snapshots
        .remove(&(plugin.clone(), panel.to_owned()));
    let Some(view) = view else {
        return Err("the page could not load the address: it is not open".into());
    };
    let grants =
        PluginHost::try_global(cx).map_or_default(|host| host.read(cx).fetch_hosts(plugin));
    let target = web::panel_target(&plugin.0, &file, &grants, url)?;
    view.update(cx, |view, _| view.load_url(&target));
    Ok(())
}

pub(crate) fn clear(kagan: &mut Kagan, cx: &mut App) {
    kagan.panel_snapshots.clear();
    if cx.has_global::<Pages>() {
        cx.default_global::<Pages>().pages.clear();
    }
}

// The page a surface command drives, found by the plugin and panel id it names. The page is
// driven even when it is not drawn: a preview's window is never on screen.
#[cfg(all(test, target_os = "macos"))]
pub(super) fn page(
    plugin: &PluginId,
    panel: &str,
    cx: &App,
) -> Result<Entity<kg_webview::WebView>, kg_domain::OpError> {
    use kg_domain::OpError;
    let held = cx
        .try_global::<Pages>()
        .and_then(|pages| {
            pages
                .pages
                .iter()
                .find(|page| page.meta.plugin == *plugin && page.meta.panel == panel)
        })
        .ok_or_else(|| {
            OpError::NotFound("the web panel is not open; open it with kg surface open".into())
        })?;
    held.state.view_cloned().ok_or_else(|| {
        OpError::Failed(
            held.state
                .note()
                .map_or_else(|| "the web panel has no page".into(), str::to_owned),
        )
    })
}

pub(crate) fn panel_closed(plugin: &PluginId, panel: &str, cx: &mut App) {
    if let Some(host) = kg_plugins::PluginHost::try_global(cx) {
        host.update(cx, |host, cx| host.deliver_panel_closed(plugin, panel, cx));
    }
}

pub(crate) fn drop_plugin(plugin: &PluginId, cx: &mut App) {
    if let Some((_, kagan)) = crate::kagan::front(cx) {
        kagan.update(cx, |kagan, _| {
            kagan.panel_snapshots.retain(|(id, _), _| id != plugin);
        });
    }
    if !cx.has_global::<Pages>() {
        return;
    }
    let indexes: Vec<usize> = cx
        .default_global::<Pages>()
        .pages
        .iter()
        .enumerate()
        .filter_map(|(index, page)| (page.meta.plugin == *plugin).then_some(index))
        .collect();
    for index in indexes.into_iter().rev() {
        let page = cx.default_global::<Pages>().pages.remove(index);
        page.meta.ipc.close();
        let SlotHeld {
            meta: SlotMeta { life, .. },
            ..
        } = page;
        drop(life);
    }
}

pub(crate) fn forget(slot: &str, cx: &mut App) {
    if let Some(index) = find(cx, slot) {
        let page = cx.default_global::<Pages>().pages.remove(index);
        page.meta.ipc.close();
        // Dropping the life token expires any page job still waiting in `next()`.
        let SlotHeld {
            meta: SlotMeta { life, .. },
            ..
        } = page;
        drop(life);
    }
}

pub(crate) fn sync(kagan: &Kagan, cx: &mut App) {
    if cx
        .try_global::<Pages>()
        .is_none_or(|pages| pages.pages.is_empty())
    {
        return;
    }
    page_watch::drop_stale(cx);
    let open = listed(kagan, cx);
    let covered = crate::web_page::window_covered(kagan.window.window_id(), cx);
    sync_global_visibility::<String, SlotMeta>(cx, |page| {
        match open.iter().find(|(id, _)| id == &page.key) {
            Some((_, drawn)) => {
                let visible = *drawn && !covered;
                if visible && page.meta.shown != Some(true) {
                    page.meta.seen = next_seen();
                }
                page.meta.shown = Some(visible);
                SyncAction::Keep { visible }
            }
            None => SyncAction::Evict,
        }
    });
}

// Pushes the live Workbench theme to every open page, even when the window is not drawing.
pub(crate) fn repaint(cx: &mut App) {
    if cx
        .try_global::<Pages>()
        .is_none_or(|pages| pages.pages.is_empty())
    {
        return;
    }
    let css = web::theme_css(cx);
    let views: Vec<_> = cx
        .default_global::<Pages>()
        .pages
        .iter()
        .enumerate()
        .filter_map(|(index, page)| page.state.view_cloned().map(|view| (index, view)))
        .collect();
    for (index, view) in views {
        if cx.default_global::<Pages>().pages[index].meta.theme.get() == css {
            continue;
        }
        cx.default_global::<Pages>().pages[index]
            .meta
            .theme
            .set(css.clone());
        paint_theme(&view, cx);
    }
}

pub(crate) fn make_room(window: gpui::WindowId, cx: &mut App) {
    if crate::web_page::window_covered(window, cx) {
        return;
    }
    let limit = crate::web_page::MAX_LIVE_PAGES;
    let over = cx
        .try_global::<Pages>()
        .is_some_and(|pages| pages.pages.iter().filter(|page| page_live(page)).count() > limit);
    if !over {
        return;
    }
    let mut pages = std::mem::take(cx.default_global::<Pages>());
    let removed = pages.evict_oldest(
        limit,
        |page| page.meta.seen,
        page_live,
        |page| page_live(page) && page.meta.shown == Some(false),
        cx,
    );
    for page in removed {
        close_page(page);
    }
    *cx.default_global::<Pages>() = pages;
}

fn listed(kagan: &Kagan, cx: &App) -> Vec<(String, bool)> {
    let mut open = Vec::new();
    let full = kagan.full_screen();
    let tab = crate::kagan::right::tab::selected_tab(kagan, cx);
    let right_on = kagan.right_drawn();
    for slot in &kagan.right.slots {
        if slot.web.is_some() {
            open.push((
                slot.id.clone(),
                right_on && tab.as_ref() == Some(&Tab::Plugin(slot.id.clone())),
            ));
        }
    }
    let left =
        !full && (kagan.panes.left || (kagan.screen.drawn(Side::Left) && !kagan.in_settings()));
    if let Some(slot) = &kagan.slots.tool
        && slot.web.is_some()
    {
        open.push((slot.id.clone(), left));
    }
    let open_footer = kagan
        .slots
        .footer
        .as_ref()
        .filter(|slot| slot.web.is_some())
        .map(|slot| slot.id.as_str());
    for panel in crate::kagan::surface::footer_panels(cx) {
        let id = panel.surface_id();
        let drawn = left && open_footer == Some(id.as_str());
        open.push((id, drawn));
    }
    if let Some(page) = kagan.screen.page()
        && page.web.is_some()
    {
        open.push((page.id.clone(), !full && !kagan.drawer_covers_center(cx)));
    }
    open
}

fn paint_theme(view: &Entity<kg_webview::WebView>, cx: &mut App) {
    let native = match crate::theme::ThemeState::global(cx).read(cx).mode {
        kg_kit::component::ThemeMode::Light => kg_webview::Theme::Light,
        kg_kit::component::ThemeMode::Dark => kg_webview::Theme::Dark,
    };
    let background = crate::web_page::page_background(cx);
    let script = web::theme_refresh(cx);
    view.update(cx, |view, _| {
        if let Err(error) = view.set_theme(native) {
            kg_core::log::error(format_args!(
                "a web panel could not take the theme: {error}"
            ));
        }
        if let Err(error) = view.set_background_color(background) {
            kg_core::log::error(format_args!(
                "a web panel could not take the background color: {error}"
            ));
        }
        if let Err(error) = view.evaluate_script(&script) {
            kg_core::log::error(format_args!(
                "a web panel could not refresh its colors: {error}"
            ));
        }
    });
}

#[cfg(test)]
pub(super) fn save(cx: &mut App, slot: SlotHeld) {
    cx.default_global::<Pages>().save(None, slot);
}
