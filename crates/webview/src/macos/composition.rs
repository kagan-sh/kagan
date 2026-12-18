use std::rc::Rc;

use gpui::{Bounds, Pixels, Window};
use objc2::rc::Retained;
use objc2_app_kit::NSView;
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::Error;
use crate::composition::Composition;

use super::webview::RawWebView;

pub(super) struct NativeWebViewSurface {
    pub(super) common: Composition,
    original_parent: Retained<NSView>,
}

impl NativeWebViewSurface {
    pub(super) fn new(raw: &RawWebView, window: &Window, cx: &gpui::App) -> Result<Self, Error> {
        let common = Composition::new(window, cx)?;
        let attached = (|| {
            let handle = common
                .window_surface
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
                common,
                original_parent,
            }),
            Err(error) => {
                if let Ok(composition) = window.enable_window_composition() {
                    let _ = composition.remove_surface(common.window_surface.id());
                }
                Err(error)
            }
        }
    }

    pub(super) fn set_geometry(
        &self,
        raw: &RawWebView,
        document: Bounds<Pixels>,
        visible: Bounds<Pixels>,
    ) -> Result<(), Error> {
        self.common.set_visible_bounds(visible)?;
        raw.set_frame(document_rect(document, visible));
        Ok(())
    }

    pub(super) fn release(self, raw: Rc<RawWebView>) {
        let (surface, window, cx) = self.common.into_parts();
        let original_parent = self.original_parent;
        cx.clone()
            .spawn(async move |cx| {
                raw.set_window_attached(&original_parent);
                crate::composition::remove_surface_when_free(window, cx, surface.id()).await;
            })
            .detach();
    }
}

#[cfg(test)]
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
