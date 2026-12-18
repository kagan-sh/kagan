//! Modifiers for pointer events, also while the window is inactive.
//!
//! A Cmd-click on a link brings the browser to the front. macOS sends no
//! `flagsChanged` to an inactive app, and the mouse moves it still delivers to
//! the window carry modifier flags without the held Cmd key, so the editor
//! treated the pointer as "Cmd not held" until the user released and pressed
//! Cmd again inside the app.

use gpui::{Modifiers, Window};

/// The modifiers to use for a pointer event that arrived with
/// `event_modifiers` in `window`.
///
/// While the window is active, the event is up to date and is used as it is.
/// While it is inactive, the current keyboard state is read from the platform
/// where it can be read (macOS); elsewhere the event's modifiers are kept.
pub(crate) fn pointer_modifiers(event_modifiers: Modifiers, window: &Window) -> Modifiers {
    resolve_pointer_modifiers(
        event_modifiers,
        window.is_window_active(),
        current_modifiers,
    )
}

/// Picks the event's modifiers for an active window and the platform's
/// current modifiers (when known) for an inactive one. `current` is only
/// asked for an inactive window.
fn resolve_pointer_modifiers(
    event_modifiers: Modifiers,
    window_active: bool,
    current: impl FnOnce() -> Option<Modifiers>,
) -> Modifiers {
    if window_active {
        return event_modifiers;
    }
    current().unwrap_or(event_modifiers)
}

#[cfg(target_os = "macos")]
fn current_modifiers() -> Option<Modifiers> {
    use objc2_app_kit::{NSEvent, NSEventModifierFlags};

    // The hardware state, also while another app is active.
    let flags = NSEvent::modifierFlags_class();
    Some(Modifiers {
        control: flags.contains(NSEventModifierFlags::Control),
        alt: flags.contains(NSEventModifierFlags::Option),
        shift: flags.contains(NSEventModifierFlags::Shift),
        platform: flags.contains(NSEventModifierFlags::Command),
        function: flags.contains(NSEventModifierFlags::Function),
    })
}

#[cfg(not(target_os = "macos"))]
fn current_modifiers() -> Option<Modifiers> {
    None
}
