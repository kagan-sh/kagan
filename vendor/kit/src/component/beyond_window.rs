//! Popup layers that extend past their window.
//!
//! With GPUI Fast, a `deferred` layer can be shown beyond its window where the
//! platform can draw there; its input, focus and accessibility stay the
//! window's. The default engine cannot, and the layer stays in the window.

use gpui::{App, Deferred};

/// Lets a popup layer extend past its window.
pub(crate) trait ExtendBeyondWindow {
    /// Shows the layer beyond its window where the engine and platform can
    /// and the application allows it, in the window elsewhere.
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
