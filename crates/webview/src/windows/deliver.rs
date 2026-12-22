use gpui::{DispatchEventResult, MouseButton, Pixels, PlatformInput, Point};

use super::pointer::{PagePointer, page_button, page_point, wheel_deltas, wheel_scroll_amounts};
use super::webview::RawWebView;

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
