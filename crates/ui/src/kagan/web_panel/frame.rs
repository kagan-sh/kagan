use crate::{theme::TypeScale as _, ui_observe::UiObserveExt as _, ui_registry::Facts};
use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Role, SharedString, Styled as _, div, prelude::FluentBuilder as _,
};
use kg_kit::component::ActiveTheme as _;

fn frame_id(slot: &str) -> ElementId {
    ElementId::Name(format!("web-panel-{slot}").into())
}

pub(crate) fn node_id(slot: &str) -> String {
    format!("{:?}", frame_id(slot))
}

pub(super) fn frame(id: &str, title: &str, content: AnyElement) -> AnyElement {
    div()
        .id(frame_id(id))
        .size_full()
        .min_h_0()
        .overflow_hidden()
        .ui_observe_as(Facts {
            role: Role::Document,
            name: title.to_owned().into(),
            value: None,
            disabled: false,
            selected: None,
            focus: None,
            hint: None,
        })
        .child(content)
        .into_any_element()
}

pub(super) fn sentence(id: &str, note: &str, fill: bool, cx: &App) -> AnyElement {
    sentence_with(id, note, fill, true, cx)
}

pub(in crate::kagan) fn loading(id: &str, cx: &App) -> AnyElement {
    sentence_with(id, "Loading…", true, false, cx)
}

fn sentence_with(id: &str, note: &str, fill: bool, danger: bool, cx: &App) -> AnyElement {
    div()
        .w_full()
        .when(fill, gpui::Styled::h_full)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .id(ElementId::Name(format!("web-panel-{id}-note").into()))
                .ui_observe_as(Facts {
                    role: Role::Label,
                    name: note.to_owned().into(),
                    value: None,
                    disabled: false,
                    selected: None,
                    focus: None,
                    hint: None,
                })
                .type_caption(cx)
                .text_color(if danger {
                    cx.theme().danger
                } else {
                    cx.theme().muted_foreground
                })
                .child(SharedString::from(note.to_owned())),
        )
        .into_any_element()
}
