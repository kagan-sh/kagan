use gpui::{App, ElementId, FocusHandle, Window};

pub(crate) fn tab_stop(
    window: &mut Window,
    cx: &mut App,
    key: impl Into<ElementId>,
) -> FocusHandle {
    window
        .use_keyed_state(key, cx, |_, cx| cx.focus_handle().tab_stop(true))
        .read(cx)
        .clone()
}
