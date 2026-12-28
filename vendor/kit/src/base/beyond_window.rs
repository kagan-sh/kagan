use gpui::{App, Bounds, Deferred, Global, Pixels, Window};

struct PopupsBeyondWindow(bool);

impl Global for PopupsBeyondWindow {}

pub fn popups_beyond_window(cx: &App) -> bool {
    cx.try_global::<PopupsBeyondWindow>()
        .is_none_or(|setting| setting.0)
}

pub fn set_popups_beyond_window(enabled: bool, cx: &mut App) {
    if popups_beyond_window(cx) == enabled {
        return;
    }
    cx.set_global(PopupsBeyondWindow(enabled));
    cx.refresh_windows();
}

pub(crate) trait ExtendBeyondWindow {
    fn extend_beyond_window(self, cx: &App) -> Self;
}

impl ExtendBeyondWindow for Deferred {
    #[cfg(feature = "gpui-fast")]
    fn extend_beyond_window(self, cx: &App) -> Self {
        if popups_beyond_window(cx) {
            self.beyond_window()
        } else {
            self
        }
    }

    #[cfg(not(feature = "gpui-fast"))]
    fn extend_beyond_window(self, _: &App) -> Self {
        self
    }
}

#[cfg(feature = "gpui-fast")]
pub(crate) fn beyond_window_area(window: &Window) -> Option<Bounds<Pixels>> {
    window.beyond_window_area()
}

#[cfg(not(feature = "gpui-fast"))]
pub(crate) fn beyond_window_area(_: &Window) -> Option<Bounds<Pixels>> {
    None
}
