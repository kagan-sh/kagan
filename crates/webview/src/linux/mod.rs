use std::{cell::Cell, ffi::c_ulong, rc::Rc, time::Duration};

use gpui::{
    App, BackgroundExecutor, Bounds, FocusHandle, Global, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, PlatformInput, Point, Subscription, Task, Window, point,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle, XlibWindowHandle};

mod capture;
mod composition;
mod keyboard;
pub(crate) mod webview;

use composition::NativeWebViewSurface;
use webview::RawWebView;

use crate::{CaptureError, Error, Image, Theme, WebViewBuilder};

const GTK_POLL_INTERVAL: Duration = Duration::from_millis(16);

#[derive(Clone)]
pub(crate) struct GtkPump {
    live: Rc<Cell<usize>>,
    generation: Rc<Cell<u64>>,
}

impl GtkPump {
    pub(crate) fn new() -> Self {
        Self {
            live: Rc::new(Cell::new(0)),
            generation: Rc::new(Cell::new(0)),
        }
    }

    pub(crate) fn attach(&self) -> bool {
        self.live.set(self.live.get() + 1);
        if self.live.get() != 1 {
            return false;
        }
        self.generation.set(self.generation.get().wrapping_add(1));
        true
    }

    pub(crate) fn detach(&self) {
        self.live.set(self.live.get().saturating_sub(1));
    }

    pub(crate) fn running(&self) -> bool {
        self.live.get() > 0
    }
}

struct GtkMainLoop {
    pump: GtkPump,
}

impl Global for GtkMainLoop {}

pub(crate) struct Platform {
    raw: Rc<RawWebView>,
    composition: Option<NativeWebViewSurface>,
    origin: Rc<Cell<Point<Pixels>>>,
    scale_factor: Cell<f32>,
    zoom: Cell<f64>,
    host: Option<c_ulong>,
    executor: BackgroundExecutor,
    pump: GtkPump,
    _release_keyboard: Option<Subscription>,
}

impl Platform {
    forward_raw_methods!();

    pub(crate) fn build(
        mut builder: WebViewBuilder,
        focus_handle: FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Self, Error> {
        let host_keys = builder.take_host_key_handler();
        let parent = X11Parent::new(window)?;
        ensure_display(window)?;
        let surface = match NativeWebViewSurface::new(window, cx) {
            Ok(surface) => match surface.parent() {
                Ok(surface_parent) => Some((surface, surface_parent)),
                Err(error) => {
                    eprintln!("kg: WebView composition unavailable: {error}");
                    None
                }
            },
            Err(error) => {
                eprintln!("kg: WebView composition unavailable: {error}");
                None
            }
        };
        let (raw, composition) = match surface {
            Some((surface, surface_parent)) => (
                Rc::new(RawWebView::build(builder, &surface_parent)?),
                Some(surface),
            ),
            None => (Rc::new(RawWebView::build(builder, &parent)?), None),
        };
        let origin = Rc::new(Cell::new(Point::default()));
        let pump = attach_gtk(cx);
        let release_focus = focus_handle.clone();
        forward_mouse_down(&raw, Rc::clone(&origin), focus_handle, window, cx);
        raw.match_scale_factor(window.scale_factor(), 1.0);
        let host = Some(parent.window());
        if let Some(host) = host {
            keyboard::register(&raw.widget(), host, host_keys);
        }
        let page = gtk::prelude::ObjectExt::downgrade(&raw.widget());
        Ok(Self {
            raw,
            composition,
            origin,
            scale_factor: Cell::new(window.scale_factor()),
            zoom: Cell::new(1.0),
            host,
            executor: cx.background_executor().clone(),
            pump,
            _release_keyboard: host.map(|host| {
                window.on_focus_out(&release_focus, cx, move |_, _, _| {
                    if let Some(page) = page.upgrade() {
                        keyboard::release(&page, host);
                    }
                })
            }),
        })
    }

    pub(crate) fn load_url(&mut self, url: &str) {
        self.raw.load_url(url);
    }

    pub(crate) fn load_html(&mut self, html: &str) {
        self.raw.load_html(html);
    }

    pub(crate) fn set_zoom(&self, zoom: f64) -> Result<(), Error> {
        if !zoom.is_finite() || zoom <= 0.0 {
            return Err(Error::io("the page zoom must be positive"));
        }
        self.zoom.set(zoom);
        self.raw.match_scale_factor(self.scale_factor.get(), zoom);
        Ok(())
    }

    pub(crate) fn set_visible(&self, visible: bool) -> Result<(), Error> {
        self.raw.set_visible(visible);
        if let Some(surface) = &self.composition {
            surface.set_visible(visible)?;
        }
        Ok(())
    }

    pub(crate) fn focus(&self) -> Result<(), Error> {
        self.raw.focus()?;
        if let Some(host) = self.host {
            keyboard::focus_if_active(&self.raw.widget(), host);
        }
        Ok(())
    }

    pub(crate) fn release_keyboard(&self) -> Result<(), Error> {
        let host = self
            .host
            .ok_or_else(|| Error::io("the page has no host window"))?;
        keyboard::release(&self.raw.widget(), host);
        Ok(())
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.raw.is_loading()
    }

    pub(crate) fn capture(&self) -> Task<Result<Image, CaptureError>> {
        crate::capture::capture_task(&self.executor, |sender| {
            self.raw.snapshot(sender);
            Ok(())
        })
    }

    pub(crate) fn prepare(&self, document: Bounds<Pixels>, scale: f32, _window: &mut Window) {
        self.origin.set(document.origin);
        if let Some(surface) = &self.composition {
            surface.set_scale_factor(scale);
        }
        let previous = self.scale_factor.replace(scale);
        if (previous - scale).abs() > f32::EPSILON {
            self.raw.match_scale_factor(scale, self.zoom.get());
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
        self.raw.set_bounds(document, self.scale_factor.get());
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
        let weak = Rc::downgrade(&self.raw);
        let host = self.host;
        window.on_mouse_event(move |event: &MouseDownEvent, _, _, _| {
            if bounds.contains(&event.position) {
                return;
            }
            if let Some(raw) = weak.upgrade()
                && let Some(host) = host
            {
                keyboard::release(&raw.widget(), host);
            }
        });
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        if let Some(surface) = self.composition.take() {
            surface.release(Rc::clone(&self.raw));
        }
        self.pump.detach();
    }
}

pub(crate) fn set_theme(theme: Theme) -> Result<(), Error> {
    webview::set_theme(theme)
}

pub(super) struct X11Parent(XlibWindowHandle);

impl X11Parent {
    fn new(window: &Window) -> Result<Self, Error> {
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

fn ensure_display(window: &Window) -> Result<(), Error> {
    let handle =
        HasWindowHandle::window_handle(window).map_err(|error| Error::io(error.to_string()))?;
    match handle.as_raw() {
        RawWindowHandle::Xcb(_) | RawWindowHandle::Xlib(_) => {}
        _ => {
            return Err(Error::io(
                "WebView on Linux requires an X11 window; start the application where DISPLAY is set",
            ));
        }
    }
    if !gtk::is_initialized_main_thread() {
        gtk::gdk::set_allowed_backends("x11");
        gtk::init().map_err(Error::io)?;
    }
    Ok(())
}

fn attach_gtk(cx: &mut App) -> GtkPump {
    let pump = match cx.try_global::<GtkMainLoop>() {
        Some(global) => global.pump.clone(),
        None => {
            let pump = GtkPump::new();
            cx.set_global(GtkMainLoop { pump: pump.clone() });
            pump
        }
    };
    if pump.attach() {
        let loop_pump = pump.clone();
        let generation = pump.generation.get();
        cx.spawn(async move |cx| {
            while loop_pump.running() && loop_pump.generation.get() == generation {
                while gtk::events_pending() {
                    gtk::main_iteration_do(false);
                }
                cx.background_executor().timer(GTK_POLL_INTERVAL).await;
            }
        })
        .detach();
    }
    pump
}

fn forward_mouse_down(
    raw: &RawWebView,
    origin: Rc<Cell<Point<Pixels>>>,
    focus_handle: FocusHandle,
    window: &Window,
    cx: &App,
) {
    use gtk::{
        gdk::EventType,
        glib::Propagation,
        prelude::{Cast as _, WidgetExt as _},
    };

    let handle = window.window_handle();
    let cx = cx.to_async();
    raw.webview
        .connect_button_press_event(move |widget, event| {
            let button = match event.button() {
                1 => MouseButton::Left,
                2 => MouseButton::Middle,
                3 => MouseButton::Right,
                _ => return Propagation::Proceed,
            };
            if event.event_type() != EventType::ButtonPress {
                return Propagation::Proceed;
            }
            keyboard::focus(widget.upcast_ref());
            let (x, y) = event.position();
            let gdk_scale = f32::from(i16::try_from(widget.scale_factor()).unwrap_or(1));
            let origin = origin.get();
            let focus_handle = focus_handle.clone();
            cx.spawn(async move |cx| {
                handle
                    .update(cx, |_, window, cx| {
                        let scale = f64::from(gdk_scale / window.scale_factor());
                        let position =
                            origin + point(Pixels::from(x * scale), Pixels::from(y * scale));
                        window.dispatch_event(
                            PlatformInput::MouseDown(MouseDownEvent {
                                button,
                                position,
                                modifiers: Modifiers::default(),
                                click_count: 1,
                                first_mouse: false,
                            }),
                            cx,
                        );
                        window.dispatch_event(
                            PlatformInput::MouseUp(MouseUpEvent {
                                button,
                                position,
                                modifiers: Modifiers::default(),
                                click_count: 1,
                            }),
                            cx,
                        );
                        window.focus(&focus_handle, cx);
                    })
                    .ok();
            })
            .detach();
            Propagation::Proceed
        });
}
