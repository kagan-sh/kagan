use crate::kagan::Kagan;
use crate::{
    kagan::web_panel::native::ipc::{BusyReplies, PageIpc, PageSignal},
    web,
    web_page::WebViewPool,
};
use gpui::App;
use gpui::{Entity, Window};
use kg_domain::PluginId;

pub(in crate::kagan::web_panel) fn own_origin(plugin: &PluginId, url: &str) -> bool {
    url.is_empty() || crate::web::allows_navigation(&plugin.0, url)
}

pub(in crate::kagan::web_panel) type Pages = WebViewPool<String, SlotMeta>;

pub(in crate::kagan::web_panel) type SlotHeld = crate::web_page::Held<String, SlotMeta>;

pub(super) const NOT_LOADED_NOTE: &str =
    "This plugin is not loaded. Enable or reload it in Settings → Plugins.";

pub(in crate::kagan::web_panel) struct SlotMeta {
    pub(in crate::kagan::web_panel) plugin: PluginId,
    pub(in crate::kagan::web_panel) panel: String,
    pub(in crate::kagan::web_panel) file: String,
    pub(in crate::kagan::web_panel) generation: u64,
    pub(in crate::kagan::web_panel) seen: u64,
    pub(in crate::kagan::web_panel) theme: web::ThemeCss,
    pub(in crate::kagan::web_panel) _drain: gpui::Task<()>,
    pub(in crate::kagan::web_panel) focus: Option<gpui::Subscription>,
    pub(in crate::kagan::web_panel) ipc: async_channel::Sender<PageIpc>,
    pub(in crate::kagan::web_panel) replies: BusyReplies,
    pub(in crate::kagan::web_panel) signals: PageSignal,
    pub(in crate::kagan::web_panel) life: std::sync::Arc<()>,
    pub(in crate::kagan::web_panel) shown: Option<bool>,
    pub(in crate::kagan::web_panel) keyboard_focused: std::cell::Cell<bool>,
}

pub(in crate::kagan::web_panel) fn next_seen() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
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

pub(in crate::kagan::web_panel) fn evaluate(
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
    if crate::kagan::web_panel::tests::fake_known(plugin, panel) {
        let url = crate::kagan::web_panel::tests::fake_url(plugin, panel);
        if !crate::kagan::web_panel::native::pages::own_origin(plugin, &url) {
            kg_core::log::error(format_args!(
                "a web panel message was dropped: the page is not the plugin's own"
            ));
            return Ok(());
        }
        crate::kagan::web_panel::tests::record_script(plugin, panel, script);
        return Ok(());
    }
    let Some(view) = held.state.view_cloned() else {
        return Err("the page could not take the message: it is not open".into());
    };
    let url = view.read(cx).url();
    if !crate::kagan::web_panel::native::pages::own_origin(plugin, &url) {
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

pub(in crate::kagan::web_panel) fn failure(slot: &str, cx: &App) -> Option<String> {
    let pages = cx.try_global::<Pages>()?;
    let held = pages.pages.iter().find(|page| page.key == slot)?;
    if held.state.view().is_some() {
        return None;
    }
    held.state.note().map(str::to_owned)
}

pub(in crate::kagan::web_panel) fn find(cx: &App, slot: &str) -> Option<usize> {
    cx.try_global::<Pages>()?
        .pages
        .iter()
        .position(|page| page.key == slot)
}

pub(super) fn panel_view(
    plugin: &PluginId,
    panel: &str,
    cx: &App,
) -> Option<Entity<kg_webview::WebView>> {
    cx.try_global::<Pages>()?
        .pages
        .iter()
        .find(|page| page.meta.plugin == *plugin && page.meta.panel == panel)?
        .state
        .view_cloned()
}

pub(in crate::kagan::web_panel) fn page_holds_keyboard(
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

pub(in crate::kagan::web_panel) fn release_page(plugin: &PluginId, panel: &str, cx: &App) {
    #[cfg(test)]
    if crate::kagan::web_panel::tests::fake_known(plugin, panel) {
        crate::kagan::web_panel::tests::record_blur(plugin, panel);
        return;
    }
    if let Some(view) = panel_view(plugin, panel, cx) {
        view.read(cx).release_keyboard();
    }
}
