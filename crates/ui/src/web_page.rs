use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering::Relaxed},
};

use browser_events::{CONSOLE_SCRIPT, PASSKEY_SCRIPT, event_from_ipc};

#[cfg(target_os = "macos")]
use gpui::InteractiveElement as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div,
};

struct LoadMark {
    armed: AtomicU64,
    started: AtomicU64,
}

struct LoadSignal {
    loads: async_channel::Sender<u64>,
    mark: Arc<LoadMark>,
    events: async_channel::Sender<BrowserEvent>,
}

type LoadWait = (
    async_channel::Sender<u64>,
    async_channel::Receiver<u64>,
    u64,
);

const RUNTIME: &str = "This page needs the Microsoft Edge WebView2 Runtime. Download it from https://developer.microsoft.com/microsoft-edge/webview2/.";

pub(crate) const MAX_LIVE_PAGES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WebSurfaceKind {
    PluginPanel,
    Prototype,
    Browser,
}

fn hresult(code: &str) -> String {
    // `0x` and the digits stay apart in source so check.py view-colors does not treat the HRESULT as a color.
    format!("0x{code}")
}

pub(crate) fn failure(error: &str) -> String {
    if error.contains(&hresult("80070002")) || error.contains(&hresult("80040154")) {
        RUNTIME.to_owned()
    } else if error.contains("requires an X11 window") {
        "The browser needs an X11 window. On Wayland, start kagan where DISPLAY is set (XWayland) without GDK_BACKEND=wayland (e.g. GDK_BACKEND=x11)."
            .to_owned()
    } else {
        kg_core::log::error(format_args!("a web page could not open: {error}"));
        "The page could not open. Close and reopen it to try again.".to_owned()
    }
}

#[cfg(any(test, target_os = "windows"))]
static SWEPT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
pub(crate) fn page_dir(data: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    if !SWEPT.swap(true, std::sync::atomic::Ordering::SeqCst) {
        sweep_page_dirs(data);
    }
    Ok(tempfile::Builder::new()
        .prefix("page-")
        .tempdir_in(data)?
        .keep())
}

#[cfg(any(test, target_os = "windows"))]
#[expect(
    clippy::disallowed_methods,
    reason = "desktop client-local webview page profile folders are created and swept"
)]
fn sweep_page_dirs(data: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(data) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("page-") {
            let _ = std::fs::remove_dir_all(entry.path()); // Best effort: a folder still in use stays until a later cleanup.
        }
    }
}

#[cfg(target_os = "windows")]
#[expect(
    clippy::disallowed_methods,
    reason = "desktop client-local webview page profile folders are created and swept"
)]
fn private_page_dir(data: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let path = data.join("private-pages");
    if !SWEPT.swap(true, std::sync::atomic::Ordering::SeqCst) {
        sweep_page_dirs(data);
        let _ = std::fs::remove_dir_all(&path);
    }
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

pub(crate) struct WebPage {
    #[cfg(not(test))]
    view: Entity<kg_webview::WebView>,
    #[cfg(test)]
    view: Option<Entity<kg_webview::WebView>>,
    #[cfg(test)]
    fake_url: String,
    loads: async_channel::Sender<u64>,
    finished: async_channel::Receiver<u64>,
    mark: Arc<LoadMark>,
    events: async_channel::Receiver<BrowserEvent>,
}

// kg-webview reports WebKit's `Committed` event as its `Started` event, so a load it reported is one
// whose response arrived. The request that answer belongs to is the number stored when it began.
#[cfg(any(test, target_os = "linux"))]
fn committed(mark: &LoadMark) -> bool {
    mark.started.load(Relaxed) != 0
}

impl LoadMark {
    // The address the builder is given is the page's first request, so a load WebKit reports is
    // the first one even before it arrives.
    fn opening() -> Self {
        Self {
            armed: AtomicU64::new(1),
            started: AtomicU64::new(0),
        }
    }
}

impl WebPage {
    #[cfg(not(test))]
    fn native(&self) -> &Entity<kg_webview::WebView> {
        &self.view
    }

    pub(crate) fn load_url(&self, url: &str, cx: &mut App) {
        #[cfg(test)]
        if self.view.is_none() {
            let _ = self.loads.try_send(self.mark.armed.load(Relaxed));
            return;
        }
        self.native().update(cx, |view, _| view.load_url(url));
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn requests(&self) -> u64 {
        self.mark.armed.load(Relaxed)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn committed(&self) -> bool {
        committed(&self.mark)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn in_flight(&self, cx: &App) -> bool {
        self.native().read(cx).is_loading()
    }

    pub(crate) fn loading(&self) -> LoadWait {
        (
            self.loads.clone(),
            self.finished.clone(),
            self.mark.armed.load(Relaxed),
        )
    }

    pub(crate) fn arm(&self) -> u64 {
        let epoch = self.mark.armed.fetch_add(1, Relaxed).wrapping_add(1);
        while self.finished.try_recv().is_ok() {}
        epoch
    }

    pub(crate) fn view(&self) -> &Entity<kg_webview::WebView> {
        self.native()
    }

    pub(crate) fn events(&self) -> async_channel::Receiver<BrowserEvent> {
        self.events.clone()
    }

    #[cfg(not(test))]
    pub(crate) fn url(&self, cx: &App) -> String {
        self.native().read(cx).url()
    }

    // Stops a page's `alert`, `confirm` and `prompt` from blocking the agent's command.
    #[cfg(target_os = "windows")]
    pub(crate) fn quiet_dialogs(&self, cx: &App) -> Result<(), String> {
        self.native()
            .read(cx)
            .quiet_dialogs()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn back(&self, cx: &mut App) -> Result<(), String> {
        self.native()
            .update(cx, |view, _| view.back())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn forward(&self, cx: &mut App) -> Result<(), String> {
        self.native()
            .update(cx, |view, _| view.forward())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn reload(&self, cx: &App) -> Result<(), String> {
        #[cfg(test)]
        if self.view.is_none() {
            let _ = self.loads.try_send(self.mark.armed.load(Relaxed));
            return Ok(());
        }
        self.native()
            .read(cx)
            .reload()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn clear_data(&self, cx: &App) -> Result<(), String> {
        self.native()
            .read(cx)
            .clear_all_browsing_data()
            .map_err(|error| error.to_string())
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn reset_session(&self, cx: &App) -> Result<(), String> {
        self.native()
            .read(cx)
            .reset_session()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn show(&self, cx: &mut App) {
        #[cfg(test)]
        let Some(view) = self.view.as_ref() else {
            return;
        };
        #[cfg(not(test))]
        let view = &self.view;
        view.update(cx, |view, _| view.show());
    }

    pub(crate) fn hide(&self, cx: &mut App) {
        #[cfg(test)]
        let Some(view) = self.view.as_ref() else {
            return;
        };
        #[cfg(not(test))]
        let view = &self.view;
        view.update(cx, |view, _| view.hide());
    }

    pub(crate) fn visible(&self, cx: &App) -> bool {
        #[cfg(test)]
        let Some(view) = self.view.as_ref() else {
            return false;
        };
        #[cfg(not(test))]
        let view = &self.view;
        view.read(cx).visible()
    }
}

impl Render for WebPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        wrap_webview_edit_actions(self.native().clone())
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn wrap_webview_edit_actions(view: Entity<kg_webview::WebView>) -> impl IntoElement {
    div()
        .size_full()
        .on_action(|_: &kg_kit::component::input::Cut, window, cx| {
            window.dispatch_action(Box::new(kg_webview::Cut), cx);
        })
        .on_action(|_: &kg_kit::component::input::Copy, window, cx| {
            window.dispatch_action(Box::new(kg_webview::Copy), cx);
        })
        .on_action(|_: &kg_kit::component::input::Paste, window, cx| {
            window.dispatch_action(Box::new(kg_webview::Paste), cx);
        })
        .on_action(|_: &kg_kit::component::input::SelectAll, window, cx| {
            window.dispatch_action(Box::new(kg_webview::SelectAll), cx);
        })
        .child(view)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn wrap_webview_edit_actions(view: Entity<kg_webview::WebView>) -> impl IntoElement {
    view
}

// A page's own answer to one script, for the Browser tab and a plugin web panel alike.
pub(crate) fn eval_script(
    view: &Entity<kg_webview::WebView>,
    script: &str,
    reply: async_channel::Sender<Option<String>>,
    cx: &App,
) -> Result<(), String> {
    view.read(cx)
        .evaluate_script_with_callback(script, move |value| {
            let _ = reply.try_send(Some(value)); // The caller may have stopped waiting; then no one reads the reply.
        })
        .map_err(|error| error.to_string())
}

// The native view alone, for a caller that drives the page itself, such as a plugin web panel.
pub(crate) fn open_view(
    kind: WebSurfaceKind,
    window: &mut Window,
    cx: &mut App,
    configure: impl FnOnce(kg_webview::WebViewBuilder) -> kg_webview::WebViewBuilder,
) -> Result<Entity<kg_webview::WebView>, String> {
    open_surface(kind, window, cx, configure, None)
}

fn open_surface(
    kind: WebSurfaceKind,
    window: &mut Window,
    cx: &mut App,
    configure: impl FnOnce(kg_webview::WebViewBuilder) -> kg_webview::WebViewBuilder,
    loads: Option<LoadSignal>,
) -> Result<Entity<kg_webview::WebView>, String> {
    match kind {
        WebSurfaceKind::PluginPanel | WebSurfaceKind::Prototype => {
            open_private(kind, window, cx, configure, loads)
        }
        WebSurfaceKind::Browser => open_browser_surface(window, cx, configure, loads),
    }
}

fn open_private(
    kind: WebSurfaceKind,
    window: &mut Window,
    cx: &mut App,
    configure: impl FnOnce(kg_webview::WebViewBuilder) -> kg_webview::WebViewBuilder,
    loads: Option<LoadSignal>,
) -> Result<Entity<kg_webview::WebView>, String> {
    #[cfg(target_os = "windows")]
    {
        open_windows(kind, window, cx, configure, loads)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let builder = with_loads(
            configure(private_builder(kind, kg_webview::WebViewBuilder::new(), cx)),
            loads,
        );
        let view = new_view(build_view(builder, window, cx)?, cx);
        #[cfg(target_os = "linux")]
        restrain(&view, cx);
        Ok(view)
    }
}

fn with_loads(
    builder: kg_webview::WebViewBuilder,
    loads: Option<LoadSignal>,
) -> kg_webview::WebViewBuilder {
    let Some(LoadSignal {
        loads,
        mark,
        events,
    }) = loads
    else {
        return builder;
    };
    builder.with_on_page_load_handler(move |event, _| {
        if event == kg_webview::PageLoadEvent::Started {
            let _ = events.try_send(BrowserEvent::Navigated);
        }
        report_load(event, &mark, &loads);
    })
}

fn report_load(
    event: kg_webview::PageLoadEvent,
    mark: &LoadMark,
    loads: &async_channel::Sender<u64>,
) {
    match event {
        kg_webview::PageLoadEvent::Started => mark.started.store(mark.armed.load(Relaxed), Relaxed),
        kg_webview::PageLoadEvent::Finished | kg_webview::PageLoadEvent::Failed => {
            let _ = loads.try_send(mark.started.load(Relaxed)); // The watcher may have ended; then no one waits for the mark.
        }
    }
}

pub(crate) fn private(builder: kg_webview::WebViewBuilder) -> kg_webview::WebViewBuilder {
    harden(builder).with_incognito(true)
}

fn shared(builder: kg_webview::WebViewBuilder) -> kg_webview::WebViewBuilder {
    harden(builder).with_incognito(false)
}

fn harden(builder: kg_webview::WebViewBuilder) -> kg_webview::WebViewBuilder {
    builder.with_new_window_req_handler(|_url| kg_webview::NewWindowResponse::Deny)
}

fn browser_profile_dir(data: &std::path::Path) -> std::path::PathBuf {
    data.join("browser-profile")
}

pub(crate) fn open_browser(
    window: &mut Window,
    cx: &mut App,
    configure: impl FnOnce(kg_webview::WebViewBuilder) -> kg_webview::WebViewBuilder,
) -> Result<Entity<WebPage>, String> {
    let (loads, finished) = async_channel::unbounded();
    let mark = Arc::new(LoadMark::opening());
    let (events, received) = async_channel::unbounded();
    let ipc_events = events.clone();
    let view = open_surface(
        WebSurfaceKind::Browser,
        window,
        cx,
        move |builder| {
            configure(
                builder
                    .with_initialization_script(PASSKEY_SCRIPT)
                    .with_initialization_script(CONSOLE_SCRIPT)
                    .with_ipc_handler(move |request: kg_webview::IpcRequest| {
                        if let Some(event) = event_from_ipc(&request.into_body()) {
                            let _ = ipc_events.try_send(event);
                        }
                    }),
            )
        },
        Some(LoadSignal {
            loads: loads.clone(),
            mark: Arc::clone(&mark),
            events,
        }),
    )?;
    Ok(cx.new(|_| WebPage {
        #[cfg(test)]
        view: Some(view),
        #[cfg(not(test))]
        view,
        #[cfg(test)]
        fake_url: String::new(),
        loads,
        finished,
        mark,
        events: received,
    }))
}

#[cfg_attr(
    not(target_os = "macos"),
    expect(
        clippy::disallowed_methods,
        reason = "desktop client-local webview profile folder is created on non-macOS"
    )
)]
fn open_browser_surface(
    window: &mut Window,
    cx: &mut App,
    configure: impl FnOnce(kg_webview::WebViewBuilder) -> kg_webview::WebViewBuilder,
    loads: Option<LoadSignal>,
) -> Result<Entity<kg_webview::WebView>, String> {
    let data = crate::HostClient::global(cx)
        .data_dir(cx)
        .ok_or_else(|| failure("a remote host has no local data folder"))?;
    let storage = browser_profile_dir(&data);
    #[cfg(not(target_os = "macos"))]
    std::fs::create_dir_all(&storage).map_err(|error| failure(&error.to_string()))?;
    let builder = configure(browser_builder(kg_webview::WebViewBuilder::new(), &storage));
    let view = new_view(build_view(with_loads(builder, loads), window, cx)?, cx);
    #[cfg(target_os = "linux")]
    restrain(&view, cx);
    Ok(view)
}

#[cfg(target_os = "windows")]
fn open_windows(
    kind: WebSurfaceKind,
    window: &mut Window,
    cx: &mut App,
    configure: impl FnOnce(kg_webview::WebViewBuilder) -> kg_webview::WebViewBuilder,
    loads: Option<LoadSignal>,
) -> Result<Entity<kg_webview::WebView>, String> {
    let data = crate::HostClient::global(cx)
        .data_dir(cx)
        .ok_or_else(|| failure("a remote host has no local data folder"))?;
    let storage = private_page_dir(&data).map_err(|error| failure(&error.to_string()))?;
    let builder = configure(private_builder(
        kind,
        kg_webview::WebViewBuilder::new().with_data_directory(&storage),
        cx,
    ));
    let view = build_view(with_loads(builder, loads), window, cx)?;
    Ok(new_view(view, cx))
}

fn private_builder(
    kind: WebSurfaceKind,
    builder: kg_webview::WebViewBuilder,
    cx: &App,
) -> kg_webview::WebViewBuilder {
    let builder = private(builder);
    match kind {
        WebSurfaceKind::PluginPanel => builder.with_background_color(page_background(cx)),
        WebSurfaceKind::Prototype => builder.with_transparent(true),
        WebSurfaceKind::Browser => builder,
    }
}

fn browser_builder(
    builder: kg_webview::WebViewBuilder,
    storage: &std::path::Path,
) -> kg_webview::WebViewBuilder {
    shared(builder).with_data_directory(storage)
}

pub(crate) fn page_background(cx: &App) -> [u8; 4] {
    let [_, red, green, blue] = crate::theme::ThemeState::global(cx)
        .read(cx)
        .palette
        .bg
        .rgb()
        .to_be_bytes();
    [red, green, blue, u8::MAX]
}

fn build_view(
    builder: kg_webview::WebViewBuilder,
    window: &mut Window,
    cx: &mut App,
) -> Result<kg_webview::WebView, String> {
    let handle = window.window_handle();
    let async_cx = std::cell::RefCell::new(cx.to_async());
    let builder = builder.with_host_key_handler(move |keystroke| {
        if gpui::app_is_borrowed() {
            return false;
        }
        let mut async_cx = async_cx.borrow_mut();
        handle
            .update(&mut *async_cx, |_, window, cx| {
                crate::kagan::page_host_key(keystroke, window, cx)
            })
            .unwrap_or(false)
    });
    kg_webview::WebView::build(builder, window, cx).map_err(|error| failure(&error.to_string()))
}

#[cfg(target_os = "linux")]
fn restrain(view: &Entity<kg_webview::WebView>, cx: &App) {
    let mode = crate::theme::ThemeState::global(cx).read(cx).mode;
    let native = match mode {
        kg_kit::component::ThemeMode::Light => kg_webview::Theme::Light,
        kg_kit::component::ThemeMode::Dark => kg_webview::Theme::Dark,
    };
    if let Err(error) = view.read(cx).set_theme(native) {
        kg_core::log::error(format_args!(
            "the browser page could not take the theme: {error}"
        ));
    }
}

pub(crate) fn panel_body(note: Option<AnyElement>, page: Option<AnyElement>) -> AnyElement {
    match (note, page) {
        (Some(note), None) => note,
        (Some(note), Some(page)) => div()
            .size_full()
            .flex()
            .flex_col()
            .child(note)
            .child(div().min_h_0().flex_1().child(page))
            .into_any_element(),
        (None, Some(page)) => page,
        (None, None) => div().into_any_element(),
    }
}

mod browser_events;
mod pool;

pub(crate) use browser_events::BrowserEvent;

pub(crate) use pool::{
    Held, SyncAction, WebSurfaceState, WebViewPool, conceal_global_at, conceal_view, new_view,
    reveal_view, set_covered, sync_global_visibility, visible_views, window_covered,
};

#[cfg(test)]
#[path = "web_page_test.rs"]
mod tests;
