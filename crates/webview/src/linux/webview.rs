use std::ffi::c_ulong;

use gtk::{
    gdk,
    gio::{self, Cancellable},
    glib::{
        self,
        translate::{FromGlibPtrFull as _, ToGlibPtr as _},
    },
    prelude::*,
};
use javascriptcore::ValueExt as _;
use webkit2gtk::{
    AutoplayPolicy, CookieManagerExt as _, CookiePersistentStorage, DownloadExt as _,
    FileChooserRequestExt as _, InputMethodContextExt as _, LoadEvent,
    NavigationPolicyDecisionExt as _, PermissionRequestExt as _, PolicyDecisionExt as _,
    PolicyDecisionType, ResponsePolicyDecisionExt, ScriptDialogType, SecurityManagerExt as _,
    SettingsExt as _, URIRequestExt as _, URIResponseExt as _, URISchemeRequest,
    URISchemeRequestExt as _, URISchemeResponse, URISchemeResponseExt as _,
    UserContentInjectedFrames, UserContentManager, UserContentManagerExt as _, UserScript,
    UserScriptInjectionTime, WebContext, WebContextExt as _, WebView, WebViewExt as _,
    WebsiteDataManager, WebsiteDataManagerExt as _, WebsiteDataManagerExtManual as _,
    WebsiteDataTypes, WebsitePolicies,
};
use x11::xlib;

use crate::pending::{Eval, Pending};
use crate::{
    Allowed, CustomProtocol, Error, IpcRequest, PageLoadEvent, Request, Response, Theme,
    WebViewBuilder,
};

use super::X11Parent;

fn ipc_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!(
        "{:x}-{:x}-{:x}",
        std::process::id(),
        nanos,
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn ipc_shim(token: &str) -> String {
    format!(
        "Object.defineProperty(window, 'ipc', {{ value: Object.freeze({{ postMessage: function(x) {{ if (window.top !== window) return; window.webkit.messageHandlers['ipc'].postMessage('{token}\\n' + x) }} }}) }})"
    )
}

pub(crate) fn ipc_body(value: &str, token: &str) -> Option<String> {
    value
        .strip_prefix(token)?
        .strip_prefix('\n')
        .map(str::to_owned)
}

struct X11Data {
    x11_display: *mut xlib::Display,
    x11_window: c_ulong,
    gtk_window: gtk::Window,
}

impl Drop for X11Data {
    fn drop(&mut self) {
        // SAFETY: the X11 window belongs to this connection and is not destroyed elsewhere.
        unsafe { xlib::XDestroyWindow(self.x11_display, self.x11_window) };
        self.gtk_window.close();
    }
}

pub(super) struct RawWebView {
    pub(super) webview: WebView,
    _context: WebContext,
    x11: X11Data,
    transparent: bool,
    pending_scripts: Pending,
}

impl RawWebView {
    fn require_window(&self) -> Result<(), Error> {
        if self.webview.window().is_some() {
            Ok(())
        } else {
            Err(crate::not_attached())
        }
    }

    pub(super) fn build(builder: WebViewBuilder, parent: &X11Parent) -> Result<Self, Error> {
        let WebViewBuilder {
            url,
            html,
            transparent,
            background_color,
            drag_drop,
            incognito,
            data_directory,
            navigation_handler,
            file_dialog: _,
            initialization_scripts,
            ipc_handler,
            custom_protocol,
            new_window_handler,
            page_load_handler,
            termination_handler: _,
            host_key_handler: _,
        } = builder;
        let (display, xdisplay) = display_and_xdisplay()?;
        let x11_window = create_container(xdisplay, parent.window());
        let (gtk_window, vbox) = create_gtk_window(display.to_glib_none().0, x11_window)?;
        let x11 = X11Data {
            x11_display: xdisplay,
            x11_window,
            gtk_window: gtk_window.clone(),
        };

        let context = create_context(incognito, data_directory.as_deref(), custom_protocol)?;
        context.connect_download_started(|_, download| download.cancel());
        let manager = UserContentManager::new();
        let policies = WebsitePolicies::builder()
            .autoplay(AutoplayPolicy::Allow)
            .build();
        let webview = WebView::builder()
            .user_content_manager(&manager)
            .web_context(&context)
            .website_policies(&policies)
            .build();
        apply_background(
            &webview,
            crate::painted_background(transparent, background_color),
        );
        configure_settings(&webview);
        if let Some(input_context) = webview.input_method_context() {
            input_context.set_enable_preedit(false);
        }
        let pending_scripts = Pending::new();
        wire(
            &webview,
            &manager,
            navigation_handler,
            new_window_handler,
            page_load_handler,
            &initialization_scripts,
            pending_scripts.clone(),
        );
        if drag_drop == Allowed::No {
            connect_drag_block(&webview);
        }
        if let Some(ipc_handler) = ipc_handler {
            let token = ipc_token();
            let shim = ipc_shim(&token);
            attach_ipc(&webview, &manager, ipc_handler, token);
            add_script(&manager, &shim);
        }
        vbox.pack_start(&webview, true, true, 0);
        let view = Self {
            webview,
            _context: context,
            x11,
            transparent,
            pending_scripts,
        };
        if let Some(url) = url {
            view.webview.load_uri(&url);
        } else if let Some(html) = html {
            view.webview.load_html(&html, None);
        }
        gtk_window.show_all();
        Ok(view)
    }

    pub(super) fn load_url(&self, url: &str) {
        self.webview.load_uri(url);
    }

    pub(super) fn load_html(&self, html: &str) {
        self.webview.load_html(html, None);
    }

    pub(super) fn set_background_color(&self, color: [u8; 4]) -> Result<(), Error> {
        self.require_window()?;
        apply_background(
            &self.webview,
            crate::painted_background(self.transparent, Some(color)),
        );
        Ok(())
    }

    raw_eval_method!();

    pub(super) fn url(&self) -> String {
        self.webview.uri().map_or_default(|uri| uri.to_string())
    }

    pub(super) fn reload(&self) -> Result<(), Error> {
        self.require_window()?;
        self.webview.reload();
        Ok(())
    }

    pub(super) fn go_back(&self) -> Result<(), Error> {
        self.require_window()?;
        self.webview.go_back();
        Ok(())
    }

    pub(super) fn go_forward(&self) -> Result<(), Error> {
        self.require_window()?;
        self.webview.go_forward();
        Ok(())
    }

    pub(super) fn clear_all_browsing_data(&self) -> Result<(), Error> {
        self.require_window()?;
        let context = self
            .webview
            .context()
            .ok_or_else(|| Error::io("the page has no context"))?;
        let manager = context
            .website_data_manager()
            .ok_or_else(|| Error::io("the page has no data manager"))?;
        manager.clear(
            WebsiteDataTypes::ALL,
            glib::TimeSpan::from_seconds(0),
            None::<&Cancellable>,
            |_| {},
        );
        Ok(())
    }

    pub(super) fn set_visible(&self, visible: bool) {
        // SAFETY: the X11 window belongs to this connection.
        unsafe {
            if visible {
                xlib::XMapWindow(self.x11.x11_display, self.x11.x11_window);
            } else {
                xlib::XUnmapWindow(self.x11.x11_display, self.x11.x11_window);
            }
        }
        if visible {
            self.webview.show_all();
            self.x11.gtk_window.show_all();
        } else {
            self.webview.hide();
            self.x11.gtk_window.hide();
        }
    }

    pub(super) fn focus(&self) -> Result<(), Error> {
        self.require_window()?;
        self.webview.grab_focus();
        Ok(())
    }

    pub(super) fn is_loading(&self) -> bool {
        self.webview.is_loading()
    }

    pub(super) fn set_document_bounds(&self, bounds: gpui::Bounds<gpui::Pixels>, scale: f32) {
        let gdk_scale = i64::from(self.webview.scale_factor().max(1));
        let device = bounds.to_device_pixels(scale);
        let to_logical = |value: gpui::DevicePixels| logical_pixels(value, gdk_scale);
        let (x, y) = (to_logical(device.origin.x), to_logical(device.origin.y));
        let (width, height) = (
            to_logical(device.size.width),
            to_logical(device.size.height),
        );
        let window = &self.x11.gtk_window;
        window.move_(x, y);
        if let Some(gdk_window) = window.window() {
            gdk_window.resize(width, height);
        }
        window.size_allocate(&gtk::Allocation::new(0, 0, width, height));
    }

    pub(super) fn match_scale_factor(&self, scale_factor: f32, zoom: f64) {
        let gdk_scale = self.webview.scale_factor().max(1);
        self.webview
            .set_zoom_level(f64::from(scale_factor) / f64::from(gdk_scale) * zoom);
    }

    pub(super) fn widget(&self) -> gtk::Widget {
        self.webview.clone().upcast()
    }

    pub(super) fn container_xid(&self) -> c_ulong {
        self.x11.x11_window
    }
}

impl Drop for RawWebView {
    fn drop(&mut self) {
        // SAFETY: destroying the GTK widget ends its X11 windows and signal handlers.
        unsafe { self.webview.destroy() };
    }
}

pub(super) fn set_theme(theme: Theme) -> Result<(), Error> {
    let settings =
        gtk::Settings::default().ok_or_else(|| Error::io("there is no default GTK settings"))?;
    settings.set_gtk_application_prefer_dark_theme(matches!(theme, Theme::Dark));
    Ok(())
}

fn apply_background(webview: &WebView, background: Option<[u8; 4]>) {
    if let Some([red, green, blue, alpha]) = background {
        webview.set_background_color(&gdk::RGBA::new(
            f64::from(red) / 255.0,
            f64::from(green) / 255.0,
            f64::from(blue) / 255.0,
            f64::from(alpha) / 255.0,
        ));
    }
}

pub(crate) fn logical_pixels(value: gpui::DevicePixels, gdk_scale: i64) -> i32 {
    let value = i64::from(value.0);
    let quotient = value.div_euclid(gdk_scale);
    let remainder = value.rem_euclid(gdk_scale);
    let rounded = if remainder * 2 >= gdk_scale {
        quotient + 1
    } else {
        quotient
    };
    i32::try_from(rounded).unwrap_or(0)
}

fn display_and_xdisplay() -> Result<(gdkx11::X11Display, *mut xlib::Display), Error> {
    let display = gdk::Display::default()
        .and_then(|display| display.downcast::<gdkx11::X11Display>().ok())
        .ok_or_else(|| Error::io("there is no X11 display"))?;
    // SAFETY: the display is a live GdkX11Display; its Xlib connection lives as long as it.
    let xdisplay = unsafe { gdkx11::ffi::gdk_x11_display_get_xdisplay(display.to_glib_none().0) };
    Ok((display, xdisplay))
}

fn create_container(xdisplay: *mut xlib::Display, parent: c_ulong) -> c_ulong {
    // SAFETY: valid Xlib connection and parent window.
    let window = unsafe { xlib::XCreateSimpleWindow(xdisplay, parent, 0, 0, 1, 1, 0, 0, 0) };
    // SAFETY: valid Xlib connection and created window.
    unsafe { xlib::XMapWindow(xdisplay, window) };
    window
}

fn create_gtk_window(
    display: *mut gdkx11::ffi::GdkX11Display,
    x11_window: c_ulong,
) -> Result<(gtk::Window, gtk::Box), Error> {
    // SAFETY: the display and window are valid X11 objects.
    let gdk_window =
        unsafe { gdkx11::ffi::gdk_x11_window_foreign_new_for_display(display, x11_window) };
    if gdk_window.is_null() {
        return Err(Error::io("could not wrap the X11 window"));
    }
    // SAFETY: the pointer came from GDK and is non-null.
    let gdk_window = unsafe { gdk::Window::from_glib_full(gdk_window) };
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    let weak = gtk::prelude::ObjectExt::downgrade(&gdk_window);
    window.connect_realize(move |window| {
        if let Some(gdk_window) = weak.upgrade() {
            window.set_window(gdk_window);
        }
    });
    window.set_has_window(true);
    window.realize();
    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
    window.add(&vbox);
    Ok((window, vbox))
}

fn create_context(
    incognito: bool,
    data_directory: Option<&std::path::Path>,
    custom_protocol: Option<CustomProtocol>,
) -> Result<WebContext, Error> {
    let context = if incognito {
        WebContext::new_ephemeral()
    } else if let Some(directory) = data_directory {
        let directory = directory.to_string_lossy();
        let manager = WebsiteDataManager::builder()
            .base_cache_directory(directory.clone())
            .base_data_directory(directory.clone())
            .build();
        if let Some(cookie_manager) = manager.cookie_manager() {
            let path = std::path::Path::new(directory.as_ref()).join("cookies");
            cookie_manager
                .set_persistent_storage(&path.to_string_lossy(), CookiePersistentStorage::Text);
        }
        WebContext::builder().website_data_manager(&manager).build()
    } else {
        WebContext::builder().build()
    };
    context.set_automation_allowed(false);
    context.set_use_system_appearance_for_scrollbars(false);
    if let Some((name, handler)) = custom_protocol {
        register_protocol(&context, &name, handler)?;
    }
    Ok(context)
}

fn register_protocol(
    context: &WebContext,
    name: &str,
    handler: Box<dyn Fn(Request) -> Response + Send + Sync>,
) -> Result<(), Error> {
    let security_manager = context
        .security_manager()
        .ok_or_else(|| Error::io("the page context has no security manager"))?;
    security_manager.register_uri_scheme_as_secure(name);
    context.register_uri_scheme(name, move |request| {
        respond_protocol(request, &*handler);
    });
    Ok(())
}

fn respond_protocol(
    request: &URISchemeRequest,
    handler: &(dyn Fn(Request) -> Response + Send + Sync),
) {
    let Some(uri) = request.uri() else {
        let mut error = glib::Error::new(glib::FileError::Exist, "Could not get uri.");
        request.finish_error(&mut error);
        return;
    };
    let method = request
        .http_method()
        .map_or_else(|| "GET".to_owned(), |method| method.to_string());
    let response = handler(Request::new(method, uri.to_string()));
    let length = i64::try_from(response.body.len()).unwrap_or(i64::MAX);
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from(&response.body));
    let scheme_response = URISchemeResponse::new(&stream, length);
    scheme_response.set_status(u32::from(response.status), None);
    if let Some(content_type) = response.header("Content-Type") {
        scheme_response.set_content_type(content_type);
    }
    let headers = soup::MessageHeaders::new(soup::MessageHeadersType::Response);
    for (name, value) in &response.headers {
        headers.append(name, value);
    }
    scheme_response.set_http_headers(headers);
    request.finish_with_response(&scheme_response);
}

fn configure_settings(webview: &WebView) {
    if let Some(settings) = webkit2gtk::WebViewExt::settings(webview) {
        settings.set_enable_webgl(true);
        settings.set_enable_webaudio(true);
        settings.set_enable_page_cache(true);
        settings.set_allow_modal_dialogs(false);
        settings.set_enable_media_stream(false);
        settings.set_enable_webrtc(false);
        settings.set_javascript_can_open_windows_automatically(false);
        #[cfg(debug_assertions)]
        settings.set_enable_developer_extras(true);
    }
}

fn wire(
    webview: &WebView,
    manager: &UserContentManager,
    navigation_handler: Option<Box<dyn Fn(String) -> bool>>,
    new_window_handler: Option<Box<dyn Fn(String) -> crate::NewWindowResponse>>,
    page_load_handler: Option<Box<dyn Fn(PageLoadEvent, String)>>,
    initialization_scripts: &[String],
    pending_scripts: Pending,
) {
    let close_view = webview.clone();
    webview.connect_close(move |_| {
        // SAFETY: the view is valid for the duration of the signal.
        unsafe { close_view.destroy() };
    });
    let page_load_handler =
        page_load_handler.map(std::rc::Rc::<dyn Fn(PageLoadEvent, String)>::from);
    connect_loads(webview, page_load_handler, pending_scripts);
    if let Some(handler) = navigation_handler {
        webview.connect_decide_policy(move |_view, decision, decision_type| {
            if decision_type != PolicyDecisionType::NavigationAction {
                return false;
            }
            let Some(policy) = decision.dynamic_cast_ref::<webkit2gtk::NavigationPolicyDecision>()
            else {
                return false;
            };
            let Some(uri) = navigation_uri(policy) else {
                return false;
            };
            if handler(uri) {
                policy.use_();
            } else {
                policy.ignore();
            }
            true
        });
    }
    if let Some(handler) = new_window_handler {
        webview.connect_create(move |_view, action| {
            let url = action
                .request()
                .and_then(|request| request.uri())
                .map_or_default(|uri| uri.to_string());
            let _ = handler(url);
            None
        });
    }
    webview.connect_permission_request(|_view, request| {
        request.deny();
        true
    });
    webview.connect_script_dialog(|_view, dialog| {
        match dialog.dialog_type() {
            ScriptDialogType::Confirm | ScriptDialogType::BeforeUnloadConfirm => {
                dialog.confirm_set_confirmed(false);
            }
            ScriptDialogType::Prompt => dialog.prompt_set_text(""),
            _ => {}
        }
        true
    });
    webview.connect_run_file_chooser(|_view, request| {
        request.cancel();
        true
    });
    for script in initialization_scripts {
        add_script(manager, script);
    }
}

fn navigation_uri(policy: &webkit2gtk::NavigationPolicyDecision) -> Option<String> {
    let action = policy.navigation_action()?;
    let request = action.request()?;
    request.uri().map(|uri| uri.to_string())
}

fn run_eval(webview: &WebView, eval: Eval) {
    let Eval { script, callback } = eval;
    match callback {
        Some(callback) => {
            webview.run_javascript(&script, None::<&Cancellable>, move |result| {
                let value = result
                    .ok()
                    .and_then(|result| result.js_value())
                    .and_then(|value| value.to_json(0))
                    .map_or_default(|value| value.to_string());
                callback(value);
            });
        }
        None => {
            webview.run_javascript(&script, None::<&Cancellable>, |_| {});
        }
    }
}

fn connect_loads(
    webview: &WebView,
    page_load_handler: Option<std::rc::Rc<dyn Fn(PageLoadEvent, String)>>,
    pending_scripts: Pending,
) {
    let changed = page_load_handler.clone();
    webview.connect_load_changed(move |webview, event| {
        let url = webview.uri().map_or_default(|uri| uri.to_string());
        match event {
            LoadEvent::Committed => {
                if let Some(handler) = &changed {
                    handler(PageLoadEvent::Started, url);
                }
                if let Some(scripts) = pending_scripts.take() {
                    for eval in scripts {
                        run_eval(webview, eval);
                    }
                }
            }
            LoadEvent::Finished => {
                if let Some(handler) = &changed {
                    handler(PageLoadEvent::Finished, url);
                }
            }
            _ => {}
        }
    });
    let Some(handler) = page_load_handler else {
        return;
    };
    let failed = handler.clone();
    webview.connect_load_failed(move |_webview, _event, uri, error| {
        if error_is_cancelled(error) {
            return false;
        }
        failed(PageLoadEvent::Failed, uri.to_owned());
        false
    });
    webview.connect_decide_policy(move |_view, decision, decision_type| {
        if decision_type != PolicyDecisionType::Response {
            return false;
        }
        let Some(policy) = decision.dynamic_cast_ref::<webkit2gtk::ResponsePolicyDecision>() else {
            return false;
        };
        let Some(response) = policy.response() else {
            return false;
        };
        let status = u16::try_from(response.status_code()).unwrap_or(0);
        if crate::failed_response(status) {
            handler(
                PageLoadEvent::Failed,
                response.uri().map_or_default(|uri| uri.to_string()),
            );
        }
        false
    });
}

fn error_is_cancelled(error: &glib::Error) -> bool {
    use glib::error::ErrorDomain as _;
    let code = if let Some(kind) = error.kind::<webkit2gtk::NetworkError>() {
        kind.code()
    } else if let Some(kind) = error.kind::<webkit2gtk::PolicyError>() {
        kind.code()
    } else {
        0
    };
    crate::linux_error_is_cancelled(error.domain().as_str().as_str(), code)
}

fn attach_ipc(
    webview: &WebView,
    manager: &UserContentManager,
    handler: Box<dyn Fn(IpcRequest)>,
    token: String,
) {
    let weak = webview.downgrade();
    manager.connect_script_message_received(None, move |_manager, message| {
        let Some(webview) = weak.upgrade() else {
            return;
        };
        let Some(value) = message.js_value() else {
            return;
        };
        let Some(body) = ipc_body(&value.to_string(), &token) else {
            return;
        };
        let uri = webview.uri().map_or_default(|uri| uri.to_string());
        handler(IpcRequest::new(uri, body));
    });
    manager.register_script_message_handler("ipc");
}

fn add_script(manager: &UserContentManager, script: &str) {
    let script = UserScript::new(
        script,
        UserContentInjectedFrames::TopFrame,
        UserScriptInjectionTime::Start,
        &[],
        &[],
    );
    manager.add_script(&script);
}

fn connect_drag_block(webview: &WebView) {
    webview.connect_drag_data_received(|_, _, _, _, _, _, _| {});
    webview.connect_drag_motion(|_, _, _, _, _| true);
    webview.connect_drag_drop(|_, _, _, _, _| true);
}
