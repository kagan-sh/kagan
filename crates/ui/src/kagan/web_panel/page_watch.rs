use crate::kagan::surface::state::ClosePage;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Weak;

use gpui::App;
use kg_domain::PluginId;
use kg_plugins::PluginHost;

use super::native::ipc::{PageIpc, PageSignal, PageStop};
use crate::kagan::web_panel::native::pages::{Pages, SlotMeta};
use crate::web::{self, PageMessage};

pub(super) fn watch(
    receiver: async_channel::Receiver<PageIpc>,
    signal: PageSignal,
    plugin: PluginId,
    panel: String,
    generation: u64,
    alive: Weak<()>,
    cx: &mut App,
) -> gpui::Task<()> {
    let requests = Rc::new(Cell::new(0));
    cx.spawn(async move |cx| {
        while let Ok(message) = receiver.recv().await {
            let plugin = plugin.clone();
            let panel = panel.clone();
            let alive = alive.clone();
            let requests = requests.clone();
            let signal = signal.clone();
            cx.update(|cx| {
                if !live(&plugin, &panel, generation, cx) {
                    return;
                }
                drain_busy(&plugin, &panel, generation, cx);
                match message {
                    PageIpc::Body(raw) => {
                        receive(&plugin, &panel, &alive, &raw, &requests, cx);
                    }
                    PageIpc::Stop(stop) => {
                        failed(&plugin, &panel, generation, stop, cx);
                        return;
                    }
                }
                if let Some(stop) = signal.take() {
                    failed(&plugin, &panel, generation, stop, cx);
                }
            });
        }
    })
}

pub(super) fn try_begin(requests: &Rc<Cell<usize>>) -> bool {
    if requests.get() >= web::MAX_PAGE_REQUESTS {
        return false;
    }
    requests.set(requests.get() + 1);
    true
}

pub(super) fn finish(requests: &Rc<Cell<usize>>) {
    requests.set(requests.get().saturating_sub(1));
}

fn receive(
    plugin: &PluginId,
    panel: &str,
    alive: &Weak<()>,
    raw: &str,
    requests: &Rc<Cell<usize>>,
    cx: &mut App,
) {
    match web::decode_page_message(raw) {
        Some(PageMessage::Post(message)) => {
            if let Some(host) = PluginHost::try_global(cx) {
                host.update(cx, |host, cx| {
                    if let Err(error) =
                        host.deliver_page(plugin, panel, &message, alive.clone(), cx)
                    {
                        kg_core::log::error(format_args!(
                            "the page message was not delivered: {error}"
                        ));
                    }
                });
            }
        }
        Some(PageMessage::Request { id, message }) => {
            request(plugin, panel, &id, &message, alive, requests, cx);
        }
        Some(PageMessage::Escape) => escape(plugin, panel, cx),
        Some(PageMessage::TabNext) => leave_page(plugin, panel, gpui::Window::focus_next, cx),
        Some(PageMessage::TabPrev) => leave_page(plugin, panel, gpui::Window::focus_prev, cx),
        None => kg_core::log::error(format_args!(
            "the page message was not delivered: a page message must be JSON"
        )),
    }
}

fn escape(plugin: &PluginId, panel: &str, cx: &mut App) {
    crate::kagan::with_front(cx, |kagan, window, cx| {
        let center = kagan
            .screen
            .page()
            .is_some_and(|slot| slot.plugin == *plugin && slot.contribution == panel);
        if center {
            crate::kagan::surface::ops::close_page(kagan, &ClosePage, window, cx);
        }
    });
}

fn leave_page(
    plugin: &PluginId,
    panel: &str,
    advance: fn(&mut gpui::Window, &mut App),
    cx: &mut App,
) {
    crate::kagan::with_front(cx, |kagan, window, cx| {
        if !crate::kagan::web_panel::native::pages::page_holds_keyboard(
            kagan, plugin, panel, window, cx,
        ) {
            return;
        }
        crate::kagan::web_panel::native::pages::release_page(plugin, panel, cx);
        advance(window, cx);
    });
}

fn drain_busy(plugin: &PluginId, panel: &str, generation: u64, cx: &mut App) {
    let scripts = {
        let Some(pages) = cx.try_global::<Pages>() else {
            return;
        };
        let Some(page) = pages.pages.iter().find(|page| {
            page.meta.plugin == *plugin
                && page.meta.panel == panel
                && page.meta.generation == generation
        }) else {
            return;
        };
        std::mem::take(&mut *page.meta.replies.borrow_mut())
    };
    for script in scripts {
        if let Err(error) =
            crate::kagan::web_panel::native::pages::evaluate(plugin, panel, &script, cx)
        {
            kg_core::log::error(format_args!(
                "a busy reply to a web panel was not delivered: {error}"
            ));
        }
    }
}

fn request(
    plugin: &PluginId,
    panel: &str,
    id: &str,
    message: &str,
    alive: &Weak<()>,
    requests: &Rc<Cell<usize>>,
    cx: &mut App,
) {
    if !try_begin(requests) {
        reply(plugin, panel, id, &Err(too_many()), cx);
        return;
    }
    let Some(host) = PluginHost::try_global(cx) else {
        finish(requests);
        reply(
            plugin,
            panel,
            id,
            &Err("the plugin is not loaded".into()),
            cx,
        );
        return;
    };
    let task = host.update(cx, |host, cx| {
        host.request_page(plugin, panel, message, alive.clone(), cx)
    });
    let (plugin, panel, id, alive, requests) = (
        plugin.clone(),
        panel.to_owned(),
        id.to_owned(),
        alive.clone(),
        requests.clone(),
    );
    cx.spawn(async move |cx| {
        let reply_value = task.await;
        cx.update(|cx| {
            finish(&requests);
            if alive.upgrade().is_some() {
                reply(&plugin, &panel, &id, &reply_value, cx);
            }
        });
    })
    .detach();
}

fn too_many() -> String {
    format!("the page has {} requests in flight", web::MAX_PAGE_REQUESTS)
}

fn reply(
    plugin: &PluginId,
    panel: &str,
    id: &str,
    reply: &Result<serde_json::Value, String>,
    cx: &mut App,
) {
    if let Err(error) = crate::kagan::web_panel::native::pages::reply(plugin, panel, id, reply, cx)
    {
        kg_core::log::error(format_args!("the page reply was not delivered: {error}"));
    }
}

fn failed(plugin: &PluginId, panel: &str, generation: u64, stop: PageStop, cx: &mut App) {
    let Some(index) = cx.try_global::<Pages>().and_then(|pages| {
        pages.pages.iter().position(|page| {
            page.meta.plugin == *plugin
                && page.meta.panel == panel
                && page.meta.generation == generation
        })
    }) else {
        return;
    };
    if cx.default_global::<Pages>().pages[index].state.stopped() {
        return;
    }
    if let Some(host) = PluginHost::try_global(cx) {
        host.read(cx).report(
            plugin,
            &format!("web panel {panel} for plugin {plugin}: {}", stop.log()),
            cx,
        );
    }
    crate::web_page::conceal_global_at::<String, SlotMeta>(cx, index);
    let held = &mut cx.default_global::<Pages>().pages[index];
    held.state.stop(stop.note().to_owned());
    let _ = held.meta.signals.take();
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
        crate::web_page::conceal_global_at::<String, SlotMeta>(cx, index);
        let page = cx.default_global::<Pages>().pages.remove(index);
        super::native::page::close_page(page);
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
            if page.meta.plugin != *plugin
                || page.meta.panel != panel
                || page.meta.generation != generation
            {
                return false;
            }
            let has_view = page.state.view().is_some();
            #[cfg(test)]
            let has_view = has_view || super::tests::simulated(plugin, panel);
            page.state.is_live() && has_view
        })
    })
}
