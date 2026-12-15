use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, DispatchEventResult, Hitbox,
    HitboxBehavior, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, PlatformInput, Point, Window, WindowCompositionSurface,
};
use raw_window_handle::RawWindowHandle;
use windows::Win32::Foundation::HWND;

pub(crate) mod pointer;
pub(crate) mod webview;

use pointer::{
    PageCursor, PagePointer, button_mask, layer_pointer_down, layer_pointer_move, layer_pointer_up,
    page_button, page_owns_pointer_cursor, page_point, set_cursor, style_for, wheel_deltas,
    wheel_scroll_amounts,
};
use webview::RawWebView;

use crate::{Error, Theme, WebViewBuilder};

pub(crate) struct Platform {
    raw: Rc<RawWebView>,
    surface: Option<WindowCompositionSurface>,
    origin: Rc<Cell<Point<Pixels>>>,
    scale: Rc<Cell<f32>>,
    page_cursor: Rc<Cell<Option<PageCursor>>>,
    current_cursor: Rc<Cell<Option<*mut std::ffi::c_void>>>,
    pointer_layer: Cell<Option<Hitbox>>,
    pointer_over: Rc<Cell<bool>>,
    pointer_buttons: Rc<Cell<u8>>,
    window: AnyWindowHandle,
    cx: AsyncApp,
    user_data: Option<PathBuf>,
}

impl Platform {
    pub(crate) fn build(
        builder: WebViewBuilder,
        _focus_handle: gpui::FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Self, Error> {
        let surface = window
            .enable_window_composition()
            .map_err(Error::io)?
            .create_native_surface()
            .map_err(Error::io)?;
        let surface_id = surface.id();
        let result = (|| -> Result<Self, Error> {
            let visual = composed_visual(
                surface
                    .platform_surface()
                    .map_err(Error::io)?
                    .platform_handle()
                    .map_err(Error::io)?,
            )?;
            let hwnd = raw_hwnd(window)?;
            let raw = Rc::new(RawWebView::build(builder, hwnd, &visual)?);
            let origin = Rc::new(Cell::new(Point::default()));
            let scale = Rc::new(Cell::new(window.scale_factor()));
            let page_cursor = Rc::new(Cell::new(None));
            let current_cursor = Rc::new(Cell::new(None));
            let pointer_over = Rc::new(Cell::new(false));
            let pointer_buttons = Rc::new(Cell::new(0));
            let async_cx = cx.to_async();
            let platform = Self {
                raw: Rc::clone(&raw),
                surface: Some(surface.clone()),
                origin,
                scale,
                page_cursor,
                current_cursor,
                pointer_over,
                pointer_buttons,
                pointer_layer: Cell::new(None),
                window: window.window_handle(),
                cx: async_cx,
                user_data: None,
            };
            platform.forward(raw.clone(), window)?;
            platform.bind(raw.clone())?;
            platform.forward_cursor(&raw)?;
            Ok(platform)
        })();
        if result.is_err()
            && let Ok(composition) = window.enable_window_composition()
        {
            let _ = composition.remove_surface(surface_id);
        }
        result
    }

    pub(crate) fn load_url(&mut self, url: &str) {
        if let Err(error) = self.raw.load_url(url) {
            eprintln!("kg: the page could not load: {error}");
        }
    }

    pub(crate) fn load_html(&mut self, html: &str) {
        if let Err(error) = self.raw.load_html(html) {
            eprintln!("kg: the page could not load: {error}");
        }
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
        self.raw.set_zoom(zoom)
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
        self.raw.set_visible(visible)?;
        if let Some(surface) = &self.surface {
            surface
                .platform_surface()
                .map_err(Error::io)?
                .set_visible(visible)
                .map_err(Error::io)?;
        }
        Ok(())
    }

    pub(crate) fn focus(&self) -> Result<(), Error> {
        self.raw.focus()
    }

    pub(crate) fn release_keyboard(&self) -> Result<(), Error> {
        self.raw.focus_parent()
    }

    pub(crate) fn is_loading(&self) -> bool {
        let _ = self;
        false
    }

    pub(crate) fn prepare(&self, _document: Bounds<Pixels>, scale: f32, _window: &mut Window) {
        self.scale.set(scale);
    }

    pub(crate) fn set_geometry(
        &self,
        _document: Bounds<Pixels>,
        visible: Bounds<Pixels>,
        scale: f32,
    ) -> Result<(), Error> {
        self.place(visible, scale)
    }

    pub(crate) fn after_geometry(&self, visible: Bounds<Pixels>, window: &mut Window) {
        let layer = (|| -> Result<Hitbox, ()> {
            let composition = window.enable_window_composition().map_err(|_| ())?;
            let overlay = composition.overlay_surface();
            window
                .with_composition_surface(overlay, |window| {
                    window.insert_hitbox(visible, HitboxBehavior::Normal)
                })
                .map_err(|_| ())
        })();
        match layer {
            Ok(layer) => self.pointer_layer.set(Some(layer)),
            Err(()) => self.pointer_layer.set(None),
        }
    }

    pub(crate) fn paint(&self, _bounds: Bounds<Pixels>, window: &mut Window) {
        let Some(layer) = self.pointer_layer.take() else {
            return;
        };
        self.paint_cursor(&layer, window);
    }

    fn paint_cursor(&self, layer: &Hitbox, window: &mut Window) {
        let mouse = window.mouse_position();
        let bounds = layer.bounds.intersect(&layer.content_mask.bounds);
        let in_page = bounds.contains(&mouse);
        let hovered = layer.is_hovered(window);
        if page_owns_pointer_cursor(in_page, hovered) {
            if let Some(PageCursor::Style(style)) = self.page_cursor.get() {
                window.set_cursor_style(style, layer);
            } else if let Some(raw) = self.current_cursor.get() {
                set_cursor(Some(raw));
                let current_cursor = Rc::clone(&self.current_cursor);
                let handle = self.window;
                let async_cx = self.cx.clone();
                async_cx
                    .spawn(async move |cx| {
                        let _ = handle.update(cx, |_, window, _| {
                            if let Some(raw) = current_cursor.get() {
                                set_cursor(Some(raw));
                            }
                            window.refresh();
                        });
                    })
                    .detach();
            }
        }
        self.pointer_events(layer, window);
    }

    fn pointer_events(&self, layer: &Hitbox, window: &mut Window) {
        {
            let webview = Rc::clone(&self.raw);
            let layer = layer.clone();
            let pointer_over = Rc::clone(&self.pointer_over);
            let pointer_buttons = Rc::clone(&self.pointer_buttons);
            let origin = self.origin.get();
            let scale = self.scale.get();
            let leave = LeaveState {
                webview: Rc::clone(&self.raw),
                origin,
                scale,
                page_cursor: Rc::clone(&self.page_cursor),
                current_cursor: Rc::clone(&self.current_cursor),
                handle: self.window,
                cx: self.cx.clone(),
            };
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                let hovered = layer.is_hovered(window);
                let (deliver_event, leaves) =
                    layer_pointer_move(hovered, pointer_over.get(), pointer_buttons.get() != 0);
                if deliver_event {
                    let _ = deliver(
                        &webview,
                        origin,
                        scale,
                        &PlatformInput::MouseMove(event.clone()),
                    );
                    cx.stop_propagation();
                }
                if leaves {
                    leave.leave(event.position, event.pressed_button, event.modifiers);
                }
                pointer_over.set(hovered);
            });
        }
        {
            let webview = Rc::clone(&self.raw);
            let layer = layer.clone();
            let pointer_over = Rc::clone(&self.pointer_over);
            let pointer_buttons = Rc::clone(&self.pointer_buttons);
            let origin = self.origin.get();
            let scale = self.scale.get();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if !phase.bubble() || !layer_pointer_down(layer.is_hovered(window)) {
                    return;
                }
                if let Some(bit) = button_mask(event.button) {
                    pointer_buttons.set(pointer_buttons.get() | bit);
                }
                pointer_over.set(true);
                let _ = deliver(
                    &webview,
                    origin,
                    scale,
                    &PlatformInput::MouseDown(event.clone()),
                );
                cx.stop_propagation();
            });
        }
        self.pointer_up_events(layer, window);
    }

    fn pointer_up_events(&self, layer: &Hitbox, window: &mut Window) {
        let webview = Rc::clone(&self.raw);
        let layer = layer.clone();
        let pointer_over = Rc::clone(&self.pointer_over);
        let pointer_buttons = Rc::clone(&self.pointer_buttons);
        let origin = self.origin.get();
        let scale = self.scale.get();
        let leave = LeaveState {
            webview: Rc::clone(&self.raw),
            origin,
            scale,
            page_cursor: Rc::clone(&self.page_cursor),
            current_cursor: Rc::clone(&self.current_cursor),
            handle: self.window,
            cx: self.cx.clone(),
        };
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            let hovered = layer.is_hovered(window);
            let bit = button_mask(event.button);
            let button_captured = bit.is_some_and(|bit| pointer_buttons.get() & bit != 0);
            let other_captured = bit.is_some_and(|bit| pointer_buttons.get() & !bit != 0)
                || (bit.is_none() && pointer_buttons.get() != 0);
            let (deliver_event, leaves) =
                layer_pointer_up(hovered, button_captured, other_captured);
            if !deliver_event {
                return;
            }
            if let Some(bit) = bit {
                pointer_buttons.set(pointer_buttons.get() & !bit);
            }
            let _ = deliver(
                &webview,
                origin,
                scale,
                &PlatformInput::MouseUp(event.clone()),
            );
            if leaves {
                leave.leave(event.position, None, event.modifiers);
                pointer_over.set(false);
            } else {
                pointer_over.set(hovered);
            }
            cx.stop_propagation();
        });
    }

    pub(crate) fn on_mouse_down_outside(&self, _bounds: Bounds<Pixels>, _window: &mut Window) {
        let _ = self;
    }

    pub(crate) fn quiet_dialogs(&self) -> Result<(), Error> {
        self.raw.quiet_dialogs()
    }

    pub(crate) fn remove_user_data_when_closed(&mut self, path: PathBuf) {
        self.user_data = Some(path);
    }

    fn place(&self, bounds: Bounds<Pixels>, scale: f32) -> Result<(), Error> {
        self.origin.set(bounds.origin);
        if let Some(surface) = &self.surface {
            surface
                .platform_surface()
                .map_err(Error::io)?
                .set_bounds(placed_bounds(bounds, scale))
                .map_err(Error::io)?;
        }
        self.raw.set_bounds(bounds)
    }

    fn forward(&self, raw: Rc<RawWebView>, window: &Window) -> Result<(), Error> {
        let Some(surface) = &self.surface else {
            return Ok(());
        };
        let origin = Rc::clone(&self.origin);
        let scale = Rc::clone(&self.scale);
        let page_cursor = Rc::clone(&self.page_cursor);
        let current_cursor = Rc::clone(&self.current_cursor);
        let handle = self.window;
        let cx = self.cx.clone();
        window
            .enable_window_composition()
            .map_err(Error::io)?
            .on_input(surface.id(), move |input| {
                if matches!(input, PlatformInput::MouseExited(_)) {
                    page_cursor.set(None);
                    current_cursor.set(None);
                    cx.clone()
                        .spawn(async move |cx| {
                            let _ = handle.update(cx, |_, window, _| window.refresh());
                        })
                        .detach();
                } else if current_cursor.get().is_some() {
                    set_cursor(current_cursor.get());
                }
                deliver(&raw, origin.get(), scale.get(), input)
            })
            .map_err(Error::io)
    }

    fn bind(&self, raw: Rc<RawWebView>) -> Result<(), Error> {
        let Some(surface) = &self.surface else {
            return Ok(());
        };
        surface
            .platform_surface()
            .map_err(Error::io)?
            .set_compositor_recreated_callback(Rc::new(move |visual| {
                let visual = composed_visual(visual)?;
                raw.set_root_visual(&visual)
                    .map_err(|error| gpui::private::anyhow::anyhow!("{error}"))
            }))
            .map_err(Error::io)
    }

    fn forward_cursor(&self, raw: &RawWebView) -> Result<(), Error> {
        let page_cursor = Rc::clone(&self.page_cursor);
        let current_cursor = Rc::clone(&self.current_cursor);
        let handle = self.window;
        let cx = self.cx.clone();
        raw.on_cursor_changed(Box::new(move |cursor| {
            let next = style_for(cursor);
            match next {
                Some(PageCursor::Custom(raw)) => current_cursor.set(Some(raw)),
                _ => current_cursor.set(None),
            }
            page_cursor.set(next);
            if let Some(PageCursor::Custom(raw)) = next {
                set_cursor(Some(raw));
            }
            cx.clone()
                .spawn(async move |cx| {
                    let _ = handle.update(cx, |_, window, _| window.refresh());
                })
                .detach();
        }))
    }

    fn release(&mut self) {
        let Some(surface) = self.surface.take() else {
            return;
        };
        let surface_id = surface.id();
        drop(surface);
        let raw = Rc::clone(&self.raw);
        let window = self.window;
        let cx = self.cx.clone();
        let user_data = self.user_data.take();
        cx.clone()
            .spawn(async move |cx| {
                let exited = user_data
                    .as_ref()
                    .and_then(|_| raw.browser_process_exited().ok());
                crate::composition::remove_surface_when_free(window, cx, surface_id).await;
                drop(raw);
                if let Some(path) = user_data {
                    if let Some((rx, env)) = exited {
                        cx.background_spawn(async move {
                            let _ = rx.recv_timeout(Duration::from_secs(5));
                        })
                        .await;
                        drop(env);
                    }
                    cx.background_spawn(async move {
                        remove_user_data(&path);
                    })
                    .detach();
                }
            })
            .detach();
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        // WebView2 pumps its message loop from `SetIsVisible`, so hide the visual first.
        if let Some(surface) = &self.surface
            && let Ok(platform) = surface.platform_surface()
        {
            let _ = platform.set_visible(false);
        }
        let _ = self.raw.set_visible(false);
        let _ = self.raw.focus_parent();
        self.release();
    }
}

pub(crate) fn placed_bounds(bounds: Bounds<Pixels>, scale: f32) -> Bounds<gpui::DevicePixels> {
    bounds.to_device_pixels(scale)
}

fn raw_hwnd(window: &Window) -> Result<HWND, Error> {
    use raw_window_handle::HasWindowHandle;
    let handle = HasWindowHandle::window_handle(window).map_err(Error::io)?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return Err(Error::UnsupportedWindowHandle);
    };
    Ok(HWND(handle.hwnd.get() as _))
}

fn composed_visual(handle: Box<dyn std::any::Any>) -> Result<windows::core::IUnknown, Error> {
    handle
        .downcast::<windows::core::IUnknown>()
        .map(|keep| *keep)
        .map_err(|_| Error::io("native surface is not a DirectComposition visual"))
}

struct LeaveState {
    webview: Rc<RawWebView>,
    origin: Point<Pixels>,
    scale: f32,
    page_cursor: Rc<Cell<Option<PageCursor>>>,
    current_cursor: Rc<Cell<Option<*mut std::ffi::c_void>>>,
    handle: AnyWindowHandle,
    cx: AsyncApp,
}

impl LeaveState {
    fn leave(
        &self,
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
        modifiers: gpui::Modifiers,
    ) {
        self.page_cursor.set(None);
        self.current_cursor.set(None);
        let _ = deliver(
            &self.webview,
            self.origin,
            self.scale,
            &PlatformInput::MouseExited(MouseExitEvent {
                position,
                pressed_button,
                modifiers,
            }),
        );
        let handle = self.handle;
        let cx = self.cx.clone();
        cx.spawn(async move |cx| {
            let _ = handle.update(cx, |_, window, _| window.refresh());
        })
        .detach();
    }
}

fn deliver(
    webview: &RawWebView,
    origin: Point<Pixels>,
    scale: f32,
    input: &PlatformInput,
) -> DispatchEventResult {
    let event = match input {
        PlatformInput::MouseMove(event) => {
            let (x, y) = page_point(origin, event.position, scale);
            PagePointer::Move {
                x,
                y,
                left: event.pressed_button == Some(MouseButton::Left),
                right: event.pressed_button == Some(MouseButton::Right),
                middle: event.pressed_button == Some(MouseButton::Middle),
                control: event.modifiers.control,
                shift: event.modifiers.shift,
            }
        }
        PlatformInput::MouseExited(_) => PagePointer::Leave,
        PlatformInput::MouseDown(event) => {
            if event.button == MouseButton::Left {
                let _ = webview.focus();
            }
            let Some(button) = page_button(event.button) else {
                return DispatchEventResult {
                    propagate: true,
                    default_prevented: false,
                };
            };
            let (x, y) = page_point(origin, event.position, scale);
            PagePointer::Button {
                x,
                y,
                button,
                down: true,
                double: event.click_count >= 2,
                control: event.modifiers.control,
                shift: event.modifiers.shift,
            }
        }
        PlatformInput::MouseUp(event) => {
            let Some(button) = page_button(event.button) else {
                return DispatchEventResult {
                    propagate: true,
                    default_prevented: false,
                };
            };
            let (x, y) = page_point(origin, event.position, scale);
            PagePointer::Button {
                x,
                y,
                button,
                down: false,
                double: false,
                control: event.modifiers.control,
                shift: event.modifiers.shift,
            }
        }
        PlatformInput::Scroll(event) => {
            let (x, y) = page_point(origin, event.position, scale);
            let (lines, chars) = wheel_scroll_amounts();
            let (delta_x, delta_y) = wheel_deltas(event.delta, lines, chars);
            PagePointer::Wheel {
                x,
                y,
                delta_x,
                delta_y,
                control: event.modifiers.control,
                shift: event.modifiers.shift,
            }
        }
        _ => {
            return DispatchEventResult {
                propagate: true,
                default_prevented: false,
            };
        }
    };
    let _ = webview.send_pointer(event);
    DispatchEventResult {
        propagate: false,
        default_prevented: true,
    }
}

fn remove_user_data(path: &Path) {
    for _ in 0..40 {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    eprintln!("kg: could not remove WebView2 data at {}", path.display());
}
