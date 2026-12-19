#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::cell::Cell;

use gpui::{AnyWindowHandle, AsyncApp, CompositionSurfaceId};

#[cfg(any(target_os = "linux", target_os = "macos"))]
use gpui::{Bounds, DevicePixels, Pixels, Window, WindowCompositionSurface};

#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::Error;

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) struct Composition {
    pub(crate) window_surface: WindowCompositionSurface,
    scale_factor: Cell<f32>,
    window: AnyWindowHandle,
    cx: AsyncApp,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Composition {
    pub(crate) fn new(window: &Window, cx: &gpui::App) -> Result<Self, Error> {
        let window_surface = window
            .enable_window_composition()
            .map_err(Error::io)?
            .create_native_surface()
            .map_err(Error::io)?;
        Ok(Self {
            window_surface,
            scale_factor: Cell::new(window.scale_factor()),
            window: window.window_handle(),
            cx: cx.to_async(),
        })
    }

    pub(crate) fn set_scale_factor(&self, scale_factor: f32) {
        self.scale_factor.set(scale_factor);
    }

    pub(crate) fn scale_factor(&self) -> f32 {
        self.scale_factor.get()
    }

    pub(crate) fn set_visible_bounds(&self, visible: Bounds<Pixels>) -> Result<(), Error> {
        self.window_surface
            .platform_surface()
            .map_err(Error::io)?
            .set_bounds(visible_device_bounds(visible, self.scale_factor()))
            .map_err(Error::io)
    }

    pub(crate) fn set_visible(&self, visible: bool) -> Result<(), Error> {
        self.window_surface
            .platform_surface()
            .map_err(Error::io)?
            .set_visible(visible)
            .map_err(Error::io)
    }

    pub(crate) fn into_parts(self) -> (WindowCompositionSurface, AnyWindowHandle, AsyncApp) {
        (self.window_surface, self.window, self.cx)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn visible_device_bounds(visible: Bounds<Pixels>, scale: f32) -> Bounds<DevicePixels> {
    visible.to_device_pixels(scale)
}

pub(crate) async fn remove_surface_when_free(
    window: AnyWindowHandle,
    cx: &mut AsyncApp,
    surface: CompositionSurfaceId,
) {
    for _ in 0..30 {
        match window.update(cx, |_, window, _| {
            window
                .enable_window_composition()
                .map_err(|error| error.to_string())?
                .remove_surface(surface)
                .map_err(|error| error.to_string())?;
            window.refresh();
            Ok::<(), String>(())
        }) {
            Ok(Ok(())) => return,
            Ok(Err(error)) => {
                crate::log::error(format_args!(
                    "cannot release WebView composition surface: {error}"
                ));
                return;
            }
            Err(_) => {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(16))
                    .await;
            }
        }
    }
    crate::log::error(format_args!(
        "cannot release WebView composition surface: the window stayed busy"
    ));
}
