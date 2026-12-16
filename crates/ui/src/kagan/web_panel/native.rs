use gpui_kit::{AnyElement, App, Entity, Window};
use kg_domain::{PluginId, Slot as HostSlot};
use kg_plugins::{PluginHost, SCHEME};

use super::{page_watch, sentence};
use crate::kagan::surface::Slot;
use crate::kagan::{Kagan, Shown as CenterShown, right, screen};
use crate::web::{self, BRIDGE};
use crate::web_page::{SyncAction, WebViewPool, conceal_view, reveal_view, sync_global_visibility};

pub(super) type Pages = WebViewPool<String, SlotMeta>;
pub(super) type SlotHeld = crate::web_page::Held<String, SlotMeta>;

pub(super) struct SlotMeta {
    pub(super) plugin: PluginId,
    pub(super) panel: String,
    pub(super) file: String,
    pub(super) generation: u64,
    pub(super) seen: u64,
    pub(super) theme: web::ThemeCss,
    pub(super) _drain: gpui_kit::Task<()>,
    pub(super) ipc: async_channel::Sender<Result<String, String>>,
    pub(super) life: std::sync::Arc<()>,
    pub(super) shown: Option<bool>,
    pub(super) live: bool,
}

pub(super) fn next_seen() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

struct Shown {
    note: Option<String>,
    page: Option<Entity<kg_webview::WebView>>,
    loading: bool,
}

struct Built {
    view: Entity<kg_webview::WebView>,
    theme: web::ThemeCss,
    drain: gpui_kit::Task<()>,
    ipc: async_channel::Sender<Result<String, String>>,
    life: std::sync::Arc<()>,
    note: Option<String>,
}

pub(super) fn body(slot: &Slot, file: &str, window: &mut Window, cx: &mut App) -> AnyElement {
    let shown = place(slot, file, window, cx);
    if shown.loading {
        return super::loading(&slot.id, cx);
    }
    panel_body(
        &slot.id,
        shown.note.as_deref(),
        shown.page.map(gpui_kit::IntoElement::into_any_element),
        cx,
    )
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
    evaluate(plugin, panel, &script, true, cx)
}

pub(crate) fn reply(
    plugin: &PluginId,
    panel: &str,
    id: &str,
    reply: &std::result::Result<serde_json::Value, String>,
    cx: &mut App,
) -> Result<(), String> {
    let script = web::page_reply(id, reply).ok_or("a page reply must be JSON")?;
    evaluate(plugin, panel, &script, false, cx)
}

fn evaluate(
    plugin: &PluginId,
    panel: &str,
    script: &str,
    shown_only: bool,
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
    let shown = held.meta.shown.unwrap_or_else(|| {
        held.view
            .as_ref()
            .is_some_and(|view| view.read(cx).visible())
    });
    if shown_only && !shown {
        return Err("the web panel is not on screen".into());
    }
    let Some(view) = held.view.clone() else {
        return Err("the page could not take the message: it is not open".into());
    };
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
            .map(|page| (page.meta.file.clone(), page.view.clone()))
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
#[cfg(test)]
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
    held.view.clone().ok_or_else(|| {
        OpError::Failed(
            held.note
                .clone()
                .unwrap_or_else(|| "the web panel has no page".into()),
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
    if !cx.has_global::<Pages>() {
        return;
    }
    page_watch::drop_stale(cx);
    let open = listed(kagan, cx);
    let css = web::theme_css(cx);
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
    let updates: Vec<_> = cx
        .default_global::<Pages>()
        .pages
        .iter()
        .enumerate()
        .filter(|(_, page)| open.iter().any(|(id, drawn)| *drawn && id == &page.key))
        .map(|(index, _)| index)
        .collect();
    for index in updates {
        refresh_theme_with(cx, index, &css);
    }
}

// Pushes the live Workbench theme to every open page, even when the window is not drawing.
pub(crate) fn repaint(cx: &mut App) {
    if cx.has_global::<Pages>() {
        let css = web::theme_css(cx);
        let views: Vec<_> = cx
            .default_global::<Pages>()
            .pages
            .iter()
            .enumerate()
            .filter_map(|(index, page)| page.view.clone().map(|view| (index, view)))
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
}

fn place(slot: &Slot, file: &str, window: &mut Window, cx: &mut App) -> Shown {
    let Some(host) = PluginHost::try_global(cx) else {
        return noted("the plugin is not loaded");
    };
    let (root, grants, generation) = {
        let host = host.read(cx);
        let Some(generation) = host.generation(&slot.plugin) else {
            return if host.is_loading(&slot.plugin) {
                loading()
            } else {
                noted("the plugin is not loaded")
            };
        };
        let Some(root) = host.plugin_root(&slot.plugin) else {
            return noted("the plugin is not loaded");
        };
        (root, host.fetch_hosts(&slot.plugin), generation)
    };
    open_page(slot, file, &root, &grants, generation, window, cx)
}

fn noted(reason: &str) -> Shown {
    Shown {
        note: Some(reason.to_owned()),
        page: None,
        loading: false,
    }
}

fn loading() -> Shown {
    Shown {
        note: None,
        page: None,
        loading: true,
    }
}

fn open_page(
    slot: &Slot,
    file: &str,
    root: &std::path::Path,
    grants: &[kg_plugins::ViewGrant],
    generation: u64,
    window: &mut Window,
    cx: &mut App,
) -> Shown {
    if let Some(index) = find(cx, &slot.id) {
        let same = {
            let held = &cx.default_global::<Pages>().pages[index];
            held.meta.generation == generation && held.meta.file == file
        };
        if same {
            refresh_theme(cx, index);
            let view = cx.default_global::<Pages>().pages[index].view.clone();
            if let Some(view) = &view {
                reveal_view(view, cx);
            }
            let note = cx.default_global::<Pages>().pages[index].note.clone();
            return Shown {
                note,
                page: view,
                loading: false,
            };
        }
        crate::web_page::conceal_global_at::<String, SlotMeta>(cx, index);
        cx.default_global::<Pages>().pages.remove(index);
    }
    match build(slot, file, root, grants, generation, window, cx) {
        Ok(built) => {
            let view = built.view.clone();
            let note = built.note.clone();
            cx.default_global::<Pages>().save(
                None,
                SlotHeld {
                    key: slot.id.clone(),
                    view: Some(built.view),
                    note: note.clone(),
                    meta: SlotMeta {
                        plugin: slot.plugin.clone(),
                        panel: slot.contribution.clone(),
                        file: file.to_owned(),
                        generation,
                        seen: next_seen(),
                        theme: built.theme,
                        _drain: built.drain,
                        ipc: built.ipc,
                        life: built.life,
                        shown: None,
                        live: true,
                    },
                },
            );
            Shown {
                note,
                page: Some(view),
                loading: false,
            }
        }
        Err(message) => {
            let (ipc, disconnected) = async_channel::bounded(1);
            drop(disconnected);
            cx.default_global::<Pages>().save(
                None,
                SlotHeld {
                    key: slot.id.clone(),
                    view: None,
                    note: Some(message.clone()),
                    meta: SlotMeta {
                        plugin: slot.plugin.clone(),
                        panel: slot.contribution.clone(),
                        file: file.to_owned(),
                        generation,
                        seen: next_seen(),
                        theme: web::ThemeCss::new(String::new()),
                        _drain: gpui_kit::Task::ready(()),
                        ipc,
                        life: std::sync::Arc::new(()),
                        shown: None,
                        live: false,
                    },
                },
            );
            noted(&message)
        }
    }
}
fn page_live(page: &SlotHeld) -> bool {
    page.meta.live
}

fn close_page(page: SlotHeld) {
    page.meta.ipc.close();
    let SlotHeld {
        meta: SlotMeta { life, .. },
        ..
    } = page;
    drop(life);
}

pub(crate) fn make_room(cx: &mut App) {
    let mut pages = std::mem::take(cx.default_global::<Pages>());
    let limit = crate::web_page::MAX_LIVE_PAGES;
    while pages.pages.iter().filter(|page| page_live(page)).count() > limit {
        let Some(index) = pages
            .pages
            .iter()
            .enumerate()
            .filter(|(_, page)| page_live(page) && page.meta.shown == Some(false))
            .min_by_key(|(_, page)| page.meta.seen)
            .map(|(index, _)| index)
        else {
            break;
        };
        let page = pages.pages.remove(index);
        if let Some(view) = page.view.as_ref() {
            conceal_view(view, cx);
        }
        close_page(page);
    }
    *cx.default_global::<Pages>() = pages;
}

fn build(
    slot: &Slot,
    file: &str,
    root: &std::path::Path,
    grants: &[kg_plugins::ViewGrant],
    generation: u64,
    window: &mut Window,
    cx: &mut App,
) -> Result<Built, String> {
    let theme = web::ThemeCss::new(web::theme_css(cx));
    let root = root.to_path_buf();
    let plugin_id = slot.plugin.0.clone();
    let grants = grants.to_vec();
    let url = web::page_url(&plugin_id, file)?;
    let life = std::sync::Arc::new(());
    let alive = std::sync::Arc::downgrade(&life);
    let (sender, receiver) = async_channel::bounded::<Result<String, String>>(32);
    let ipc = sender.clone();
    let protocol_sender = sender.clone();
    #[cfg(target_os = "macos")]
    let stopped = sender.clone();
    let plugin = slot.plugin.clone();
    let panel = slot.contribution.clone();
    let navigation = plugin_id.clone();
    let navigation_grants = grants.clone();
    let ipc_plugin = plugin_id.clone();
    let protocol = PageProtocol {
        root,
        plugin: plugin_id,
        grants,
        theme: theme.clone(),
        url: url.clone(),
        sender: protocol_sender,
    };
    #[cfg(target_os = "macos")]
    let (store, store_note) = store_for(slot, cx)?;
    // Windows deletes its profile when the page closes, and Linux has no durable store.
    #[cfg(not(target_os = "macos"))]
    let (store, store_note) = (None, None);
    let view = crate::web_page::open_view(window, cx, move |builder| {
        let builder = crate::web_page::with_store(builder, store)
            .with_url(&url)
            .with_navigation_handler(move |target| {
                web::panel_allows(&navigation, &navigation_grants, &target)
            })
            .with_file_dialog(false)
            .with_drag_drop(false)
            .with_initialization_script(BRIDGE)
            .with_ipc_handler(move |request: kg_webview::IpcRequest| {
                if !web::allows_navigation(&ipc_plugin, request.uri()) {
                    return;
                }
                let body = request.into_body();
                if body.len() <= web::PAGE_BODY_CAP {
                    if let Err(error) = sender.try_send(Ok(body)) {
                        eprintln!("kg: the page message was not delivered: {error}");
                    }
                } else {
                    eprintln!(
                        "kg: the page sent {} bytes; the cap is {}",
                        body.len(),
                        kg_plugins::MESSAGE_CAP
                    );
                }
            })
            .with_custom_protocol(SCHEME.to_owned(), move |request| {
                protocol.respond(request.method(), request.uri())
            });
        #[cfg(target_os = "macos")]
        let builder = builder.with_termination_handler(move || {
            let _ = stopped.try_send(Err("the page stopped".into()));
        });
        builder
    })?;
    let drain = page_watch::watch(receiver, plugin, panel, generation, alive, cx);
    Ok(Built {
        view,
        theme,
        drain,
        ipc,
        life,
        note: store_note,
    })
}

// Only macOS has a durable store (a `WKWebsiteDataStore`). Elsewhere "store": true stays private.
#[cfg(target_os = "macos")]
fn store_for(slot: &Slot, cx: &App) -> Result<(Option<[u8; 16]>, Option<String>), String> {
    let wants_store = PluginHost::global(cx)
        .read(cx)
        .web_store(&slot.plugin, &slot.contribution);
    if !wants_store {
        return Ok((None, None));
    }
    if crate::web_page::macos_major() < 14 {
        return Ok((None, Some(crate::web_page::STORE_NEEDS_MACOS.to_owned())));
    }
    let data = PluginHost::global(cx).read(cx).plugin_data(&slot.plugin);
    let store =
        kg_plugins::keep_store(&data, &slot.contribution).map_err(|error| error.to_string())?;
    Ok((Some(store), None))
}

pub(super) struct PageProtocol {
    pub(super) root: std::path::PathBuf,
    pub(super) plugin: String,
    pub(super) grants: Vec<kg_plugins::ViewGrant>,
    pub(super) theme: web::ThemeCss,
    pub(super) url: String,
    pub(super) sender: async_channel::Sender<Result<String, String>>,
}

impl PageProtocol {
    pub(super) fn respond(&self, method: &str, uri: &str) -> kg_webview::Response {
        let css = self.theme.get();
        let served = web::serve(&self.root, &self.plugin, method, uri, &self.grants, &css);
        if method == "GET" && uri == self.url && served.status != 200 {
            let _ = self.sender.try_send(Err(format!(
                "the page could not be served ({})",
                served.status
            )));
        }
        http_response(served)
    }
}

fn http_response(served: crate::web::Served) -> kg_webview::Response {
    kg_webview::Response::new(
        served.status,
        vec![
            ("Content-Type".to_owned(), served.mime.to_owned()),
            ("Content-Security-Policy".to_owned(), served.csp),
            ("Cache-Control".to_owned(), "no-store".to_owned()),
        ],
        served.body,
    )
}

fn listed(kagan: &Kagan, cx: &App) -> Vec<(String, bool)> {
    let mut open = Vec::new();
    let full = kagan.right.fill == right::Fill::Window && kagan.panes.right;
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
    if let Some(page) = kagan.screen.committed_page()
        && page.web.is_some()
    {
        let drawn = !full && kagan.screen.page().is_some_and(|shown| shown.id == page.id);
        open.push((page.id.clone(), drawn));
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
    if held.view.is_some() {
        return None;
    }
    held.note.clone()
}

fn refresh_theme(cx: &mut App, index: usize) {
    let css = web::theme_css(cx);
    refresh_theme_with(cx, index, &css);
}

fn refresh_theme_with(cx: &mut App, index: usize, css: &str) {
    if cx.default_global::<Pages>().pages[index].meta.theme.get() == css {
        return;
    }
    cx.default_global::<Pages>().pages[index]
        .meta
        .theme
        .set(css.to_owned());
    if let Some(view) = cx.default_global::<Pages>().pages[index].view.clone() {
        paint_theme(&view, cx);
    }
}

fn paint_theme(view: &Entity<kg_webview::WebView>, cx: &mut App) {
    let native = match crate::theme::ThemeState::global(cx).read(cx).mode {
        gpui_kit::component::ThemeMode::Light => kg_webview::Theme::Light,
        gpui_kit::component::ThemeMode::Dark => kg_webview::Theme::Dark,
    };
    let script = web::theme_refresh(cx);
    view.update(cx, |view, _| {
        if let Err(error) = view.set_theme(native) {
            eprintln!("kg: a web panel could not take the theme: {error}");
        }
        if let Err(error) = view.evaluate_script(&script) {
            eprintln!("kg: a web panel could not refresh its colors: {error}");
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
