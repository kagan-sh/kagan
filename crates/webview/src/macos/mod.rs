use std::{cell::Cell, rc::Rc};

use gpui::{App, Bounds, FocusHandle, MouseDownEvent, Pixels, Window};
use objc2::runtime::Sel;

pub(crate) mod composition;
pub(crate) mod delegates;
mod webview;

pub(crate) use webview::remove_data_store;

use composition::NativeWebViewSurface;
use delegates::PageClicks;
use webview::RawWebView;

use crate::{Error, Theme, WebViewBuilder};

pub(crate) struct Platform {
    raw: Rc<RawWebView>,
    composition: Option<NativeWebViewSurface>,
    scale_factor: Cell<f32>,
    _clicks: Option<PageClicks>,
    _release_keyboard: gpui::Subscription,
}

impl Platform {
    pub(crate) fn build(
        builder: WebViewBuilder,
        focus_handle: FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Self, Error> {
        let raw = Rc::new(RawWebView::build(builder, &*window)?);
        let composition = match NativeWebViewSurface::new(&raw, window, cx) {
            Ok(surface) => Some(surface),
            Err(error) => {
                eprintln!("kg: WebView composition unavailable: {error}");
                None
            }
        };
        let forward_input = composition.is_none();
        let release_focus = focus_handle.clone();
        let clicks = delegates::forward_mouse_down(
            raw.page_for_clicks(),
            focus_handle,
            forward_input,
            window,
            cx,
        );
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
            _clicks: clicks,
            _release_keyboard: release_keyboard,
        })
    }

    pub(crate) fn load_url(&mut self, url: &str) {
        self.raw.load_url(url);
    }

    pub(crate) fn load_html(&mut self, html: &str) {
        self.raw.load_html(html);
    }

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

    pub(crate) fn set_theme(&self, theme: Theme) -> Result<(), Error> {
        self.raw.set_theme(theme)
    }

    pub(crate) fn set_zoom(&self, zoom: f64) -> Result<(), Error> {
        self.raw.zoom(zoom)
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

    pub(crate) fn set_visible(&self, visible: bool) -> Result<(), Error> {
        self.raw.set_visible(visible);
        if let Some(surface) = &self.composition {
            surface.set_visible(visible)?;
        }
        Ok(())
    }

    pub(crate) fn focus(&self) -> Result<(), Error> {
        self.raw.focus()
    }

    pub(crate) fn release_keyboard(&self) -> Result<(), Error> {
        self.raw.release_keyboard()
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.raw.is_loading()
    }

    pub(crate) fn perform_edit_command(&self, command: Sel) {
        delegates::perform_edit_command(&self.raw.webview, command);
    }

    pub(crate) fn prepare(&self, _document: Bounds<Pixels>, scale: f32, _window: &mut Window) {
        self.scale_factor.set(scale);
        if let Some(surface) = &self.composition {
            surface.set_scale_factor(scale);
        }
    }

    pub(crate) fn set_geometry(
        &self,
        document: Bounds<Pixels>,
        visible: Bounds<Pixels>,
        _scale: f32,
    ) -> Result<(), Error> {
        if let Some(surface) = &self.composition {
            surface.set_geometry(&self.raw, document, visible)?;
            surface.set_visible(true)?;
            self.raw.set_visible(true);
            return Ok(());
        }
        self.raw.set_bounds_logical(
            f64::from(document.origin.x),
            f64::from(document.origin.y),
            f64::from(document.size.width),
            f64::from(document.size.height),
        );
        self.raw.set_visible(!visible.is_empty());
        Ok(())
    }

    pub(crate) fn after_geometry(&self, _visible: Bounds<Pixels>, _window: &mut Window) {
        let _ = self;
    }

    pub(crate) fn paint(&self, _bounds: Bounds<Pixels>, _window: &mut Window) {
        let _ = self;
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
        let _ = self.set_visible(false);
        let _ = self.raw.release_keyboard();
        if let Some(surface) = self.composition.take() {
            surface.release(Rc::clone(&self.raw));
        }
    }
}
