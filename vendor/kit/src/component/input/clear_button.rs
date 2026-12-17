use crate::component::{
    Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
};
use gpui::App;

#[inline]
pub(crate) fn clear_button(_: &App) -> Button {
    Button::new("clean")
        .icon(Icon::new(IconName::Close))
        // Icon-only: screen readers have nothing else to announce.
        .accessibility_label("Clear")
        .text()
        .xsmall()
        .tab_stop(false)
}
