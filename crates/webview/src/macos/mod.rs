use std::{cell::Cell, rc::Rc};

use gpui::{App, BackgroundExecutor, Bounds, FocusHandle, MouseDownEvent, Pixels, Task, Window};
use objc2::runtime::Sel;

mod capture;
pub(crate) mod composition;
mod delegates;
pub(crate) mod input;
pub(crate) mod keys;
mod page;
pub(crate) mod scheme;
mod webview;

pub(crate) use webview::remove_data_store;

use composition::NativeWebViewSurface;
use input::PageClicks;
use keys::PageKeys;
use webview::RawWebView;

use crate::{CaptureError, Error, Image, Theme, WebViewBuilder};

pub(crate) struct Platform {
    raw: Rc<RawWebView>,
    composition: Option<NativeWebViewSurface>,
    scale_factor: Cell<f32>,
    executor: BackgroundExecutor,
    _clicks: Option<PageClicks>,
    _keys: Option<PageKeys>,
    _release_keyboard: gpui::Subscription,
}

impl Platform {
    forward_raw_methods!();
    shared_platform_methods!();
    window_keyboard_methods!();

    pub(crate) fn capture(&self) -> Task<Result<Image, CaptureError>> {
        crate::capture::capture_task(&self.executor, |sender| self.raw.snapshot(sender))
    }

    pub(crate) fn build(
        builder: WebViewBuilder,
        focus_handle: FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Self, Error> {
        let raw = RawWebView::build(builder, &*window)?;
        let raw = Rc::new_cyclic(|weak| {
            let mut raw = raw;
            raw.watch_window_key(weak.clone());
            raw
        });
        let composition = match NativeWebViewSurface::new(&raw, window, cx) {
            Ok(surface) => Some(surface),
            Err(error) => {
                crate::log::error(format_args!("WebView composition unavailable: {error}"));
                None
            }
        };
        let forward_input = composition.is_none();
        let release_focus = focus_handle.clone();
        let clicks = input::forward_mouse_down(
            raw.page_for_clicks(),
            focus_handle,
            forward_input,
            window,
            cx,
        );
        let keys = keys::forward_key_down(raw.webview.clone());
        let weak = Rc::downgrade(&raw);
        let release_keyboard = window.on_focus_out(&release_focus, cx, move |_, _, _| {
            if let Some(raw) = weak.upgrade() {
                let _ = raw.release_keyboard();
            }
        });
        Ok(Self {
            raw,
            composition,
            scale_factor: Cell::new(window.scale_factor()),
            executor: cx.background_executor().clone(),
            _clicks: clicks,
            _keys: keys,
            _release_keyboard: release_keyboard,
        })
    }

    pub(crate) fn set_theme(&self, theme: Theme) -> Result<(), Error> {
        self.raw.set_theme(theme)
    }

    pub(crate) fn set_zoom(&self, zoom: f64) {
        self.raw.zoom(zoom);
    }

    pub(crate) fn perform_edit_command(&self, command: Sel) {
        input::perform_edit_command(&self.raw.webview, command);
    }

    pub(crate) fn prepare(&self, _document: Bounds<Pixels>, scale: f32, _window: &mut Window) {
        self.scale_factor.set(scale);
        if let Some(surface) = &self.composition {
            surface.common.set_scale_factor(scale);
        }
    }

    pub(crate) fn on_mouse_down_outside(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let raw = Rc::clone(&self.raw);
        window.on_mouse_event(move |event: &MouseDownEvent, _, _, _| {
            if !bounds.contains(&event.position) {
                let _ = raw.release_keyboard();
            }
        });
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        let _ = self.raw.release_keyboard();
        let _ = self.set_visible(false);
        if let Some(surface) = self.composition.take() {
            surface.release(Rc::clone(&self.raw));
        }
    }
}
