macro_rules! forward_raw_methods {
    () => {
        pub(crate) fn eval(
            &self,
            script: &str,
            callback: Option<Box<dyn FnOnce(String) + Send>>,
        ) -> Result<(), Error> {
            self.raw.eval(script, callback)
        }

        pub(crate) fn url(&self) -> String {
            self.raw.url()
        }

        pub(crate) fn reload(&self) -> Result<(), Error> {
            self.raw.reload()
        }

        pub(crate) fn go_back(&self) -> Result<(), Error> {
            self.raw.go_back()
        }

        pub(crate) fn go_forward(&self) -> Result<(), Error> {
            self.raw.go_forward()
        }

        pub(crate) fn clear_all_browsing_data(&self) -> Result<(), Error> {
            self.raw.clear_all_browsing_data()
        }

        pub(crate) fn set_background_color(&self, color: [u8; 4]) -> Result<(), Error> {
            self.raw.set_background_color(color)
        }
    };
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
macro_rules! shared_platform_methods {
    () => {
        pub(crate) fn load_url(&mut self, url: &str) {
            self.raw.load_url(url);
        }

        pub(crate) fn load_html(&mut self, html: &str) {
            self.raw.load_html(html);
        }

        pub(crate) fn set_visible(&self, visible: bool) -> Result<(), Error> {
            self.raw.set_visible(visible);
            if let Some(surface) = &self.composition {
                surface.common.set_visible(visible)?;
            }
            Ok(())
        }

        pub(crate) fn is_loading(&self) -> bool {
            self.raw.is_loading()
        }

        pub(crate) fn set_geometry(
            &self,
            document: Bounds<Pixels>,
            visible: Bounds<Pixels>,
            _scale: f32,
        ) -> Result<(), Error> {
            if let Some(surface) = &self.composition {
                surface.set_geometry(&self.raw, document, visible)?;
                surface.common.set_visible(true)?;
                self.raw.set_visible(true);
                return Ok(());
            }
            self.raw
                .set_document_bounds(document, self.scale_factor.get());
            self.raw.set_visible(!visible.is_empty());
            Ok(())
        }

        pub(crate) fn after_geometry(&self, _visible: Bounds<Pixels>, _window: &mut Window) {
            let _ = self;
        }

        pub(crate) fn paint(&self, _bounds: Bounds<Pixels>, _window: &mut Window) {
            let _ = self;
        }
    };
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
macro_rules! raw_eval_method {
    () => {
        pub(super) fn eval(
            &self,
            script: &str,
            callback: Option<Box<dyn FnOnce(String) + Send>>,
        ) -> Result<(), Error> {
            self.require_window()?;
            self.pending_scripts
                .dispatch(Eval::new(script, callback), |eval| {
                    run_eval(&self.webview, eval);
                })
        }
    };
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
macro_rules! window_keyboard_methods {
    () => {
        pub(crate) fn focus(&self) -> Result<(), Error> {
            self.raw.focus()
        }

        pub(crate) fn release_keyboard(&self) -> Result<(), Error> {
            self.raw.release_keyboard()
        }
    };
}

mod builder;
mod capture;
mod error;
#[cfg(any(target_os = "macos", target_os = "linux", test))]
mod keyboard;
mod load;
mod log;
#[cfg(any(target_os = "macos", target_os = "linux", test))]
mod pending;
mod request;
mod view;

mod composition;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use linux::Platform;
#[cfg(target_os = "macos")]
use macos::Platform;
#[cfg(target_os = "windows")]
use windows::Platform;

pub use builder::{NewWindowResponse, PageLoadEvent, Theme, WebViewBuilder};
pub use capture::{CaptureError, Image, composite};
pub use error::Error;
pub use request::{IpcRequest, Request, Response};
pub use view::{Copy, Cut, Paste, SelectAll, WebView, WebViewElement};

#[cfg(test)]
mod tests;

#[cfg(target_os = "macos")]
pub fn remove_data_store(
    identifier: &[u8; 16],
    done: impl FnOnce(Result<(), Error>) + Send + 'static,
) {
    macos::remove_data_store(identifier, done);
}
