mod actions;
mod environment;
pub(super) mod page;
mod secret;

use gpui::{AnyWindowHandle, TestAppContext};

use crate::tests::kagan::{click, open_settings};

pub(in crate::tests::settings) fn open_plugin_section(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: &str,
) {
    open_settings(cx, window);
    click(cx, window, &format!("settings-section-plugin-{id}"));
}
