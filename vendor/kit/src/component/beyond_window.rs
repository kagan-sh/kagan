use gpui::{App, Deferred};

pub(crate) trait ExtendBeyondWindow {
    fn extend_beyond_window(self, cx: &App) -> Self;
}

impl ExtendBeyondWindow for Deferred {
    #[cfg(feature = "gpui-fast")]
    fn extend_beyond_window(self, cx: &App) -> Self {
        if crate::base::popups_beyond_window(cx) {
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
