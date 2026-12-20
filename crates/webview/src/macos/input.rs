use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSDeleteFunctionKey, NSDownArrowFunctionKey, NSEndFunctionKey, NSEvent, NSEventModifierFlags,
    NSEventType, NSF1FunctionKey, NSHelpFunctionKey, NSHomeFunctionKey, NSLeftArrowFunctionKey,
    NSModeSwitchFunctionKey, NSPageDownFunctionKey, NSPageUpFunctionKey, NSRightArrowFunctionKey,
    NSUpArrowFunctionKey, NSView, NSWindow,
};
use objc2_foundation::{NSObjectProtocol, NSString};
use objc2_web_kit::WKWebView;

use super::delegates::KaganWebView;

pub(super) fn keystroke_from_event(event: &NSEvent) -> Option<gpui::Keystroke> {
    if event.r#type() != NSEventType::KeyDown {
        return None;
    }
    let characters = event.charactersIgnoringModifiers()?.to_string();
    keystroke_from_characters(&characters, modifiers(event.modifierFlags()))
}

pub(crate) fn keystroke_from_characters(
    characters: &str,
    mut modifiers: gpui::Modifiers,
) -> Option<gpui::Keystroke> {
    let first = characters.chars().next()?;
    let code = u32::from(first);
    if (NSUpArrowFunctionKey..=NSModeSwitchFunctionKey).contains(&code) {
        modifiers.function = false;
    }
    Some(key_from_parts(characters, modifiers, code))
}

pub(crate) fn key_from_parts(
    characters: &str,
    modifiers: gpui::Modifiers,
    code: u32,
) -> gpui::Keystroke {
    let key = match named_key(code) {
        Some(key) => key.to_owned(),
        None => characters
            .chars()
            .next()
            .map_or_else(String::new, |key| crate::unshifted_char(key).to_string()),
    };
    gpui::Keystroke {
        modifiers,
        key,
        key_char: None,
    }
}

const FUNCTION_KEYS: [&str; 35] = [
    "f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12", "f13", "f14", "f15",
    "f16", "f17", "f18", "f19", "f20", "f21", "f22", "f23", "f24", "f25", "f26", "f27", "f28",
    "f29", "f30", "f31", "f32", "f33", "f34", "f35",
];
const KEY_UP: u32 = NSUpArrowFunctionKey;
const KEY_DOWN: u32 = NSDownArrowFunctionKey;
const KEY_LEFT: u32 = NSLeftArrowFunctionKey;
const KEY_RIGHT: u32 = NSRightArrowFunctionKey;
const KEY_PAGE_UP: u32 = NSPageUpFunctionKey;
const KEY_PAGE_DOWN: u32 = NSPageDownFunctionKey;
const KEY_HOME: u32 = NSHomeFunctionKey;
const KEY_END: u32 = NSEndFunctionKey;
const KEY_DELETE: u32 = NSDeleteFunctionKey;
const KEY_INSERT: u32 = NSHelpFunctionKey;

fn named_key(code: u32) -> Option<&'static str> {
    if let Some(index) = code.checked_sub(NSF1FunctionKey)
        && let Some(key) = FUNCTION_KEYS.get(index as usize)
    {
        return Some(key);
    }
    Some(match code {
        0x03 | 0x0a | 0x0d => "enter",
        0x09 | 0x19 => "tab",
        0x08 | 0x7f => "backspace",
        0x1b => "escape",
        0x20 => "space",
        KEY_UP => "up",
        KEY_DOWN => "down",
        KEY_LEFT => "left",
        KEY_RIGHT => "right",
        KEY_PAGE_UP => "pageup",
        KEY_PAGE_DOWN => "pagedown",
        KEY_HOME => "home",
        KEY_END => "end",
        KEY_DELETE => "delete",
        KEY_INSERT => "insert",
        _ => return None,
    })
}

pub(super) fn other_mouse_event(view: &KaganWebView, event: &NSEvent, down: bool) -> bool {
    let expected = if down {
        NSEventType::OtherMouseDown
    } else {
        NSEventType::OtherMouseUp
    };
    if event.r#type() != expected {
        return false;
    }
    let back = match event.buttonNumber() {
        3 => true,
        4 => false,
        _ => return false,
    };
    let script = mouse_button_script(view, event, down, back);
    // SAFETY: the view is a live WKWebView on the main thread and the script is a valid NSString.
    unsafe {
        view.evaluateJavaScript_completionHandler(&NSString::from_str(&script), None);
    }
    true
}

fn mouse_button_script(view: &KaganWebView, event: &NSEvent, down: bool, back: bool) -> String {
    let name = if down { "mousedown" } else { "mouseup" };
    let button = if back { 3 } else { 4 };
    let flags = event.modifierFlags();
    let window_point = event.locationInWindow();
    let view_point = view.convertPoint_fromView(window_point, None);
    let frame = view.frame();
    let flipped = view.isFlipped();
    let top_down = if flipped {
        view_point.y
    } else {
        frame.size.height - view_point.y
    };
    // SAFETY: the view is a live WKWebView on the main thread.
    let zoom = match unsafe { view.pageZoom() } {
        zoom if zoom > 0.0 => zoom,
        _ => 1.0,
    };
    let x = view_point.x / zoom;
    let y = top_down / zoom;
    let buttons = NSEvent::pressedMouseButtons();
    format!(
        r#"(() => {{
            const el = document.elementFromPoint({x},{y}) ?? document.documentElement;
            const ev = new MouseEvent('{name}', {{
                view: window, button: {button}, buttons: {buttons}, x: {x}, y: {y},
                bubbles: true, detail: {detail}, cancelBubble: false, cancelable: true,
                clientX: {x}, clientY: {y}, composed: true, layerX: {x}, layerY: {y},
                pageX: {x}, pageY: {y}, screenX: window.screenX + {x}, screenY: window.screenY + {y},
                ctrlKey: {ctrl}, metaKey: {meta}, shiftKey: {shift}, altKey: {alt},
            }});
            el.dispatchEvent(ev);
            if (!ev.defaultPrevented && "{name}" === "mouseup") {{
                if (ev.button === 3) window.history.back();
                if (ev.button === 4) window.history.forward();
            }}
        }})()"#,
        detail = event.clickCount(),
        ctrl = flags.contains(NSEventModifierFlags::Control),
        meta = flags.contains(NSEventModifierFlags::Command),
        shift = flags.contains(NSEventModifierFlags::Shift),
        alt = flags.contains(NSEventModifierFlags::Option),
    )
}

pub(super) struct PageClicks {
    monitor: Retained<AnyObject>,
}

impl Drop for PageClicks {
    fn drop(&mut self) {
        // SAFETY: the monitor came from addLocalMonitorForEventsMatchingMask:handler:.
        unsafe { NSEvent::removeMonitor(&self.monitor) };
    }
}

pub(super) fn forward_mouse_down(
    page: Retained<WKWebView>,
    focus_handle: gpui::FocusHandle,
    forward_input: bool,
    window: &gpui::Window,
    cx: &gpui::App,
) -> Option<PageClicks> {
    let handle = window.window_handle();
    let cx = cx.to_async();
    let pressed = std::cell::Cell::new(0u64);
    let block = block2::RcBlock::new(move |event: std::ptr::NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit passes a valid event and runs local monitors on the main thread.
        let ns_event = unsafe { event.as_ref() };
        if let Some((input, focus)) = page_input(&page, ns_event, forward_input, &pressed) {
            let focus_handle = focus.then(|| focus_handle.clone());
            cx.spawn(async move |cx| {
                handle
                    .update(cx, |_, window, cx| {
                        if let Some(input) = input {
                            window.dispatch_event(input, cx);
                        }
                        if let Some(focus_handle) = focus_handle {
                            window.focus(&focus_handle, cx);
                        }
                    })
                    .ok();
            })
            .detach();
        }
        event.as_ptr()
    });
    let mask = objc2_app_kit::NSEventMask::LeftMouseDown
        | objc2_app_kit::NSEventMask::RightMouseDown
        | objc2_app_kit::NSEventMask::OtherMouseDown
        | objc2_app_kit::NSEventMask::LeftMouseUp
        | objc2_app_kit::NSEventMask::RightMouseUp
        | objc2_app_kit::NSEventMask::OtherMouseUp;
    // SAFETY: the handler returns the event it was given, which AppKit keeps alive.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) }?;
    Some(PageClicks { monitor })
}

fn page_input(
    page: &WKWebView,
    event: &NSEvent,
    forward_input: bool,
    pressed: &std::cell::Cell<u64>,
) -> Option<(Option<gpui::PlatformInput>, bool)> {
    let (button, down) = match event.r#type() {
        NSEventType::LeftMouseDown => (gpui::MouseButton::Left, true),
        NSEventType::RightMouseDown => (gpui::MouseButton::Right, true),
        NSEventType::OtherMouseDown => (gpui::MouseButton::Middle, true),
        NSEventType::LeftMouseUp => (gpui::MouseButton::Left, false),
        NSEventType::RightMouseUp => (gpui::MouseButton::Right, false),
        NSEventType::OtherMouseUp => (gpui::MouseButton::Middle, false),
        _ => return None,
    };
    let bit = u32::try_from(event.buttonNumber())
        .ok()
        .and_then(|number| 1u64.checked_shl(number))
        .unwrap_or(0);
    let mtm = MainThreadMarker::new()?;
    let window = event.window(mtm)?;
    let page_window = page.window()?;
    if !std::ptr::eq(Retained::as_ptr(&page_window), Retained::as_ptr(&window)) {
        return None;
    }
    let content = window.contentView()?;
    let location = event.locationInWindow();
    if down {
        // SAFETY: runs on the main thread; the content view has a frame view superview.
        let frame = unsafe { content.superview() };
        let in_frame = frame.map_or(location, |frame| {
            frame.convertPoint_fromView(location, None)
        });
        if !content.hitTest(in_frame)?.isDescendantOf(page) {
            return None;
        }
        if !forward_input {
            return Some((None, true));
        }
        pressed.set(pressed.get() | bit);
    } else {
        if !forward_input || pressed.get() & bit == 0 {
            return None;
        }
        pressed.set(pressed.get() & !bit);
    }
    let local = content.convertPoint_fromView(location, None);
    let y = if content.isFlipped() {
        local.y
    } else {
        content.frame().size.height - local.y
    };
    let position = gpui::point(gpui::Pixels::from(local.x), gpui::Pixels::from(y));
    let modifiers = modifiers(event.modifierFlags());
    let click_count = event.clickCount().max(1).cast_unsigned();
    let input = if down {
        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        })
    } else {
        gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
            button,
            position,
            modifiers,
            click_count,
        })
    };
    Some((Some(input), down))
}

pub(super) fn modifiers(flags: NSEventModifierFlags) -> gpui::Modifiers {
    gpui::Modifiers {
        control: flags.contains(NSEventModifierFlags::Control),
        alt: flags.contains(NSEventModifierFlags::Option),
        shift: flags.contains(NSEventModifierFlags::Shift),
        platform: flags.contains(NSEventModifierFlags::Command),
        function: flags.contains(NSEventModifierFlags::Function),
    }
}

pub(super) fn keyboard_in_page(page: &WKWebView) -> bool {
    page.window()
        .and_then(|window| window.firstResponder())
        .is_some_and(|responder| {
            responder
                .downcast_ref::<NSView>()
                .is_some_and(|view| view.isDescendantOf(page))
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyboardOwner {
    Page,
    Window,
    OtherView,
}

impl KeyboardOwner {
    pub(crate) fn release_returns_to_parent(self) -> bool {
        matches!(self, Self::Page | Self::Window)
    }

    pub(crate) fn activation_returns_to_parent(self) -> bool {
        self == Self::Window
    }
}

fn keyboard_owner(page: &WKWebView, window: &NSWindow) -> KeyboardOwner {
    let Some(responder) = window.firstResponder() else {
        return KeyboardOwner::Window;
    };
    let Some(view) = responder.downcast_ref::<NSView>() else {
        return KeyboardOwner::Window;
    };
    if view.isDescendantOf(page) {
        KeyboardOwner::Page
    } else {
        KeyboardOwner::OtherView
    }
}

pub(crate) fn route_key_equivalent(
    keyboard_in_page: bool,
    keystroke: Option<gpui::Keystroke>,
    host_key_handler: Option<&dyn Fn(gpui::Keystroke) -> bool>,
    page_key_equivalent: impl FnOnce() -> bool,
) -> bool {
    if !keyboard_in_page {
        return false;
    }
    if let (Some(keystroke), Some(handler)) = (keystroke, host_key_handler)
        && handler(keystroke)
    {
        return true;
    }
    page_key_equivalent()
}

pub(super) fn release_keyboard(page: &WKWebView, parent_view: &NSView) {
    restore_keyboard(page, parent_view, KeyboardOwner::release_returns_to_parent);
}

pub(super) fn restore_window_keyboard(page: &WKWebView, parent_view: &NSView) {
    restore_keyboard(
        page,
        parent_view,
        KeyboardOwner::activation_returns_to_parent,
    );
}

fn restore_keyboard(page: &WKWebView, parent_view: &NSView, restore: fn(KeyboardOwner) -> bool) {
    let Some(window) = page.window().or_else(|| parent_view.window()) else {
        return;
    };
    if restore(keyboard_owner(page, &window)) {
        let _ = window.makeFirstResponder(Some(parent_view));
    }
}

pub(super) fn perform_edit_command(page: &WKWebView, command: objc2::runtime::Sel) {
    if page.respondsToSelector(command) {
        // SAFETY: the page responds to an NSResponder edit action taking a sender.
        let _: *mut AnyObject = unsafe {
            objc2::msg_send![page, performSelector: command, withObject: None::<&AnyObject>]
        };
    }
}
