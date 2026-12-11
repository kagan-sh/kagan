//! The sentence's doors and brackets: the quiet controls that carry its words, and the words
//! between them.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, px,
};

use super::Page;
use crate::theme::control_height;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

/// The sentence's one quiet control: its words in ink over a dashed hairline, with its own Tab
/// stop. The brackets, the link and `All runs` wear it, so a door reads as a door.
pub(super) fn quiet(
    label: impl Into<SharedString>,
    focus: &gpui_kit::FocusHandle,
    cx: &App,
) -> Button {
    let label: SharedString = label.into();
    quiet_as(
        ElementId::Name(format!("button-quiet-{label}").into()),
        label,
        focus,
        cx,
    )
}

// The same door under an id of its own, for a label a person can set.
pub(super) fn quiet_as(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    focus: &gpui_kit::FocusHandle,
    cx: &App,
) -> Button {
    Button::new(id)
        .text()
        .label(label)
        .border_b_1()
        .border_dashed()
        .border_color(cx.theme().muted_foreground)
        .track_focus(focus)
        .tab_stop(true)
}

/// One quiet bracket: a word of the sentence that opens its own small menu.
pub(super) fn bracket<M>(
    id: &'static str,
    label: impl Into<SharedString>,
    name: &'static str,
    spoken: String,
    focus: &gpui_kit::FocusHandle,
    menu: M,
    cx: &mut Context<Page>,
) -> AnyElement
where
    M: Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
{
    let trigger = quiet(label, focus, cx)
        .h(px(control_height(cx)))
        .tooltip(name)
        .dropdown_menu(menu);
    div()
        .id(id)
        .ui_report_as(Facts {
            value: Some(spoken.into()),
            focus: Some(focus.clone()),
            ..Facts::button(name)
        })
        .child(trigger)
        .into_any_element()
}

pub(super) fn word(text: &str, size: f32, cx: &App) -> AnyElement {
    div()
        .text_size(px(size))
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
        .into_any_element()
}
