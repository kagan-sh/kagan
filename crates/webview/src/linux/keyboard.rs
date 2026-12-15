use std::ffi::c_ulong;

use gdkx11::{X11Display, X11Window};
use gtk::{
    gdk,
    glib::{Propagation, translate::ToGlibPtr as _},
    prelude::*,
};
use x11::xlib;

pub(super) fn register(page: &gtk::Widget, host: c_ulong) {
    let forward = move |widget: &gtk::Widget, key: &gdk::EventKey| {
        let Some(xid) = page_xid(widget) else {
            return Propagation::Proceed;
        };
        let Some((display, xdisplay)) = display() else {
            return Propagation::Proceed;
        };
        if input_focus(xdisplay) == xid {
            return Propagation::Proceed;
        }
        let press = key.event_type() == gdk::EventType::KeyPress;
        send_key(&display, xdisplay, host, key, press);
        Propagation::Stop
    };
    page.connect_key_press_event(forward);
    page.connect_key_release_event(forward);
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
