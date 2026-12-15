use std::{cell::Cell, rc::Rc};

use gpui::{AnyWindowHandle, AsyncApp, Bounds, Pixels, Window, WindowCompositionSurface};
use objc2::rc::Retained;
use objc2_app_kit::NSView;
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::Error;

use super::webview::RawWebView;

pub(super) struct NativeWebViewSurface {
    surface: WindowCompositionSurface,
    original_parent: Retained<NSView>,
    scale_factor: Cell<f32>,
    window: AnyWindowHandle,
    cx: AsyncApp,
}

impl NativeWebViewSurface {
    pub(super) fn new(raw: &RawWebView, window: &Window, cx: &gpui::App) -> Result<Self, Error> {
        let composition = window.enable_window_composition().map_err(Error::io)?;
        let surface = composition.create_native_surface().map_err(Error::io)?;
        let attached = (|| {
            let handle = surface
                .platform_surface()
                .map_err(Error::io)?
                .platform_handle()
                .map_err(Error::io)?;
            let parent = *handle
                .downcast::<usize>()
                .map_err(|_| Error::io("native surface is not an AppKit view"))?;
            if parent == 0 {
                return Err(Error::io("native surface has no AppKit view"));
            }
            let original_parent = raw
                .parent_view()
                .ok_or_else(|| Error::io("WebView has no parent"))?;
            // SAFETY: the composition surface owns this AppKit view on the main thread.
            raw.set_window_attached(unsafe { &*(parent as *const NSView) });
            Ok::<_, Error>(original_parent)
        })();
        match attached {
            Ok(original_parent) => Ok(Self {
                surface,
                original_parent,
                scale_factor: Cell::new(window.scale_factor()),
                window: window.window_handle(),
                cx: cx.to_async(),
            }),
            Err(error) => {
                if let Ok(composition) = window.enable_window_composition() {
                    let _ = composition.remove_surface(surface.id());
                }
                Err(error)
            }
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
            .set_bounds(visible_device_bounds(visible, scale))
            .map_err(Error::io)?;
        raw.set_frame(document_rect(document, visible));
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
        self.cx
            .clone()
            .spawn(async move |cx| {
                raw.set_window_attached(&self.original_parent);
                crate::composition::remove_surface_when_free(self.window, cx, self.surface.id())
                    .await;
            })
            .detach();
    }
}

pub(crate) fn visible_device_bounds(
    visible: Bounds<Pixels>,
    scale: f32,
) -> Bounds<gpui::DevicePixels> {
    visible.to_device_pixels(scale)
}

pub(crate) fn document_rect(document: Bounds<Pixels>, visible: Bounds<Pixels>) -> NSRect {
    let offset = document.origin - visible.origin;
    document_frame(
        f64::from(offset.x),
        f64::from(visible.size.height - offset.y),
        NSSize::new(
            f64::from(document.size.width),
            f64::from(document.size.height),
        ),
    )
}

pub(crate) fn document_frame(left: f64, top: f64, mut size: NSSize) -> NSRect {
    size.width = size.width.ceil();
    size.height = size.height.ceil();
    NSRect::new(NSPoint::new(left, top - size.height), size)
}
