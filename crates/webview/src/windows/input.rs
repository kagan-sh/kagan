use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyWindowHandle, AsyncApp, DispatchEventResult, Hitbox, MouseButton, MouseDownEvent,
    MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, Window,
};

use super::Platform;
use super::pointer::{
    PageCursor, PagePointer, button_mask, layer_pointer_down, layer_pointer_move, layer_pointer_up,
    page_button, page_owns_pointer_cursor, page_point, set_cursor, wheel_deltas,
    wheel_scroll_amounts,
};
use super::webview::RawWebView;

impl Platform {
    pub(super) fn paint_cursor(&self, layer: &Hitbox, window: &mut Window) {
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
            let pointer = self.pointer_state(layer);
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                let hovered = pointer.layer.is_hovered(window);
                let (deliver_event, leaves) = layer_pointer_move(
                    hovered,
                    pointer.pointer_over.get(),
                    pointer.pointer_buttons.get() != 0,
                );
                if deliver_event {
                    let _ = deliver(
                        &pointer.webview,
                        pointer.origin,
                        pointer.scale,
                        &PlatformInput::MouseMove(event.clone()),
                    );
                    cx.stop_propagation();
                }
                if leaves {
                    pointer.leave(event.position, event.pressed_button, event.modifiers);
                }
                pointer.pointer_over.set(hovered);
            });
        }
        {
            let pointer = self.pointer_state(layer);
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if !phase.bubble() || !layer_pointer_down(pointer.layer.is_hovered(window)) {
                    return;
                }
                if let Some(bit) = button_mask(event.button) {
                    pointer
                        .pointer_buttons
                        .set(pointer.pointer_buttons.get() | bit);
                }
                pointer.pointer_over.set(true);
                let _ = deliver(
                    &pointer.webview,
                    pointer.origin,
                    pointer.scale,
                    &PlatformInput::MouseDown(event.clone()),
                );
                cx.stop_propagation();
            });
        }
        self.pointer_up_events(layer, window);
    }

    fn pointer_up_events(&self, layer: &Hitbox, window: &mut Window) {
        let pointer = self.pointer_state(layer);
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if !phase.bubble() {
                return;
            }
            let hovered = pointer.layer.is_hovered(window);
            let bit = button_mask(event.button);
            let button_captured = bit.is_some_and(|bit| pointer.pointer_buttons.get() & bit != 0);
            let other_captured = bit.is_some_and(|bit| pointer.pointer_buttons.get() & !bit != 0)
                || (bit.is_none() && pointer.pointer_buttons.get() != 0);
            let (deliver_event, leaves) =
                layer_pointer_up(hovered, button_captured, other_captured);
            if !deliver_event {
                return;
            }
            if let Some(bit) = bit {
                pointer
                    .pointer_buttons
                    .set(pointer.pointer_buttons.get() & !bit);
            }
            let _ = deliver(
                &pointer.webview,
                pointer.origin,
                pointer.scale,
                &PlatformInput::MouseUp(event.clone()),
            );
            if leaves {
                pointer.leave(event.position, None, event.modifiers);
                pointer.pointer_over.set(false);
            } else {
                pointer.pointer_over.set(hovered);
            }
            cx.stop_propagation();
        });
    }

    fn pointer_state(&self, layer: &Hitbox) -> PointerState {
        PointerState {
            webview: Rc::clone(&self.raw),
            layer: layer.clone(),
            pointer_over: Rc::clone(&self.pointer_over),
            pointer_buttons: Rc::clone(&self.pointer_buttons),
            origin: self.origin.get(),
            scale: self.scale.get(),
            page_cursor: Rc::clone(&self.page_cursor),
            current_cursor: Rc::clone(&self.current_cursor),
            handle: self.window,
            cx: self.cx.clone(),
        }
    }
}

struct PointerState {
    webview: Rc<RawWebView>,
    layer: Hitbox,
    pointer_over: Rc<Cell<bool>>,
    pointer_buttons: Rc<Cell<u8>>,
    origin: Point<Pixels>,
    scale: f32,
    page_cursor: Rc<Cell<Option<PageCursor>>>,
    current_cursor: Rc<Cell<Option<*mut std::ffi::c_void>>>,
    handle: AnyWindowHandle,
    cx: AsyncApp,
}

impl PointerState {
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

pub(super) fn deliver(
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
            let Some(pointer) = button_pointer(
                origin,
                scale,
                event.position,
                event.button,
                Some(event.click_count),
                event.modifiers,
            ) else {
                return propagate();
            };
            pointer
        }
        PlatformInput::MouseUp(event) => {
            let Some(pointer) = button_pointer(
                origin,
                scale,
                event.position,
                event.button,
                None,
                event.modifiers,
            ) else {
                return propagate();
            };
            pointer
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
        _ => return propagate(),
    };
    let _ = webview.send_pointer(event);
    DispatchEventResult {
        propagate: false,
        default_prevented: true,
    }
}

fn propagate() -> DispatchEventResult {
    DispatchEventResult {
        propagate: true,
        default_prevented: false,
    }
}

fn button_pointer(
    origin: Point<Pixels>,
    scale: f32,
    position: Point<Pixels>,
    button: MouseButton,
    click_count: Option<usize>,
    modifiers: gpui::Modifiers,
) -> Option<PagePointer> {
    let button = page_button(button)?;
    let (x, y) = page_point(origin, position, scale);
    Some(PagePointer::Button {
        x,
        y,
        button,
        down: click_count.is_some(),
        double: click_count.is_some_and(|count| count >= 2),
        control: modifiers.control,
        shift: modifiers.shift,
    })
}
