use gpui::{CursorStyle, MouseButton, Pixels, Point, ScrollDelta};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MOUSE_EVENT_KIND, COREWEBVIEW2_MOUSE_EVENT_KIND_HORIZONTAL_WHEEL,
    COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE, COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOUBLE_CLICK,
    COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOWN, COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_UP,
    COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOUBLE_CLICK,
    COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOWN,
    COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_UP, COREWEBVIEW2_MOUSE_EVENT_KIND_MOVE,
    COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOUBLE_CLICK,
    COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOWN, COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_UP,
    COREWEBVIEW2_MOUSE_EVENT_KIND_WHEEL, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS,
    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_CONTROL,
    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_LEFT_BUTTON,
    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_MIDDLE_BUTTON,
    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE, COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_RIGHT_BUTTON,
    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_SHIFT, ICoreWebView2CompositionController,
    ICoreWebView2Controller,
};
use windows::{
    Win32::{
        Foundation::POINT,
        UI::WindowsAndMessaging::{
            HCURSOR, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_NO, IDC_SIZENESW, IDC_SIZENS,
            IDC_SIZENWSE, IDC_SIZEWE, LoadCursorW, SPI_GETWHEELSCROLLCHARS,
            SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetCursor,
            SystemParametersInfoW,
        },
    },
    core::Interface,
};

use crate::Error;

#[derive(Clone, Copy, Debug)]
pub(crate) enum PageCursor {
    Style(CursorStyle),
    Custom(*mut std::ffi::c_void),
}

#[derive(Clone, Copy, Debug)]
pub(super) enum PageButton {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum PagePointer {
    Move {
        x: i32,
        y: i32,
        left: bool,
        right: bool,
        middle: bool,
        control: bool,
        shift: bool,
    },
    Leave,
    Button {
        x: i32,
        y: i32,
        button: PageButton,
        down: bool,
        double: bool,
        control: bool,
        shift: bool,
    },
    Wheel {
        x: i32,
        y: i32,
        delta_x: i32,
        delta_y: i32,
        control: bool,
        shift: bool,
    },
}

pub(crate) fn page_owns_pointer_cursor(pointer_in_page: bool, layer_hovered: bool) -> bool {
    pointer_in_page && layer_hovered
}

pub(crate) fn layer_pointer_move(
    hovered: bool,
    was_hovered: bool,
    capturing: bool,
) -> (bool, bool) {
    (hovered || capturing, was_hovered && !hovered && !capturing)
}

pub(crate) fn layer_pointer_down(hovered: bool) -> bool {
    hovered
}

pub(crate) fn layer_pointer_up(
    hovered: bool,
    button_captured: bool,
    other_captured: bool,
) -> (bool, bool) {
    (
        hovered || button_captured,
        button_captured && !hovered && !other_captured,
    )
}

pub(super) fn button_mask(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0b001),
        MouseButton::Right => Some(0b010),
        MouseButton::Middle => Some(0b100),
        MouseButton::Navigate(_) => None,
    }
}

pub(super) fn page_button(button: MouseButton) -> Option<PageButton> {
    match button {
        MouseButton::Left => Some(PageButton::Left),
        MouseButton::Right => Some(PageButton::Right),
        MouseButton::Middle => Some(PageButton::Middle),
        MouseButton::Navigate(_) => None,
    }
}

pub(crate) fn page_point(origin: Point<Pixels>, position: Point<Pixels>, scale: f32) -> (i32, i32) {
    let point = position - origin;
    (
        rounded_i32(f64::from(point.x) * f64::from(scale)),
        rounded_i32(f64::from(point.y) * f64::from(scale)),
    )
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the range checks above keep the value within i32"
)]
fn rounded_i32(value: f64) -> i32 {
    let rounded = value.round();
    if rounded.is_nan() {
        0
    } else if rounded >= f64::from(i32::MAX) {
        i32::MAX
    } else if rounded <= f64::from(i32::MIN) {
        i32::MIN
    } else {
        rounded as i32
    }
}

pub(super) fn wheel_scroll_amounts() -> (f64, f64) {
    let mut lines = 3u32;
    let mut chars = 3u32;
    // SAFETY: SPI writes into a local u32; a failed call leaves the defaults.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some((&raw mut lines).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    // SAFETY: SPI writes into a local u32; a failed call leaves the defaults.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLCHARS,
            0,
            Some((&raw mut chars).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    (f64::from(lines.max(1)), f64::from(chars.max(1)))
}

pub(crate) fn wheel_deltas(delta: ScrollDelta, scroll_lines: f64, scroll_chars: f64) -> (i32, i32) {
    let (x, y) = match delta {
        ScrollDelta::Lines(point) => (f64::from(point.x), f64::from(point.y)),
        ScrollDelta::Pixels(point) => (f64::from(point.x) / 40.0, f64::from(point.y) / 40.0),
    };
    let lines = scroll_lines.max(1.0);
    let chars = scroll_chars.max(1.0);
    let delta_y = rounded_i32(y / lines * 120.0);
    let delta_x = rounded_i32(-x / chars * 120.0);
    (delta_x, delta_y)
}

pub(super) fn set_cursor(cursor: Option<*mut std::ffi::c_void>) {
    // SAFETY: the page cursor is valid for SetCursor for the page's lifetime.
    unsafe {
        let _ = SetCursor(cursor.map(HCURSOR));
    }
}

pub(crate) fn style_for(cursor: Option<*mut std::ffi::c_void>) -> Option<PageCursor> {
    let raw = cursor?;
    // SAFETY: LoadCursorW with a system IDC returns a shared HCURSOR; pointer equality is stable.
    let system = |id| unsafe { LoadCursorW(None, id).ok().map(|cursor| cursor.0) };
    let matched = [
        (system(IDC_IBEAM), CursorStyle::IBeam),
        (system(IDC_HAND), CursorStyle::PointingHand),
        (system(IDC_SIZEWE), CursorStyle::ResizeLeftRight),
        (system(IDC_SIZENS), CursorStyle::ResizeUpDown),
        (system(IDC_SIZENWSE), CursorStyle::ResizeUpLeftDownRight),
        (system(IDC_SIZENESW), CursorStyle::ResizeUpRightDownLeft),
        (system(IDC_CROSS), CursorStyle::Crosshair),
        (system(IDC_NO), CursorStyle::OperationNotAllowed),
        (system(IDC_ARROW), CursorStyle::Arrow),
    ]
    .into_iter()
    .find_map(|(handle, style)| (handle == Some(raw)).then_some(style));
    Some(match matched {
        Some(style) => PageCursor::Style(style),
        None => PageCursor::Custom(raw),
    })
}

pub(super) fn send_pointer(
    controller: &ICoreWebView2Controller,
    event: PagePointer,
) -> Result<(), Error> {
    let composition = controller
        .cast::<ICoreWebView2CompositionController>()
        .map_err(Error::io)?;
    if let PagePointer::Wheel {
        x,
        y,
        delta_x,
        delta_y,
        control,
        shift,
    } = event
    {
        let keys = wheel_keys(control, shift);
        let point = POINT { x, y };
        // SAFETY: the composition controller is live; the point matches bounds units.
        unsafe {
            if delta_y != 0 {
                composition
                    .SendMouseInput(
                        COREWEBVIEW2_MOUSE_EVENT_KIND_WHEEL,
                        keys,
                        delta_y.cast_unsigned(),
                        point,
                    )
                    .map_err(Error::io)?;
            }
            if delta_x != 0 {
                composition
                    .SendMouseInput(
                        COREWEBVIEW2_MOUSE_EVENT_KIND_HORIZONTAL_WHEEL,
                        keys,
                        delta_x.cast_unsigned(),
                        point,
                    )
                    .map_err(Error::io)?;
            }
        }
        return Ok(());
    }
    let (kind, keys, data, point) = event_parts(event);
    // SAFETY: this controller hosts the page in a composition visual.
    unsafe { composition.SendMouseInput(kind, keys, data, point) }.map_err(Error::io)
}

fn event_parts(
    event: PagePointer,
) -> (
    COREWEBVIEW2_MOUSE_EVENT_KIND,
    COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS,
    u32,
    POINT,
) {
    let (kind, x, y, left, right, middle, control, shift) = match event {
        PagePointer::Move {
            x,
            y,
            left,
            right,
            middle,
            control,
            shift,
        } => (
            COREWEBVIEW2_MOUSE_EVENT_KIND_MOVE,
            x,
            y,
            left,
            right,
            middle,
            control,
            shift,
        ),
        PagePointer::Leave => (
            COREWEBVIEW2_MOUSE_EVENT_KIND_LEAVE,
            0,
            0,
            false,
            false,
            false,
            false,
            false,
        ),
        PagePointer::Button {
            x,
            y,
            button,
            down,
            double,
            control,
            shift,
        } => {
            let kind = match (button, down, double) {
                (PageButton::Left, true, true) => {
                    COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOUBLE_CLICK
                }
                (PageButton::Left, true, false) => COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_DOWN,
                (PageButton::Left, false, _) => COREWEBVIEW2_MOUSE_EVENT_KIND_LEFT_BUTTON_UP,
                (PageButton::Right, true, true) => {
                    COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOUBLE_CLICK
                }
                (PageButton::Right, true, false) => COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_DOWN,
                (PageButton::Right, false, _) => COREWEBVIEW2_MOUSE_EVENT_KIND_RIGHT_BUTTON_UP,
                (PageButton::Middle, true, true) => {
                    COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOUBLE_CLICK
                }
                (PageButton::Middle, true, false) => {
                    COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_DOWN
                }
                (PageButton::Middle, false, _) => COREWEBVIEW2_MOUSE_EVENT_KIND_MIDDLE_BUTTON_UP,
            };
            let (left, right, middle) = match button {
                PageButton::Left => (down, false, false),
                PageButton::Right => (false, down, false),
                PageButton::Middle => (false, false, down),
            };
            (kind, x, y, left, right, middle, control, shift)
        }
        PagePointer::Wheel { .. } => unreachable!(),
    };
    let mut keys = COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE;
    if control {
        keys |= COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_CONTROL;
    }
    if shift {
        keys |= COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_SHIFT;
    }
    if left {
        keys |= COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_LEFT_BUTTON;
    }
    if right {
        keys |= COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_RIGHT_BUTTON;
    }
    if middle {
        keys |= COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_MIDDLE_BUTTON;
    }
    (kind, keys, 0, POINT { x, y })
}

fn wheel_keys(control: bool, shift: bool) -> COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS {
    let mut keys = COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_NONE;
    if control {
        keys |= COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_CONTROL;
    }
    if shift {
        keys |= COREWEBVIEW2_MOUSE_EVENT_VIRTUAL_KEYS_SHIFT;
    }
    keys
}
