use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Role, SharedString, Styled as _, Window, div,
};
use kg_kit::component::ActiveTheme as _;

use super::surface::Slot;
pub(crate) mod agent;
mod drive;
mod native;
mod page_watch;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn body(slot: &Slot, window: &mut Window, cx: &mut App) -> AnyElement {
    let Some(file) = slot.web.clone() else {
        return div().into_any_element();
    };
    let content = native::body(slot, &file, window, cx);
    frame(&slot.id, &slot.title, content)
}

pub(crate) use drive::{
    action as evaluate_action, has_page, panel_for_node, panels, snapshot as evaluate_snapshot,
};
pub(crate) use native::{clear, deliver, drop_plugin, forget, load, make_room, repaint, sync};

pub(crate) fn failed(slot: &str, cx: &App) -> Option<String> {
    native::failure(slot, cx)
}

fn frame_id(slot: &str) -> ElementId {
    ElementId::Name(format!("web-panel-{slot}").into())
}

pub(crate) fn node_id(slot: &str) -> String {
    format!("{:?}", frame_id(slot))
}

fn frame(id: &str, title: &str, content: AnyElement) -> AnyElement {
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

fn sentence(id: &str, note: &str, fill: bool, cx: &App) -> AnyElement {
    sentence_with(id, note, fill, true, cx)
}

pub(super) fn loading(id: &str, cx: &App) -> AnyElement {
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

#[cfg(test)]
mod tests;

#[cfg(all(test, target_os = "macos"))]
pub(crate) use tests::inject;
#[cfg(test)]
pub(crate) use tests::{
    FakeControl, FakePage, TestPage, fake_page, page_failed, page_held, page_load_failed,
    serve_page, testing_page, testing_page_retried, testing_pages, testing_set_seen,
};
#[cfg(all(test, target_os = "macos"))]
pub(crate) use tests::{mark_stale, queue_page};
