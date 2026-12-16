use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext};

/// Whether `kg ui` reports an element as disabled.
pub(crate) fn disabled_of(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> Option<bool> {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .and_then(|element| element.disabled)
    })
    .unwrap()
}
