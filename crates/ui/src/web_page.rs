use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering::Relaxed},
};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, SharedString, Styled as _, Window, div,
};

use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

struct LoadMark {
    armed: AtomicU64,
    started: AtomicU64,
}

type LoadSignal = (async_channel::Sender<u64>, Arc<LoadMark>);

type LoadWait = (
    async_channel::Sender<u64>,
    async_channel::Receiver<u64>,
    u64,
);

const RUNTIME: &str = "This page needs the Microsoft Edge WebView2 Runtime. Download it from https://developer.microsoft.com/microsoft-edge/webview2/.";

fn hresult(code: &str) -> String {
    // `0x` and the digits stay apart in source so view-colors.sh does not treat the HRESULT as a color.
    format!("0x{code}")
}

pub(crate) fn failure(error: &str) -> String {
    if error.contains(&hresult("80070002")) || error.contains(&hresult("80040154")) {
        RUNTIME.to_owned()
    } else if error.contains("requires an X11 window") {
        "The browser needs an X11 window. On Wayland, start kagan where DISPLAY is set (XWayland) without GDK_BACKEND=wayland (e.g. GDK_BACKEND=x11)."
            .to_owned()
    } else {
        format!("The page could not open: {error}")
    }
}

#[cfg(any(test, target_os = "windows"))]
static SWEPT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(any(test, target_os = "windows"))]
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

pub(crate) struct WebPage {
    view: Entity<gpui_webview::WebView>,
    loads: async_channel::Sender<u64>,
    finished: async_channel::Receiver<u64>,
    mark: Arc<LoadMark>,
}

// wry reports WebKit's `Committed` event as its `Started` event, so a load it reported is one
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
    pub(crate) fn load_url(&self, url: &str, cx: &mut App) {
        self.view.update(cx, |view, _| view.load_url(url));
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
        use webkit2gtk::WebViewExt as _;
        use wry::WebViewExtUnix as _;
        self.view.read(cx).raw().webview().is_loading()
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

    pub(crate) fn view(&self) -> &Entity<gpui_webview::WebView> {
        &self.view
    }

    pub(crate) fn url(&self, cx: &App) -> String {
        self.view.read(cx).raw().url().unwrap_or_default()
    }

    // Stops a page's `alert`, `confirm` and `prompt` from blocking the agent's command.
    #[cfg(target_os = "windows")]
    pub(crate) fn quiet_dialogs(&self, cx: &App) -> Result<(), String> {
        use wry::WebViewExtWindows as _;
        let webview = self.view.read(cx).raw().webview();
        // SAFETY: the WebView2 settings are read on the UI thread that owns the page.
        let settings = unsafe { webview.Settings() }.map_err(|error| error.to_string())?;
        // SAFETY: the settings object belongs to this page and stays alive for the call.
        unsafe { settings.SetAreDefaultScriptDialogsEnabled(false) }
            .map_err(|error| error.to_string())
    }

    pub(crate) fn back(&self, cx: &mut App) -> Result<(), String> {
        self.view
            .update(cx, |view, _| view.back())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn forward(&self, cx: &mut App) -> Result<(), String> {
        self.view
            .update(cx, |view, _| view.forward())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn reload(&self, cx: &App) -> Result<(), String> {
        self.view
            .read(cx)
            .raw()
            .reload()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn clear_data(&self, cx: &App) -> Result<(), String> {
        self.view
            .read(cx)
            .raw()
            .clear_all_browsing_data()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn show(&self, cx: &mut App) {
        self.view.update(cx, |view, _| view.show());
    }

    pub(crate) fn hide(&self, cx: &mut App) {
        self.view.update(cx, |view, _| view.hide());
    }

    pub(crate) fn visible(&self, cx: &App) -> bool {
        self.view.read(cx).visible()
    }
}

impl Render for WebPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        self.view.clone()
    }
}

// A page's own answer to one script, for the Browser tab and a plugin web panel alike.
pub(crate) fn eval_script(
    view: &Entity<gpui_webview::WebView>,
    script: &str,
    reply: async_channel::Sender<Option<String>>,
    cx: &App,
) -> Result<(), String> {
    view.read(cx)
        .raw()
        .evaluate_script_with_callback(script, move |value| {
            let _ = reply.try_send(Some(value)); // The caller may have stopped waiting; then no one reads the reply.
        })
        .map_err(|error| error.to_string())
}

pub(crate) fn open(
    window: &mut Window,
    cx: &mut App,
    configure: impl for<'a> FnOnce(wry::WebViewBuilder<'a>) -> wry::WebViewBuilder<'a>,
) -> Result<Entity<WebPage>, String> {
    let (loads, finished) = async_channel::unbounded();
    let mark = Arc::new(LoadMark::opening());
    let view = open_view_with_loads(
        window,
        cx,
        configure,
        Some((loads.clone(), Arc::clone(&mark))),
    )?;
    Ok(cx.new(|_| WebPage {
        view,
        loads,
        finished,
        mark,
    }))
}

// The native view alone, for a caller that drives the page itself, such as a plugin web panel.
pub(crate) fn open_view(
    window: &mut Window,
    cx: &mut App,
    configure: impl for<'a> FnOnce(wry::WebViewBuilder<'a>) -> wry::WebViewBuilder<'a>,
) -> Result<Entity<gpui_webview::WebView>, String> {
    open_view_with_loads(window, cx, configure, None)
}

fn open_view_with_loads(
    window: &mut Window,
    cx: &mut App,
    configure: impl for<'a> FnOnce(wry::WebViewBuilder<'a>) -> wry::WebViewBuilder<'a>,
    loads: Option<LoadSignal>,
) -> Result<Entity<gpui_webview::WebView>, String> {
    #[cfg(target_os = "windows")]
    {
        open_windows(window, cx, configure, loads)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let builder = with_loads(configure(private(wry::WebViewBuilder::new())), loads);
        let view = build_view(builder, window, cx)?;
        #[cfg(target_os = "linux")]
        restrain(&view, cx);
        Ok(cx.new(|_| view))
    }
}

fn with_loads(
    builder: wry::WebViewBuilder<'_>,
    loads: Option<LoadSignal>,
) -> wry::WebViewBuilder<'_> {
    let Some((loads, mark)) = loads else {
        return builder;
    };
    builder.with_on_page_load_handler(move |event, _| match event {
        wry::PageLoadEvent::Started => mark.started.store(mark.armed.load(Relaxed), Relaxed),
        wry::PageLoadEvent::Finished => {
            let _ = loads.try_send(mark.started.load(Relaxed)); // The watcher may have ended; then no one waits for the mark.
        }
    })
}

pub(crate) fn private(builder: wry::WebViewBuilder<'_>) -> wry::WebViewBuilder<'_> {
    harden(builder).with_incognito(true)
}

fn shared(builder: wry::WebViewBuilder<'_>) -> wry::WebViewBuilder<'_> {
    harden(builder).with_incognito(false)
}

fn harden(builder: wry::WebViewBuilder<'_>) -> wry::WebViewBuilder<'_> {
    builder
        .with_new_window_req_handler(|_url, _features| wry::NewWindowResponse::Deny)
        .with_download_started_handler(|_url, _path| false)
}

fn browser_profile_dir(data: &std::path::Path) -> std::path::PathBuf {
    data.join("browser-profile")
}

pub(crate) fn open_browser(
    window: &mut Window,
    cx: &mut App,
    configure: impl for<'a> FnOnce(wry::WebViewBuilder<'a>) -> wry::WebViewBuilder<'a>,
) -> Result<Entity<WebPage>, String> {
    let (loads, finished) = async_channel::unbounded();
    let mark = Arc::new(LoadMark::opening());
    let view = open_browser_view(window, cx, configure, (loads.clone(), Arc::clone(&mark)))?;
    Ok(cx.new(|_| WebPage {
        view,
        loads,
        finished,
        mark,
    }))
}

fn open_browser_view(
    window: &mut Window,
    cx: &mut App,
    configure: impl for<'a> FnOnce(wry::WebViewBuilder<'a>) -> wry::WebViewBuilder<'a>,
    loads: LoadSignal,
) -> Result<Entity<gpui_webview::WebView>, String> {
    let data = kg_core::Workspace::global(cx)
        .read(cx)
        .data_dir()
        .to_owned();
    let storage = browser_profile_dir(&data);
    #[cfg(target_os = "linux")]
    ensure_browser_display(window)?;
    #[cfg(not(target_os = "macos"))]
    std::fs::create_dir_all(&storage).map_err(|error| failure(&error.to_string()))?;
    let mut context = wry::WebContext::new(Some(storage));
    let builder = configure(shared(wry::WebViewBuilder::new_with_web_context(
        &mut context,
    )));
    let view = build_view(with_loads(builder, Some(loads)), window, cx)?;
    #[cfg(target_os = "linux")]
    restrain(&view, cx);
    Ok(cx.new(|_| view))
}

#[cfg(target_os = "linux")]
fn ensure_browser_display(window: &Window) -> Result<(), String> {
    match wry::raw_window_handle::HasWindowHandle::window_handle(window)
        .map_err(|error| failure(&error.to_string()))?
        .as_raw()
    {
        wry::raw_window_handle::RawWindowHandle::Xcb(_)
        | wry::raw_window_handle::RawWindowHandle::Xlib(_) => {}
        _ => {
            return Err(failure(
                "WebView on Linux requires an X11 window; start the application where DISPLAY is set",
            ));
        }
    }
    if !gtk::is_initialized_main_thread() {
        gtk::gdk::set_allowed_backends("x11");
        gtk::init().map_err(|error| failure(&error.to_string()))?;
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn open_windows(
    window: &mut Window,
    cx: &mut App,
    configure: impl for<'a> FnOnce(wry::WebViewBuilder<'a>) -> wry::WebViewBuilder<'a>,
    loads: Option<LoadSignal>,
) -> Result<Entity<gpui_webview::WebView>, String> {
    let data = kg_core::Workspace::global(cx)
        .read(cx)
        .data_dir()
        .to_owned();
    let storage = page_dir(&data).map_err(|error| failure(&error.to_string()))?;
    let mut context = wry::WebContext::new(Some(storage.clone()));
    let builder = configure(private(wry::WebViewBuilder::new_with_web_context(
        &mut context,
    )));
    let mut view = match build_view(with_loads(builder, loads), window, cx) {
        Ok(view) => view,
        Err(error) => {
            let _ = std::fs::remove_dir_all(&storage); // Best effort: the storage folder is temporary, from this failed build.
            return Err(error);
        }
    };
    view.remove_user_data_when_closed(storage);
    Ok(cx.new(|_| view))
}

fn build_view(
    builder: wry::WebViewBuilder<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Result<gpui_webview::WebView, String> {
    gpui_webview::WebView::build(builder, window, cx).map_err(|error| failure(&error.to_string()))
}

// Linux pages cannot use the camera or microphone, and a script dialog cannot stall the window.
#[cfg(target_os = "linux")]
fn restrain(view: &gpui_webview::WebView, cx: &App) {
    use webkit2gtk::{
        FileChooserRequestExt as _, PermissionRequestExt as _, SettingsExt as _, WebViewExt as _,
    };
    use wry::WebViewExtUnix as _;

    let page = view.raw().webview();
    if let Some(settings) = page.settings() {
        settings.set_allow_modal_dialogs(false);
        settings.set_enable_media_stream(false);
        settings.set_enable_webrtc(false);
        settings.set_javascript_can_open_windows_automatically(false);
    }
    page.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    page.connect_script_dialog(|_, dialog| {
        match dialog.dialog_type() {
            webkit2gtk::ScriptDialogType::Confirm
            | webkit2gtk::ScriptDialogType::BeforeUnloadConfirm => {
                dialog.confirm_set_confirmed(false);
            }
            webkit2gtk::ScriptDialogType::Prompt => dialog.prompt_set_text(""),
            _ => {}
        }
        true
    });
    page.connect_run_file_chooser(|_, request| {
        request.cancel();
        true
    });
    let mode = crate::theme::ThemeState::global(cx).read(cx).mode;
    let native = match mode {
        gpui_kit::component::ThemeMode::Light => wry::Theme::Light,
        gpui_kit::component::ThemeMode::Dark => wry::Theme::Dark,
    };
    if let Err(error) = view.set_theme(native) {
        eprintln!("kg: the browser page could not take the theme: {error}");
    }
}

// A per-plugin `WKWebsiteDataStore` needs macOS 14 or later. Older versions keep the page private.
#[cfg(target_os = "macos")]
pub(crate) const STORE_NEEDS_MACOS: &str = "Saving page data needs macOS 14 or later.";

#[cfg(target_os = "macos")]
pub(crate) use kg_plugins::macos_major;

// Keeps the store id only on macOS 14 or later. Older systems get None, so the page stays private.
#[cfg(target_os = "macos")]
#[must_use]
pub(crate) fn durable_store(store: Option<[u8; 16]>, major: u32) -> Option<[u8; 16]> {
    store.filter(|_| major >= 14)
}

// Gives a page its own durable store. Run it after `page::private`: a durable store needs
// incognito off, and the last call wins.
pub(crate) fn with_store(
    builder: wry::WebViewBuilder<'_>,
    store: Option<[u8; 16]>,
) -> wry::WebViewBuilder<'_> {
    #[cfg(target_os = "macos")]
    {
        use wry::WebViewBuilderExtDarwin as _;
        match durable_store(store, macos_major()) {
            Some(id) => builder.with_incognito(false).with_data_store_identifier(id),
            None => builder,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = store;
        builder
    }
}

pub(crate) enum SyncAction {
    Keep { visible: bool },
    Evict,
}

pub(crate) struct Held<K, M> {
    pub(crate) key: K,
    pub(crate) view: Option<Entity<gpui_webview::WebView>>,
    pub(crate) note: Option<String>,
    pub(crate) meta: M,
}

pub(crate) struct WebViewPool<K, M> {
    pub(crate) pages: Vec<Held<K, M>>,
}

impl<K, M> Default for WebViewPool<K, M> {
    fn default() -> Self {
        Self { pages: Vec::new() }
    }
}

impl<K: 'static, M: 'static> gpui_kit::Global for WebViewPool<K, M> {}

impl<K: Eq, M> WebViewPool<K, M> {
    pub(crate) fn find(&self, key: &K) -> Option<usize> {
        self.pages.iter().position(|page| &page.key == key)
    }

    pub(crate) fn save(&mut self, index: Option<usize>, slot: Held<K, M>) {
        if let Some(index) = index {
            self.pages[index] = slot;
        } else {
            self.pages.push(slot);
        }
    }

    pub(crate) fn evict_oldest_by(
        &mut self,
        limit: usize,
        mut order: impl FnMut(&Held<K, M>) -> u64,
        cx: &mut App,
    ) {
        if self.pages.is_empty() || self.pages.len() < limit {
            return;
        }
        let oldest = self
            .pages
            .iter()
            .enumerate()
            .min_by_key(|(_, page)| order(page))
            .map_or(0, |(index, _)| index);
        let dropped = self.pages.remove(oldest);
        if let Some(view) = dropped.view {
            conceal_view(&view, cx);
        }
    }

    pub(crate) fn sync_visibility(
        &mut self,
        mut classify: impl FnMut(&mut Held<K, M>) -> SyncAction,
        cx: &mut App,
    ) {
        let mut evict = Vec::new();
        let mut updates = Vec::with_capacity(self.pages.len());
        for (index, page) in self.pages.iter_mut().enumerate() {
            let action = classify(page);
            let want = matches!(action, SyncAction::Keep { visible: true });
            if let Some(view) = page.view.clone() {
                updates.push((view, want));
            }
            if matches!(action, SyncAction::Evict) {
                evict.push(index);
            }
        }
        for (view, want) in updates {
            set_visible(&view, want, cx);
        }
        for index in evict.into_iter().rev() {
            self.pages.remove(index);
        }
    }
}

fn set_visible(view: &Entity<gpui_webview::WebView>, want: bool, cx: &mut App) {
    if view.read(cx).visible() != want {
        view.update(cx, |view, _| if want { view.show() } else { view.hide() });
    }
}

pub(crate) fn reveal_view(view: &Entity<gpui_webview::WebView>, cx: &mut App) {
    set_visible(view, true, cx);
}

pub(crate) fn conceal_view(view: &Entity<gpui_webview::WebView>, cx: &mut App) {
    set_visible(view, false, cx);
}

pub(crate) fn conceal_global_at<K: 'static, M: 'static>(cx: &mut App, index: usize) {
    if let Some(view) = cx.default_global::<WebViewPool<K, M>>().pages[index]
        .view
        .clone()
    {
        conceal_view(&view, cx);
    }
}

pub(crate) fn sync_global_visibility<K: Eq + 'static, M: 'static>(
    cx: &mut App,
    classify: impl FnMut(&mut Held<K, M>) -> SyncAction,
) {
    if !cx.has_global::<WebViewPool<K, M>>() {
        return;
    }
    let mut pool = WebViewPool {
        pages: std::mem::take(&mut cx.default_global::<WebViewPool<K, M>>().pages),
    };
    pool.sync_visibility(classify, cx);
    cx.default_global::<WebViewPool<K, M>>().pages = pool.pages;
}

pub(crate) fn note_banner(id: ElementId, note: &str, fill: bool, cx: &App) -> AnyElement {
    div()
        .w_full()
        .when(fill, gpui_kit::Styled::flex_1)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id(id)
                .ui_observe_as(Facts {
                    role: Role::Label,
                    ..Facts::button(note.to_owned())
                })
                .type_caption(cx)
                .text_color(cx.theme().danger)
                .child(SharedString::from(note.to_owned())),
        )
        .into_any_element()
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

#[cfg(test)]
#[path = "web_page_test.rs"]
mod tests;
