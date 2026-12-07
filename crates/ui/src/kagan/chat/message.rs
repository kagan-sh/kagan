//! The rows that are words alone: a person's or agent's message, and a notice.

use gpui_kit::assets::IconName;
use gpui_kit::base::SelectableText;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::text::TextView;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, ElementId, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
    div, px, relative,
};
use kg_domain::{Attachment, MentionOf, Role, Timestamp};

use super::{ChatView, work};
use crate::kagan::controls::control;
use crate::theme::{TypeScale as _, quiet_ink};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) fn message_view(
    id: u64,
    role: Role,
    text: &str,
    attachments: &[Attachment],
    at: Timestamp,
    chat: &WeakEntity<ChatView>,
    cx: &mut App,
) -> AnyElement {
    let user = role == Role::User;
    let element = work::named("message", id);
    let Ok((thread, who)) = chat.read_with(cx, |this, cx| {
        (this.thread.clone(), ChatView::who(this, cx))
    }) else {
        return div().into_any_element();
    };
    let label = if user {
        "You".to_owned()
    } else {
        who.to_string()
    };
    let wording = (!text.trim().is_empty()).then(|| {
        let view = TextView::markdown(
            SharedString::from(format!("chat-message-md-{id}")),
            text.to_owned(),
        )
        .selection_order(super::order(id, 0, 0));
        // Only an agent's reply can hold a prototype; the person's own words stay words.
        let view = if user {
            view
        } else {
            view.markdown_block_parser(move |node, parse| {
                super::prototype::claim(node, parse, &thread, id)
            })
            .markdown_block_renderer(super::prototype::NAME, super::prototype::draw)
        };
        div()
            .id(work::named("message-words", id))
            .ui_container()
            // The column sizes this box to the bubble's width, never to the paragraph's longest
            // line: a width only the content decides would let a long line paint past the bubble.
            .w_full()
            .min_w_0()
            .type_body(cx)
            .line_height(relative(1.5))
            .text_color(cx.theme().foreground)
            .child(view)
    });
    let files = file_chips(id, attachments, cx);
    let cards = super::attach::sent(
        &attachments
            .iter()
            .filter(|attachment| match attachment {
                Attachment::Image { .. } => true,
                // A file the person attached is a card; a file the prompt named is a chip.
                Attachment::File { uri, .. } => !uri.starts_with("file://"),
                Attachment::Mention { .. } => false,
            })
            .cloned()
            .map(super::attach::Staged::new)
            .collect::<Vec<_>>(),
        cx,
    );
    let hover = hover_actions(id, at, text.to_owned(), cx);
    let body = if user {
        v_flex().items_end().child(
            div()
                .id(work::named("message-bubble", id))
                .ui_container()
                .max_w(relative(0.8))
                .bg(cx.theme().secondary)
                .rounded(px(crate::theme::radius_lg(cx)))
                .px_3()
                .py_2()
                .child(
                    v_flex()
                        .gap_2()
                        .items_start()
                        .children(cards)
                        .when_some(wording, gpui_kit::ParentElement::child)
                        .children(files),
                ),
        )
    } else {
        v_flex()
            .gap_1()
            .children(cards)
            .when_some(wording, gpui_kit::ParentElement::child)
            .children(files)
    };
    div()
        .id(element)
        .relative()
        .group("chat-message")
        .ui_observe_as(Facts::label(
            format!("{label}, {}", clock(at)),
            text.to_owned(),
        ))
        .child(body)
        .child(hover)
        .into_any_element()
}

// The time and Copy that overlay a message's end, so they take no height: a message keeps the
// transcript's 8 pt gap under it, and showing them on hover moves nothing.
fn hover_actions(id: u64, at: Timestamp, text: String, cx: &mut App) -> AnyElement {
    h_flex()
        .absolute()
        .right_0()
        .bottom_0()
        .pl_2()
        .gap_2()
        .items_center()
        .rounded(px(crate::theme::radius_sm(cx)))
        .bg(cx.theme().secondary)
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
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                }),
        ))
        .into_any_element()
}

// The files and things a message carries, each a chip with its own name and mark: the person can
// see what went with the words without opening the agent's view of them.
fn file_chips(id: u64, attachments: &[Attachment], cx: &App) -> Option<AnyElement> {
    let files: Vec<AnyElement> = attachments
        .iter()
        .enumerate()
        .filter_map(|(index, attachment)| match attachment {
            Attachment::File { name, uri, .. } if uri.starts_with("file://") => {
                Some(chip(index, id, name, "File", IconName::FileText, cx))
            }
            Attachment::Mention { of, name, .. } => {
                let (kind, icon) = match of {
                    MentionOf::Folder => ("Folder", IconName::Folder),
                    MentionOf::Thread => ("Thread", IconName::MessagesSquare),
                    MentionOf::Project => ("Project", IconName::Boxes),
                };
                Some(chip(index, id, name, kind, icon, cx))
            }
            Attachment::Image { .. } | Attachment::File { .. } => None,
        })
        .collect();
    (!files.is_empty()).then(|| {
        h_flex()
            .gap_1()
            .flex_wrap()
            .min_w_0()
            .children(files)
            .into_any_element()
    })
}

fn chip(index: usize, id: u64, name: &str, kind: &str, icon: IconName, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let tip = name.to_owned();
    let label = format!("{kind} {name}");
    div()
        .id(ElementId::Name(format!("chat-file-{id}-{index}").into()))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .ui_observe_as(Facts::label(label, name.to_owned()))
        .flex()
        .items_center()
        .gap_1()
        .min_w_0()
        .max_w(px(280.))
        .px_2()
        .h(px(crate::theme::control_height(cx)))
        .rounded(px(crate::theme::radius_xs(cx)))
        .bg(cx.theme().background)
        .child(Icon::new(icon).xsmall().text_color(muted))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .type_caption(cx)
                .child(name.to_owned()),
        )
        .into_any_element()
}

pub(super) fn notice_view(id: u64, text: &str, cx: &mut App) -> AnyElement {
    div()
        .id(work::named("notice", id))
        .ui_observe_as(Facts::label(text.to_owned(), text.to_owned()))
        .type_small(cx)
        .text_color(quiet_ink(cx))
        .child(
            SelectableText::new(
                gpui_kit::ElementId::Name(format!("chat-notice-text-{id}").into()),
                text.to_owned(),
            )
            .document_order(super::order(id, 0, 0)),
        )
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
