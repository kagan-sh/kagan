//! The rows that are words alone: a person's or agent's message, and a notice.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClipboardItem, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    Styled as _, div, px, relative,
};
use kg_domain::{Role, Timestamp};

use super::work;
use crate::kagan::controls::control;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn message_view(
    id: u64,
    role: Role,
    text: &str,
    attachments: &[super::attach::Staged],
    at: Timestamp,
    who: &str,
    cx: &mut App,
) -> gpui_kit::AnyElement {
    let user = role == Role::User;
    let element = work::named("message", id);
    let label = who.to_owned();
    let copy = text.to_owned();
    let wording = (!text.trim().is_empty()).then(|| {
        div()
            .id(work::named("message-words", id))
            .ui_container()
            .type_body(cx)
            .line_height(relative(1.5))
            .text_color(cx.theme().foreground)
            .child(TextView::markdown(
                SharedString::from(format!("chat-message-md-{id}")),
                text.to_owned(),
            ))
    });
    let hover = h_flex()
        .gap_2()
        .items_center()
        .invisible()
        .group_hover("chat-message", gpui_kit::Styled::visible)
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(clock(at)),
        )
        .child(control(
            format!("chat-copy-{id}"),
            Facts::button("Copy"),
            Button::new(SharedString::from(format!("chat-copy-{id}-button")))
                .small()
                .ghost()
                .icon(gpui_kit::assets::IconName::Copy)
                .tooltip("Copy the message")
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                }),
        ));
    let body = if user {
        v_flex().items_end().gap_1().child(
            div()
                .max_w(relative(0.8))
                .bg(cx.theme().secondary)
                .rounded(px(crate::theme::radius_lg(cx)))
                .px_3()
                .py_2()
                .child(
                    v_flex()
                        .gap_2()
                        .items_start()
                        .children(super::attach::sent(attachments, cx))
                        .when_some(wording, gpui_kit::ParentElement::child),
                ),
        )
    } else {
        v_flex()
            .gap_1()
            .when_some(wording, gpui_kit::ParentElement::child)
    }
    .child(hover);
    div()
        .id(element)
        .group("chat-message")
        .ui_observe_as(Facts::label(
            format!("{label}, {}", clock(at)),
            text.to_owned(),
        ))
        .child(body)
        .into_any_element()
}

pub(super) fn notice_view(id: u64, text: &str, cx: &mut App) -> gpui_kit::AnyElement {
    div()
        .id(work::named("notice", id))
        .ui_observe_as(Facts::label(text.to_owned(), text.to_owned()))
        .type_small(cx)
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
        .into_any_element()
}

fn clock(at: Timestamp) -> SharedString {
    jiff::Timestamp::from_millisecond(at.0).map_or_else(
        |_| SharedString::default(),
        |time| {
            SharedString::from(
                time.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%H:%M")
                    .to_string(),
            )
        },
    )
}
