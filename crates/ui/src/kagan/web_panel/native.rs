use gpui::{AnyElement, App, Entity, Window};
use kg_domain::{PluginId, Slot as HostSlot};
use kg_plugins::PluginHost;

use super::{page_watch, sentence};
use crate::kagan::surface::Slot;
use crate::kagan::{Kagan, Shown as CenterShown, right, screen};
use crate::web;
use crate::web_page::{SyncAction, WebViewPool, sync_global_visibility};

pub(super) mod ipc;
mod page;

use ipc::{BusyReplies, PageIpc, PageSignal};
use page::{close_page, page_live, place};

pub(super) type Pages = WebViewPool<String, SlotMeta>;
pub(super) type SlotHeld = crate::web_page::Held<String, SlotMeta>;

const NOT_LOADED_NOTE: &str =
    "This plugin is not loaded. Enable or reload it in Settings → Plugins.";

pub(super) struct SlotMeta {
    pub(super) plugin: PluginId,
    pub(super) panel: String,
    pub(super) file: String,
    pub(super) generation: u64,
    pub(super) seen: u64,
    pub(super) theme: web::ThemeCss,
    pub(super) _drain: gpui::Task<()>,
    pub(super) focus: Option<gpui::Subscription>,
    pub(super) ipc: async_channel::Sender<PageIpc>,
    pub(super) replies: BusyReplies,
    pub(super) signals: PageSignal,
    pub(super) life: std::sync::Arc<()>,
    pub(super) shown: Option<bool>,
    pub(super) keyboard_focused: std::cell::Cell<bool>,
}

pub(super) fn next_seen() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub(super) fn body(slot: &Slot, file: &str, window: &mut Window, cx: &mut App) -> AnyElement {
    let shown = place(slot, file, window, cx);
    if shown.loading {
        return super::loading(&slot.id, cx);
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
        shown.page.map(gpui::IntoElement::into_any_element),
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

fn panel_view(plugin: &PluginId, panel: &str, cx: &App) -> Option<Entity<kg_webview::WebView>> {
    cx.try_global::<Pages>()?
        .pages
        .iter()
        .find(|page| page.meta.plugin == *plugin && page.meta.panel == panel)?
        .state
        .view_cloned()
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

pub(super) fn page_holds_keyboard(
    kagan: &Kagan,
    plugin: &PluginId,
    panel: &str,
    window: &Window,
    cx: &App,
) -> bool {
    kagan
        .slots
        .tool
        .iter()
        .chain(kagan.screen.page())
        .chain(kagan.right.slots.iter())
        .chain(kagan.slots.replaced.mounted.values())
        .any(|slot| {
            slot.plugin == *plugin
                && slot.contribution == panel
                && slot.focus.contains_focused(window, cx)
        })
}

pub(super) fn release_page(plugin: &PluginId, panel: &str, cx: &App) {
    #[cfg(test)]
    if super::tests::fake_known(plugin, panel) {
        super::tests::record_blur(plugin, panel);
        return;
    }
    if let Some(view) = panel_view(plugin, panel, cx) {
        view.read(cx).release_keyboard();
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

pub(crate) fn reply(
    plugin: &PluginId,
    panel: &str,
    id: &str,
    reply: &std::result::Result<serde_json::Value, String>,
    cx: &mut App,
) -> Result<(), String> {
    let script = web::page_reply(id, reply).ok_or("a page reply must be JSON")?;
    evaluate(plugin, panel, &script, cx)
}

pub(super) fn evaluate(
    plugin: &PluginId,
    panel: &str,
    script: &str,
    cx: &mut App,
) -> Result<(), String> {
    let Some(held) = cx.try_global::<Pages>().and_then(|pages| {
        pages
            .pages
            .iter()
            .find(|page| page.meta.plugin == *plugin && page.meta.panel == panel)
    }) else {
        return Err("the web panel is not on screen".into());
    };
    #[cfg(test)]
    if super::tests::fake_known(plugin, panel) {
        let url = super::tests::fake_url(plugin, panel);
        if !super::drive::own_origin(plugin, &url) {
            kg_core::log::error(format_args!(
                "a web panel message was dropped: the page is not the plugin's own"
            ));
            return Ok(());
        }
        super::tests::record_script(plugin, panel, script);
        return Ok(());
    }
    let Some(view) = held.state.view_cloned() else {
        return Err("the page could not take the message: it is not open".into());
    };
    let url = view.read(cx).url();
    if !super::drive::own_origin(plugin, &url) {
        kg_core::log::error(format_args!(
            "a web panel message for {plugin} {panel} was dropped: the page is not the plugin's own"
        ));
        return Ok(());
    }
    view.update(cx, |view, _| {
        view.evaluate_script(script)
            .map_err(|error| format!("the page could not take the message: {error}"))
    })
}

pub(crate) fn load(
    plugin: &PluginId,
    panel: &str,
    url: Option<&str>,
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
    let Some(view) = view else {
        return Err("the page could not load the address: it is not open".into());
    };
    let grants =
        PluginHost::try_global(cx).map_or_default(|host| host.read(cx).fetch_hosts(plugin));
    let target = web::panel_target(&plugin.0, &file, &grants, url)?;
    view.update(cx, |view, _| view.load_url(&target));
    Ok(())
}

pub(crate) fn clear(cx: &mut App) {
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

pub(crate) fn drop_plugin(plugin: &PluginId, cx: &mut App) {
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
    sync_global_visibility::<String, SlotMeta>(cx, |page| {
        match open.iter().find(|(id, _)| id == &page.key) {
            Some((_, drawn)) => {
                if *drawn && page.meta.shown != Some(true) {
                    page.meta.seen = next_seen();
                }
                page.meta.shown = Some(*drawn);
                SyncAction::Keep { visible: *drawn }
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

pub(crate) fn make_room(cx: &mut App) {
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
    let tab = right::selected_tab(kagan, cx);
    let right_on = kagan.right_drawn();
    for slot in &kagan.right.slots {
        if slot.web.is_some() {
            open.push((
                slot.id.clone(),
                right_on && tab.as_ref() == Some(&right::Tab::Plugin(slot.id.clone())),
            ));
        }
    }
    let left = !full
        && (kagan.panes.left || (kagan.screen.drawn(screen::Side::Left) && !kagan.in_settings()));
    if let Some(slot) = &kagan.slots.tool
        && slot.web.is_some()
    {
        open.push((slot.id.clone(), left));
    }
    if let Some(page) = kagan.screen.page()
        && page.web.is_some()
    {
        open.push((page.id.clone(), !full));
    }
    for (slot, drawn) in [
        (HostSlot::Threads, left),
        (
            HostSlot::Review,
            !full && matches!(kagan.screen.current(), screen::Center::Review(_)),
        ),
        (
            HostSlot::Chat,
            !full
                && matches!(
                    kagan.screen.current(),
                    screen::Center::Work(CenterShown::Chat(_))
                ),
        ),
    ] {
        if let Some(mounted) = kagan.slots.replaced.mounted.get(&slot)
            && mounted.web.is_some()
        {
            open.push((mounted.id.clone(), drawn));
        }
    }
    open
}

pub(super) fn failure(slot: &str, cx: &App) -> Option<String> {
    let pages = cx.try_global::<Pages>()?;
    let held = pages.pages.iter().find(|page| page.key == slot)?;
    if held.state.view().is_some() {
        return None;
    }
    held.state.note().map(str::to_owned)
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

pub(super) fn find(cx: &App, slot: &str) -> Option<usize> {
    cx.try_global::<Pages>()?
        .pages
        .iter()
        .position(|page| page.key == slot)
}

#[cfg(test)]
pub(super) fn save(cx: &mut App, slot: SlotHeld) {
    cx.default_global::<Pages>().save(None, slot);
}
