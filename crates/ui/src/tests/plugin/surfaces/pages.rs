use gpui_kit::{AnyWindowHandle, AppContext as _, ElementId, TestAppContext};

pub(in crate::tests) fn origin_x(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> f32 {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .unwrap_or_else(|| panic!("{name} is not drawn"))
            .bounds
            .origin
            .x
            .as_f32()
    })
    .unwrap()
}

pub(in crate::tests) fn origin_y(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    name: &str,
) -> f32 {
    cx.update_window(window, |_, window, _| {
        crate::ui_registry::find(window, &ElementId::Name(name.to_owned().into()))
            .unwrap_or_else(|| panic!("{name} is not drawn"))
            .bounds
            .origin
            .y
            .as_f32()
    })
    .unwrap()
}
