use std::sync::Weak;

use gpui_kit::App;
use kg_domain::PluginId;
use kg_plugins::PluginHost;

use super::native::{Pages, SlotMeta};

pub(super) fn watch(
    receiver: async_channel::Receiver<Result<String, String>>,
    plugin: PluginId,
    panel: String,
    generation: u64,
    alive: Weak<()>,
    cx: &mut App,
) -> gpui_kit::Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(message) = receiver.recv().await {
            let plugin = plugin.clone();
            let panel = panel.clone();
            let alive = alive.clone();
            cx.update(|cx| {
                if !live(&plugin, &panel, generation, cx) {
                    return;
                }
                match message {
                    Ok(raw) => {
                        if let Some(host) = PluginHost::try_global(cx) {
                            host.update(cx, |host, cx| {
                                if let Err(error) =
                                    host.deliver_page(&plugin, &panel, &raw, alive, cx)
                                {
                                    eprintln!("kg: the page message was not delivered: {error}");
                                }
                            });
                        }
                    }
                    Err(reason) => failed(&plugin, &panel, generation, reason, cx),
                }
            });
        }
    })
}

fn failed(plugin: &PluginId, panel: &str, generation: u64, reason: String, cx: &mut App) {
    let Some(index) = cx.try_global::<Pages>().and_then(|pages| {
        pages.pages.iter().position(|page| {
            page.meta.plugin == *plugin
                && page.meta.panel == panel
                && page.meta.generation == generation
        })
    }) else {
        return;
    };
    crate::web_page::conceal_global_at::<String, SlotMeta>(cx, index);
    let held = &mut cx.default_global::<Pages>().pages[index];
    held.view = None;
    held.note = Some(reason);
    cx.refresh_windows();
}

pub(super) fn drop_stale(cx: &mut App) {
    let stale: Vec<usize> = {
        let found: Vec<_> = cx
            .default_global::<Pages>()
            .pages
            .iter()
            .enumerate()
            .map(|(index, page)| (index, page.meta.plugin.clone(), page.meta.generation))
            .collect();
        found
            .into_iter()
            .filter_map(|(index, plugin, generation)| {
                let current = PluginHost::try_global(cx).and_then(|host| {
                    let host = host.read(cx);
                    match host.generation(&plugin) {
                        Some(generation) => Some(generation),
                        None if host.is_loading(&plugin) => host.load_generation(&plugin),
                        None => None,
                    }
                });
                (current != Some(generation)).then_some(index)
            })
            .collect()
    };
    for index in stale.into_iter().rev() {
        cx.default_global::<Pages>().pages.remove(index);
    }
}

fn live(plugin: &PluginId, panel: &str, generation: u64, cx: &App) -> bool {
    let Some(host) = PluginHost::try_global(cx) else {
        return false;
    };
    if host.read(cx).generation(plugin) != Some(generation) {
        return false;
    }
    cx.try_global::<Pages>().is_some_and(|pages| {
        pages.pages.iter().any(|page| {
            page.meta.plugin == *plugin
                && page.meta.panel == panel
                && page.meta.generation == generation
        })
    })
}
