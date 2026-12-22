use std::rc::Rc;

use gpui::{App, Bounds, Pixels, Window};
use raw_window_handle::RawWindowHandle;

use crate::Error;
use crate::composition::Composition;

use super::parent::X11Parent;
use super::webview::RawWebView;

pub(super) struct NativeWebViewSurface {
    pub(super) common: Composition,
}

impl NativeWebViewSurface {
    pub(super) fn new(window: &Window, cx: &App) -> Result<Self, Error> {
        Ok(Self {
            common: Composition::new(window, cx)?,
        })
    }

    pub(super) fn parent(&self) -> Result<X11Parent, Error> {
        let handle = self
            .common
            .window_surface
            .platform_surface()
            .and_then(gpui::PlatformSurfaceAttachment::platform_handle)
            .map_err(Error::io)?;
        match handle.downcast::<RawWindowHandle>() {
            Ok(handle) => X11Parent::from_raw(*handle),
            Err(_) => Err(Error::UnsupportedWindowHandle),
        }
    }

    pub(super) fn set_geometry(
        &self,
        raw: &RawWebView,
        document: Bounds<Pixels>,
        visible: Bounds<Pixels>,
    ) -> Result<(), Error> {
        let scale = self.common.scale_factor();
        self.common.set_visible_bounds(visible)?;
        let child = Bounds::new(document.origin - visible.origin, document.size);
        raw.set_document_bounds(child, scale);
        Ok(())
    }

    pub(super) fn discard(self) {
        let (surface, window, cx) = self.common.into_parts();
        cx.clone()
            .spawn(async move |cx| {
                crate::composition::remove_surface_when_free(window, cx, surface.id()).await;
            })
            .detach();
    }

    pub(super) fn release(self, raw: Rc<RawWebView>) {
        detach_from_surface(&raw);
        let (surface, window, cx) = self.common.into_parts();
        cx.clone()
            .spawn(async move |cx| {
                drop(raw);
                while gtk::events_pending() {
                    gtk::main_iteration_do(false);
                }
                crate::composition::remove_surface_when_free(window, cx, surface.id()).await;
            })
            .detach();
    }
}

fn detach_from_surface(raw: &RawWebView) {
    use gdkx11::{X11Display, ffi::gdk_x11_display_get_xdisplay};
    use gtk::{glib::translate::ToGlibPtr as _, prelude::*};
    use x11::xlib;

    let container = raw.container_xid();
    let Some(display) =
        gtk::gdk::Display::default().and_then(|display| display.downcast::<X11Display>().ok())
    else {
        return;
    };
    // SAFETY: `display` is a live GdkX11Display; its Xlib connection lives as long as it.
    let xdisplay = unsafe { gdk_x11_display_get_xdisplay(display.to_glib_none().0) };
    display.error_trap_push();
    // SAFETY: A valid Xlib connection and window; errors are caught by the trap.
    unsafe {
        let root = xlib::XDefaultRootWindow(xdisplay);
        xlib::XUnmapWindow(xdisplay, container);
        xlib::XReparentWindow(xdisplay, container, root, 0, 0);
    }
    display.upcast_ref::<gtk::gdk::Display>().sync();
    display.error_trap_pop_ignored();
}
