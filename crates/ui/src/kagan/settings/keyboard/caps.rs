use gpui_kit::component::h_flex;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::{
    AnyElement, App, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div,
};

use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;

pub(super) fn status(
    id: &str,
    label: &'static str,
    text: &'static str,
    muted: Hsla,
    cx: &App,
) -> impl IntoElement {
    div()
        .id(ElementId::Name(format!("shortcut-{id}").into()))
        .ui_container()
        .aria_label(label)
        .type_caption(cx)
        .text_color(muted)
        .child(text)
}

pub(super) fn keycaps(id: &str, strokes: &[gpui_kit::Keystroke]) -> AnyElement {
    div()
        .id(ElementId::Name(format!("shortcut-{id}").into()))
        .ui_container()
        .aria_label(SharedString::from(crate::kagan::controls::keys_text(
            strokes,
        )))
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .children(strokes.iter().cloned().map(Kbd::new)),
        )
        .into_any_element()
}

pub(super) fn parse(key: &str) -> Vec<gpui_kit::Keystroke> {
    key.split_whitespace()
        .filter_map(|key| kg_core::parse_key(key).ok())
        .collect()
}

pub(super) fn taken(key: &str, by: &str) -> String {
    format!(
        "{} is already used by {by}.",
        crate::kagan::controls::keys_text(&parse(key))
    )
}
