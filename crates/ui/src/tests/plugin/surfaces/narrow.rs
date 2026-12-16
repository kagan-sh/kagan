use gpui_kit::{AnyWindowHandle, TestAppContext, px, size};

/// The minimum window: the list and the page fit side by side, and the drawer has no room.
pub(in crate::tests) fn narrow(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.simulate_window_resize(window, size(px(696.), px(800.)));
    cx.run_until_parked();
}
