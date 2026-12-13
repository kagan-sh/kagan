use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{Op, QueuedMessage, ThreadOp};

use super::ChatView;
use super::edit::Editing;
use crate::design::note::ComposerNote;
use crate::design::{IconButton, SpaceStep, space};
use crate::kagan::controls::control;
use crate::theme::{TypeScale as _, row_height};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const STEER: &str = "Steer now: cancel the reply and send this next";

pub(super) fn rows(view: &mut ChatView, cx: &mut Context<ChatView>) -> Option<AnyElement> {
    let held: Vec<QueuedMessage> = Workspace::global(cx).read(cx).queued(&view.thread).to_vec();
    // An archived thread takes no send, so a row over its box would offer nothing that works.
    if held.is_empty() || view.archived(cx) {
        if view
            .editing
            .as_ref()
            .is_some_and(|editing| editing.queued_id().is_some())
        {
            view.editing = None;
        }
        return None;
    }
    // An edit whose message went, sent or deleted, closes rather than rewriting a row that is gone.
    if view
        .editing
        .as_ref()
        .and_then(Editing::queued_id)
        .is_some_and(|message| !held.iter().any(|row| row.id == message))
    {
        view.editing = None;
    }
    let editing = view.editing.as_ref().and_then(Editing::queued_id);
    let mut list = v_flex()
        .id("chat-queue")
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            div()
                .id("chat-queue-label")
                .ui_observe_as(Facts::label("Queued", "Queued"))
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child("Queued"),
        );
    for row in &held {
        list = list.child(if editing == Some(row.id) {
            view.draw_queued_editor(cx)
        } else {
            line(row, cx)
        });
    }
    Some(list.into_any_element())
}

fn line(row: &QueuedMessage, cx: &mut Context<ChatView>) -> AnyElement {
    let summary = if row.text.trim().is_empty() {
        row.attachments
            .iter()
            .map(kg_domain::Attachment::name)
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        super::kind::one_line(&row.text)
    };
    let text: SharedString = summary.into();
    let full: SharedString = if row.attachments.is_empty() {
        row.text.clone().into()
    } else {
        format!(
            "{text} · {} {}",
            row.attachments.len(),
            if row.attachments.len() == 1 {
                "file"
            } else {
                "files"
            }
        )
        .into()
    };
    let message = row.id;
    h_flex()
        .id(named(&format!("chat-queue-{message}")))
        .ui_observe_as(Facts::label("Queued message", text.clone()))
        .h(px(row_height(cx)))
        .overflow_hidden()
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .rounded(cx.theme().radius)
        .bg(cx.theme().secondary)
        .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
        .child(
            Icon::new(IconName::CornerDownRight)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .type_caption(cx)
                .child(text),
        )
        .child(action(
            &format!("chat-queue-steer-{message}"),
            "Steer now",
            IconName::CornerDownRight,
            STEER,
            cx.listener(move |this, _, window, cx| this.steer_queued(message, window, cx)),
        ))
        .child(action(
            &format!("chat-queue-edit-{message}"),
            "Edit",
            IconName::Pencil,
            "Edit this message",
            cx.listener(move |this, _, window, cx| this.start_queued(message, window, cx)),
        ))
        .child(action(
            &format!("chat-queue-delete-{message}"),
            "Delete",
            IconName::Trash,
            "Delete this message, so it is never sent",
            cx.listener(move |this, _, window, cx| this.delete_queued(message, window, cx)),
        ))
        .into_any_element()
}

fn action(
    id: &str,
    label: &'static str,
    icon: IconName,
    tip: &'static str,
    click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    control(
        named(id),
        Facts::button(label),
        IconButton::new(format!("{id}-button"), icon, label)
            .tooltip(tip)
            .on_click(click),
    )
    .into_any_element()
}

fn named(id: &str) -> ElementId {
    ElementId::Name(id.to_owned().into())
}

impl ChatView {
    // The draft leaves the box and becomes the first waiting message: the reply is cancelled, and
    // this is what the agent gets next.
    pub(super) fn steer_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.handoff.is_some() {
            self.submit_handoff(window, cx);
            return;
        }
        let text = self.prompt.read(cx).value().trim().to_owned();
        let mut attachments = self.attachments();
        attachments.extend(self.mention_attachments(cx));
        if text.is_empty() && attachments.is_empty() {
            self.notice = Some(ComposerNote::hint("Type a prompt or add a file."));
            cx.notify();
            return;
        }
        self.run(
            Op::Thread(ThreadOp::Steer {
                id: self.thread.clone(),
                text: Some(text),
                message: None,
                attachments,
            }),
            window,
            cx,
            |this, result, window, cx| match result {
                Ok(_) => {
                    this.notice = None;
                    this.prompt
                        .update(cx, |prompt, cx| prompt.set_value("", window, cx));
                    this.clear_attachments(cx);
                    this.thread_refs.clear();
                    super::draft::keep_all(
                        &this.thread,
                        String::new(),
                        Vec::new(),
                        Vec::new(),
                        None,
                        cx,
                    );
                }
                Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
            },
        );
    }

    fn steer_queued(&mut self, message: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.run(
            Op::Thread(ThreadOp::Steer {
                id: self.thread.clone(),
                text: None,
                message: Some(message),
                attachments: Vec::new(),
            }),
            window,
            cx,
            |this, result, _, _| match result {
                Ok(_) => this.notice = None,
                Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
            },
        );
    }

    fn delete_queued(&mut self, message: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.run(
            Op::Thread(ThreadOp::Unqueue {
                id: self.thread.clone(),
                message,
            }),
            window,
            cx,
            |this, result, _, _| match result {
                Ok(_) => this.notice = None,
                Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
            },
        );
    }
}
