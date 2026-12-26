use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::c_ulong;

use gtk::{
    gdk,
    gio::Cancellable,
    glib::{
        self,
        translate::{FromGlibPtrFull as _, ToGlibPtr as _},
    },
    prelude::*,
};
use webkit2gtk::{
    AutoplayPolicy, CookieManagerExt as _, CookiePersistentStorage, DownloadExt as _,
    InputMethodContextExt as _, UserContentManager, WebContext, WebContextExt as _, WebView,
    WebViewExt as _, WebViewSessionState, WebsiteDataManager, WebsiteDataManagerExt as _,
    WebsiteDataManagerExtManual as _, WebsiteDataTypes, WebsitePolicies,
};
use x11::xlib;

use crate::builder::{Allowed, Page, painted_background};
use crate::pending::{Eval, Pending};
use crate::request::ProtocolHandler;
use crate::{Error, Theme, WebViewBuilder};

use super::handlers::{add_script, configure_settings, connect_drag_block, run_eval, wire};
use super::parent::X11Parent;
use super::protocol::{attach_ipc, ipc_shim, ipc_token, register_protocol};

thread_local! {
    static EPHEMERAL: RefCell<Option<WebContext>> = const { RefCell::new(None) };
    static EPHEMERAL_PROTOCOLS: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

struct X11Data {
    display: gdkx11::X11Display,
    x11_display: *mut xlib::Display,
    x11_window: c_ulong,
    gtk_window: Option<gtk::Window>,
}

impl Drop for X11Data {
    fn drop(&mut self) {
        if let Some(gtk_window) = &self.gtk_window {
            gtk_window.close();
        }
        self.display.error_trap_push();
        // SAFETY: the X11 window belongs to this connection and is not destroyed elsewhere.
        unsafe { xlib::XDestroyWindow(self.x11_display, self.x11_window) };
        self.display.error_trap_pop_ignored();
    }
}

pub(super) struct RawWebView {
    pub(super) webview: WebView,
    blank_session: Option<WebViewSessionState>,
    _context: WebContext,
    x11: X11Data,
    transparent: bool,
    pending_scripts: Pending,
    _protocol: Option<ProtocolHandler>,
}

impl RawWebView {
    fn require_window(&self) -> Result<(), Error> {
        if self.webview.window().is_some() {
            Ok(())
        } else {
            Err(crate::error::not_attached())
        }
    }

    pub(super) fn build(builder: WebViewBuilder, parent: &X11Parent) -> Result<Self, Error> {
        let WebViewBuilder {
            page,
            transparent,
            background_color,
            drag_drop,
            incognito,
            data_directory,
            handlers,
            initialization_scripts,
            ipc_handler,
            custom_protocol,
            host_key_handler: _,
        } = builder;
        let (display, xdisplay) = display_and_xdisplay()?;
        let x11_window = create_container(xdisplay, parent.window());
        let mut x11 = X11Data {
            display,
            x11_display: xdisplay,
            x11_window,
            gtk_window: None,
        };
        let (gtk_window, vbox) = create_gtk_window(x11.display.to_glib_none().0, x11_window)?;
        x11.gtk_window = Some(gtk_window.clone());

        let (context, protocol) = create_context(
            incognito,
            data_directory.as_deref(),
            page.as_ref(),
            custom_protocol,
        )?;
        let manager = UserContentManager::new();
        let policies = WebsitePolicies::builder()
            .autoplay(AutoplayPolicy::Allow)
            .build();
        let webview = WebView::builder()
            .user_content_manager(&manager)
            .web_context(&context)
            .website_policies(&policies)
            .build();
        apply_background(&webview, painted_background(transparent, background_color));
        configure_settings(&webview);
        if let Some(input_context) = webview.input_method_context() {
            input_context.set_enable_preedit(false);
        }
        let close_view = webview.clone();
        webview.connect_close(move |_| {
            // SAFETY: the view is valid for the duration of the signal.
            unsafe { close_view.destroy() };
        });
        let pending_scripts = Pending::new();
        wire(
            &webview,
            &manager,
            handlers,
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
        let blank_session = webview.session_state();
        let view = Self {
            webview,
            blank_session,
            _context: context,
            x11,
            transparent,
            pending_scripts,
            _protocol: protocol,
        };
        match page {
            Some(Page::Url(url)) => view.load_url(&url),
            Some(Page::Html(html)) => view.load_html(&html),
            None => {}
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
            painted_background(self.transparent, Some(color)),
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

    pub(super) fn reset_session(&self) -> Result<(), Error> {
        self.clear_all_browsing_data()?;
        self.webview.stop_loading();
        if let Some(state) = &self.blank_session {
            self.webview.restore_session_state(state);
        }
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
            if let Some(window) = &self.x11.gtk_window {
                window.show_all();
            }
        } else {
            self.webview.hide();
            if let Some(window) = &self.x11.gtk_window {
                window.hide();
            }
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
        let Some(window) = &self.x11.gtk_window else {
            return;
        };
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
    page: Option<&Page>,
    custom_protocol: Option<crate::request::CustomProtocol>,
) -> Result<(WebContext, Option<ProtocolHandler>), Error> {
    if incognito {
        let context = ephemeral_context();
        let protocol = if let Some((name, handler)) = custom_protocol {
            let origin = page.and_then(|page| match page {
                Page::Url(url) => crate::request::origin_of(url),
                Page::Html(_) => None,
            });
            super::protocol::register_route(&name, origin, &handler);
            if !EPHEMERAL_PROTOCOLS.with(|seen| seen.borrow().contains(&name)) {
                super::protocol::register_shared_protocol(&context, &name)?;
                EPHEMERAL_PROTOCOLS.with(|seen| {
                    seen.borrow_mut().insert(name.clone());
                });
            }
            Some(handler)
        } else {
            None
        };
        return Ok((context, protocol));
    }
    let context = if let Some(directory) = data_directory {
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
    context.connect_download_started(|_, download| download.cancel());
    context.set_automation_allowed(false);
    context.set_use_system_appearance_for_scrollbars(false);
    let protocol = if let Some((name, handler)) = custom_protocol {
        register_protocol(&context, &name, handler.clone())?;
        Some(handler)
    } else {
        None
    };
    Ok((context, protocol))
}

fn ephemeral_context() -> WebContext {
    EPHEMERAL.with(|slot| {
        let mut slot = slot.borrow_mut();
        let context = slot.get_or_insert_with(|| {
            let context = WebContext::new_ephemeral();
            context.connect_download_started(|_, download| download.cancel());
            context.set_automation_allowed(false);
            context.set_use_system_appearance_for_scrollbars(false);
            context
        });
        context.clone()
    })
}
