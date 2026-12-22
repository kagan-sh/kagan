use std::ffi::c_ulong;

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle, XlibWindowHandle};

use crate::Error;

pub(super) struct X11Parent(XlibWindowHandle);

impl X11Parent {
    pub(super) fn new(window: &Window) -> Result<Self, Error> {
        let handle = HasWindowHandle::window_handle(window).map_err(|error| {
            Error::io(format!(
                "WebView on Linux requires an X11 window; start the application where DISPLAY is set: {error}"
            ))
        })?;
        Self::from_raw(handle.as_raw())
    }

    pub(super) fn from_raw(handle: RawWindowHandle) -> Result<Self, Error> {
        match handle {
            RawWindowHandle::Xcb(handle) => {
                let mut xlib = XlibWindowHandle::new(handle.window.get().into());
                xlib.visual_id = handle.visual_id.map_or(0, |id| id.get().into());
                Ok(Self(xlib))
            }
            RawWindowHandle::Xlib(handle) => Ok(Self(handle)),
            _ => Err(Error::io(
                "WebView on Linux requires an X11 window; start the application where DISPLAY is set",
            )),
        }
    }

    pub(super) fn window(&self) -> c_ulong {
        self.0.window
    }
}

impl raw_window_handle::HasWindowHandle for X11Parent {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        // SAFETY: The X11 window outlives the webview, which is destroyed with the GPUI window.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(RawWindowHandle::Xlib(self.0)) })
    }
}
