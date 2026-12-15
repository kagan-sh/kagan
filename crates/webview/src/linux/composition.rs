use std::{cell::Cell, rc::Rc};

use gpui::{AnyWindowHandle, App, AsyncApp, Bounds, Pixels, Window, WindowCompositionSurface};
use raw_window_handle::RawWindowHandle;

use crate::Error;

use super::X11Parent;
use super::webview::RawWebView;

pub(super) struct NativeWebViewSurface {
    surface: WindowCompositionSurface,
    scale_factor: Cell<f32>,
    window: AnyWindowHandle,
    cx: AsyncApp,
}

impl NativeWebViewSurface {
    pub(super) fn new(window: &Window, cx: &App) -> Result<Self, Error> {
        let surface = window
            .enable_window_composition()
            .map_err(Error::io)?
            .create_native_surface()
            .map_err(Error::io)?;
        Ok(Self {
            surface,
            scale_factor: Cell::new(window.scale_factor()),
            window: window.window_handle(),
            cx: cx.to_async(),
        })
    }

    pub(super) fn parent(&self) -> Result<X11Parent, Error> {
        let handle = self
            .surface
            .platform_surface()
            .and_then(gpui::PlatformSurfaceAttachment::platform_handle)
            .map_err(Error::io)?;
        match handle.downcast::<RawWindowHandle>() {
            Ok(handle) => X11Parent::from_raw(*handle),
            Err(_) => Err(Error::UnsupportedWindowHandle),
        }
    }

    pub(super) fn set_scale_factor(&self, scale_factor: f32) {
        self.scale_factor.set(scale_factor);
    }

    pub(super) fn set_geometry(
        &self,
        raw: &RawWebView,
        document: Bounds<Pixels>,
        visible: Bounds<Pixels>,
    ) -> Result<(), Error> {
        let scale = self.scale_factor.get();
        self.surface
            .platform_surface()
            .map_err(Error::io)?
            .set_bounds(visible.to_device_pixels(scale))
            .map_err(Error::io)?;
        let child = Bounds::new(document.origin - visible.origin, document.size);
        raw.set_bounds(child, scale);
        Ok(())
    }

    pub(super) fn set_visible(&self, visible: bool) -> Result<(), Error> {
        self.surface
            .platform_surface()
            .map_err(Error::io)?
            .set_visible(visible)
            .map_err(Error::io)
    }

    pub(super) fn release(self, raw: Rc<RawWebView>) {
        detach_from_surface(&raw);
        self.cx
            .clone()
            .spawn(async move |cx| {
                drop(raw);
                while gtk::events_pending() {
                    gtk::main_iteration_do(false);
                }
                crate::composition::remove_surface_when_free(self.window, cx, self.surface.id())
                    .await;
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
