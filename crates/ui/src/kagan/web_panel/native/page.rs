use gpui::{App, Entity, Window};
use kg_plugins::{PluginHost, SCHEME};

use super::ipc::{
    BusyReplies, PageIpc, PageProtocol, PageSignal, PageStop, accept_ipc, defer_busy, ipc_channel,
    stop_page,
};
use crate::kagan::surface::slot::Slot;
use crate::kagan::web_panel::native::pages::{
    NOT_LOADED_NOTE, Pages, SlotHeld, SlotMeta, find, next_seen,
};
use crate::kagan::web_panel::page_watch;
use crate::web::{self, BRIDGE};
use crate::web_page::{WebSurfaceState, reveal_view};

pub(super) struct Shown {
    pub(super) note: Option<String>,
    pub(super) page: Option<Entity<kg_webview::WebView>>,
    pub(super) loading: bool,
}

struct Built {
    view: Entity<kg_webview::WebView>,
    theme: web::ThemeCss,
    drain: gpui::Task<()>,
    ipc: async_channel::Sender<PageIpc>,
    replies: BusyReplies,
    signals: PageSignal,
    life: std::sync::Arc<()>,
    note: Option<String>,
}

pub(super) fn place(slot: &Slot, file: &str, window: &mut Window, cx: &mut App) -> Shown {
    let Some(host) = PluginHost::try_global(cx) else {
        return noted(NOT_LOADED_NOTE);
    };
    let (root, grants, generation) = {
        let host = host.read(cx);
        let Some(generation) = host.generation(&slot.plugin) else {
            return if host.is_loading(&slot.plugin) {
                loading()
            } else {
                noted(NOT_LOADED_NOTE)
            };
        };
        let Some(root) = host.plugin_root(&slot.plugin) else {
            return noted(NOT_LOADED_NOTE);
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
    let mut retried = false;
    if let Some(index) = find(cx, &slot.id) {
        let (same, stopped, already_retried) = {
            let held = &cx.default_global::<Pages>().pages[index];
            (
                held.meta.generation == generation && held.meta.file == file,
                held.state.stopped(),
                held.state.retried(),
            )
        };
        if same && stopped && !already_retried {
            retried = true;
            let old = cx.default_global::<Pages>().pages.remove(index);
            close_page(old);
        } else if same {
            let (view, note) = {
                let held = &cx.default_global::<Pages>().pages[index];
                (
                    held.state.view_cloned(),
                    held.state.note().map(str::to_owned),
                )
            };
            if let Some(view) = &view {
                reveal_view(view, cx);
            }
            return Shown {
                note,
                page: view,
                loading: false,
            };
        } else {
            crate::web_page::conceal_global_at::<String, SlotMeta>(cx, index);
            let old = cx.default_global::<Pages>().pages.remove(index);
            close_page(old);
        }
    }
    match build(slot, file, root, grants, generation, window, cx) {
        Ok(built) => {
            let view = built.view.clone();
            let note = built.note.clone();
            cx.default_global::<Pages>().save(
                None,
                SlotHeld {
                    key: slot.id.clone(),
                    state: WebSurfaceState::live(built.view, built.note).with_retried(retried),
                    meta: SlotMeta {
                        plugin: slot.plugin.clone(),
                        panel: slot.contribution.clone(),
                        file: file.to_owned(),
                        generation,
                        seen: next_seen(),
                        theme: built.theme,
                        _drain: built.drain,
                        focus: None,
                        ipc: built.ipc,
                        replies: built.replies,
                        signals: built.signals,
                        life: built.life,
                        shown: None,
                        keyboard_focused: std::cell::Cell::new(false),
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
            let (ipc, _closed) = async_channel::bounded(1);
            cx.default_global::<Pages>().save(
                None,
                SlotHeld {
                    key: slot.id.clone(),
                    state: WebSurfaceState::failed(message.clone(), true),
                    meta: SlotMeta {
                        plugin: slot.plugin.clone(),
                        panel: slot.contribution.clone(),
                        file: file.to_owned(),
                        generation,
                        seen: next_seen(),
                        theme: web::ThemeCss::new(String::new()),
                        _drain: gpui::Task::ready(()),
                        focus: None,
                        ipc,
                        replies: BusyReplies::default(),
                        signals: PageSignal::default(),
                        life: std::sync::Arc::new(()),
                        shown: None,
                        keyboard_focused: std::cell::Cell::new(false),
                    },
                },
            );
            noted(&message)
        }
    }
}
pub(super) fn page_live(page: &SlotHeld) -> bool {
    page.state.is_live()
}

pub(in crate::kagan::web_panel) fn close_page(page: SlotHeld) {
    page.meta.ipc.close();
    let SlotHeld {
        meta: SlotMeta { life, .. },
        ..
    } = page;
    drop(life);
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
    let signals = PageSignal::default();
    let (sender, receiver) = ipc_channel();
    let ipc = sender.clone();
    let load_sender = sender.clone();
    let load_signals = signals.clone();
    let protocol_sender = sender.clone();
    #[cfg(target_os = "macos")]
    let stopped_sender = sender.clone();
    #[cfg(target_os = "macos")]
    let stopped_signals = signals.clone();
    let plugin = slot.plugin.clone();
    let panel = slot.contribution.clone();
    let navigation = plugin_id.clone();
    let navigation_grants = grants.clone();
    let ipc_plugin = plugin_id.clone();
    let replies = BusyReplies::default();
    let ipc_replies = replies.clone();
    let protocol = PageProtocol {
        root,
        plugin: plugin_id,
        grants,
        theme: theme.clone(),
        url: url.clone(),
        sender: protocol_sender,
        signals: signals.clone(),
    };
    #[cfg(target_os = "macos")]
    let (store, store_note) = store_for(slot, cx)?;
    // Windows deletes its profile when the page closes, and Linux has no durable store.
    #[cfg(not(target_os = "macos"))]
    let (store, store_note) = (None, None);
    let view = crate::web_page::open_view(
        crate::web_page::WebSurfaceKind::PluginPanel,
        window,
        cx,
        move |builder| {
            let builder = crate::web_page::with_store(builder, store)
                .with_url(&url)
                .with_navigation_handler(move |target| {
                    web::panel_allows(&navigation, &navigation_grants, &target)
                })
                .with_file_dialog(false)
                .with_drag_drop(false)
                .with_initialization_script(BRIDGE)
                .with_on_page_load_handler(move |event, _| {
                    if event == kg_webview::PageLoadEvent::Failed {
                        stop_page(&load_signals, &load_sender, PageStop::LoadFailed);
                    }
                })
                .with_ipc_handler(move |request: kg_webview::IpcRequest| {
                    let uri = request.uri().to_owned();
                    let body = request.into_body();
                    accept_ipc(&ipc_plugin, &sender, &uri, &body, |script| {
                        defer_busy(&ipc_replies, script);
                    });
                })
                .with_custom_protocol(SCHEME.to_owned(), move |request| {
                    protocol.respond(request.method(), request.uri())
                });
            #[cfg(target_os = "macos")]
            let builder = builder.with_termination_handler(move || {
                stop_page(&stopped_signals, &stopped_sender, PageStop::Stopped);
            });
            builder
        },
    )?;
    let drain = page_watch::watch(
        receiver,
        signals.clone(),
        plugin,
        panel,
        generation,
        alive,
        cx,
    );
    Ok(Built {
        view,
        theme,
        drain,
        ipc,
        replies,
        signals,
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
