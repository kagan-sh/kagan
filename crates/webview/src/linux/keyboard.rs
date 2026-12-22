use std::{ffi::c_ulong, rc::Rc};

use gdkx11::{X11Display, X11Window};
use gpui::{Keystroke, Modifiers};
use gtk::{
    gdk,
    glib::{Propagation, translate::ToGlibPtr as _},
    prelude::*,
};
use x11::xlib;

type HostKeys = Option<Box<dyn Fn(Keystroke) -> bool>>;

pub(super) fn register(page: &gtk::Widget, host: c_ulong, host_keys: HostKeys) {
    let host_keys = Rc::new(host_keys);
    let press_keys = Rc::clone(&host_keys);
    let press =
        move |widget: &gtk::Widget, key: &gdk::EventKey| route(&press_keys, widget, host, key);
    let release_keys = Rc::clone(&host_keys);
    let release =
        move |widget: &gtk::Widget, key: &gdk::EventKey| route(&release_keys, widget, host, key);
    page.connect_key_press_event(press);
    page.connect_key_release_event(release);
}

fn route(
    host_keys: &HostKeys,
    widget: &gtk::Widget,
    host: c_ulong,
    key: &gdk::EventKey,
) -> Propagation {
    let Some(xid) = page_xid(widget) else {
        return Propagation::Proceed;
    };
    let Some((display, xdisplay)) = display() else {
        return Propagation::Proceed;
    };
    let press = key.event_type() == gdk::EventType::KeyPress;
    if input_focus(xdisplay) == xid {
        if press
            && let Some(handler) = host_keys.as_ref()
            && let Some(keystroke) = keystroke_from_key(key)
            && handler(keystroke)
        {
            return Propagation::Stop;
        }
        return Propagation::Proceed;
    }
    send_key(&display, xdisplay, host, key, press);
    Propagation::Stop
}

fn keystroke_from_key(key: &gdk::EventKey) -> Option<Keystroke> {
    let state = key.state();
    let modifiers = Modifiers {
        control: state.contains(gdk::ModifierType::CONTROL_MASK),
        alt: state.contains(gdk::ModifierType::MOD1_MASK),
        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        platform: state.contains(gdk::ModifierType::SUPER_MASK)
            || state.contains(gdk::ModifierType::META_MASK),
        function: false,
    };
    let keyval = key.keyval();
    let name = named_key(keyval).or_else(|| {
        keyval
            .to_unicode()
            .map(|character| crate::keyboard::unshifted_char(character).to_string())
    })?;
    Some(Keystroke {
        modifiers,
        key: name,
        key_char: None,
    })
}

fn named_key(keyval: gdk::keys::Key) -> Option<String> {
    let name = keyval.name()?;
    let name = match name.as_str() {
        "Escape" => "escape",
        "Return" | "KP_Enter" => "enter",
        "Tab" | "ISO_Left_Tab" => "tab",
        "BackSpace" => "backspace",
        "Delete" => "delete",
        "Insert" => "insert",
        "Home" => "home",
        "End" => "end",
        "Page_Up" | "KP_Page_Up" => "pageup",
        "Page_Down" | "KP_Page_Down" => "pagedown",
        "Up" | "KP_Up" => "up",
        "Down" | "KP_Down" => "down",
        "Left" | "KP_Left" => "left",
        "Right" | "KP_Right" => "right",
        "space" => "space",
        _ => {
            let number = name
                .strip_prefix('F')
                .and_then(|rest| rest.parse::<u8>().ok())?;
            if !(1..=35).contains(&number) {
                return None;
            }
            return Some(format!("f{number}"));
        }
    };
    Some(name.to_owned())
}

pub(super) fn focus(page: &gtk::Widget) {
    if let Some(xid) = page_xid(page)
        && let Some((display, xdisplay)) = display()
    {
        set_input_focus(&display, xdisplay, xid);
    }
}

pub(super) fn focus_if_active(page: &gtk::Widget, host: c_ulong) {
    let Some(xid) = page_xid(page) else {
        return;
    };
    let Some((display, xdisplay)) = display() else {
        return;
    };
    let focused = input_focus(xdisplay);
    if focused != xid && is_within(xdisplay, focused, host) {
        set_input_focus(&display, xdisplay, xid);
    }
}

pub(super) fn release(page: &gtk::Widget, host: c_ulong) {
    let Some((display, xdisplay)) = display() else {
        return;
    };
    if page_xid(page).is_some_and(|xid| input_focus(xdisplay) == xid) {
        set_input_focus(&display, xdisplay, host);
    }
}

fn is_within(xdisplay: *mut xlib::Display, mut window: c_ulong, ancestor: c_ulong) -> bool {
    while window > 1 {
        if window == ancestor {
            return true;
        }
        let (mut root, mut parent) = (0, 0);
        let mut children = std::ptr::null_mut();
        let mut count = 0;
        // SAFETY: A valid Xlib connection and out pointers; the child list is freed.
        let ok = unsafe {
            let ok = xlib::XQueryTree(
                xdisplay,
                window,
                &raw mut root,
                &raw mut parent,
                &raw mut children,
                &raw mut count,
            );
            if !children.is_null() {
                xlib::XFree(children.cast());
            }
            ok
        };
        if ok == 0 || parent == root {
            return false;
        }
        window = parent;
    }
    false
}

fn page_xid(page: &gtk::Widget) -> Option<c_ulong> {
    xid(&page.window()?.toplevel())
}

fn xid(window: &gdk::Window) -> Option<c_ulong> {
    Some(window.downcast_ref::<X11Window>()?.xid())
}

fn display() -> Option<(X11Display, *mut xlib::Display)> {
    let display = gdk::Display::default()?.downcast::<X11Display>().ok()?;
    // SAFETY: `display` is a live GdkX11Display; its Xlib connection lives as long as it.
    let xdisplay = unsafe { gdkx11::ffi::gdk_x11_display_get_xdisplay(display.to_glib_none().0) };
    Some((display, xdisplay))
}

fn input_focus(xdisplay: *mut xlib::Display) -> c_ulong {
    let (mut window, mut revert_to) = (0, 0);
    // SAFETY: A valid Xlib connection and out pointers.
    unsafe { xlib::XGetInputFocus(xdisplay, &raw mut window, &raw mut revert_to) };
    window
}

fn set_input_focus(display: &X11Display, xdisplay: *mut xlib::Display, xid: c_ulong) {
    display.error_trap_push();
    // SAFETY: A valid Xlib connection; errors are caught by the trap.
    unsafe { xlib::XSetInputFocus(xdisplay, xid, xlib::RevertToParent, xlib::CurrentTime) };
    display.error_trap_pop_ignored();
}

fn send_key(
    display: &X11Display,
    xdisplay: *mut xlib::Display,
    host: c_ulong,
    key: &gdk::EventKey,
    press: bool,
) {
    // SAFETY: A valid Xlib connection.
    let root = unsafe { xlib::XDefaultRootWindow(xdisplay) };
    let state = (key.state().bits() & 0x1fff) | (u32::from(key.group() & 3) << 13);
    let mut event = xlib::XEvent::from(xlib::XKeyEvent {
        type_: if press {
            xlib::KeyPress
        } else {
            xlib::KeyRelease
        },
        serial: 0,
        send_event: xlib::True,
        display: xdisplay,
        window: host,
        root,
        subwindow: 0,
        time: xlib::Time::from(key.time()),
        x: 0,
        y: 0,
        x_root: 0,
        y_root: 0,
        state,
        keycode: u32::from(key.hardware_keycode()),
        same_screen: xlib::True,
    });
    display.error_trap_push();
    // SAFETY: A valid Xlib connection and key event; errors are caught by the trap.
    unsafe {
        xlib::XSendEvent(
            xdisplay,
            host,
            xlib::False,
            xlib::NoEventMask,
            &raw mut event,
        );
        xlib::XFlush(xdisplay);
    }
    display.error_trap_pop_ignored();
}
