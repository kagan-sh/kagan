use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, ElementId, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};
use kg_core::Workspace;
use kg_domain::{Op, QueuedMessage, ThreadOp};

use super::{ChatView, Editing};
use crate::design::note::ComposerNote;
use crate::design::{Button, IconButton, SpaceStep, space};
use crate::kagan::controls::control;
use crate::theme::{TypeScale as _, row_height};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const STEER: &str = "Steer now: cancel the reply and send this next";

pub(super) fn rows(view: &mut ChatView, cx: &mut Context<ChatView>) -> Option<AnyElement> {
    let held: Vec<QueuedMessage> = Workspace::global(cx).read(cx).queued(&view.thread).to_vec();
    // An archived thread takes no send, so a row over its box would offer nothing that works.
    if held.is_empty() || view.archived(cx) {
        view.editing = None;
        return None;
    }
    // An edit whose message went, sent or deleted, closes rather than rewriting a row that is gone.
    if view
        .editing
        .as_ref()
        .is_some_and(|editing| !held.iter().any(|row| row.id == editing.message))
    {
        view.editing = None;
    }
    let editing = view.editing.as_ref().map(|editing| editing.message);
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
            editor(view, cx)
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
            cx.listener(move |this, _, window, cx| this.start_edit(message, window, cx)),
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

fn editor(view: &mut ChatView, cx: &mut Context<ChatView>) -> AnyElement {
    let Some(editing) = view.editing.as_ref() else {
        return div().into_any_element();
    };
    v_flex()
        .id("chat-queue-edit")
        .ui_container()
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .p(px(space(SpaceStep::Sm, cx)))
        .border_1()
        .border_color(cx.theme().border)
        .rounded(cx.theme().radius)
        .bg(cx.theme().secondary)
        .child(
            Textarea::new(&editing.text)
                .bordered(false)
                .appearance(false)
                .text_size(px(crate::theme::type_caption(cx)))
                .small(),
        )
        .child(
            h_flex()
                .justify_end()
                .gap(px(space(SpaceStep::Sm, cx)))
                .child(
                    Button::quiet("chat-queue-cancel", "Cancel")
                        .tooltip("Keep this message as it was")
                        .on_click(cx.listener(|this, _, _, cx| this.stop_editing(cx))),
                )
                .child(
                    Button::secondary("chat-queue-save", "Save")
                        .tooltip("Send this text when the reply ends")
                        .on_click(cx.listener(|this, _, window, cx| this.save_edit(window, cx))),
                ),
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

    fn start_edit(&mut self, message: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = Workspace::global(cx)
            .read(cx)
            .queued(&self.thread)
            .iter()
            .find(|row| row.id == message)
            .cloned()
        else {
            return;
        };
        let text = cx.new(|cx| {
            let mut text = TextareaState::new(window, cx).auto_grow(1, 6);
            text.insert(row.text, window, cx);
            text
        });
        let focus = text.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        let watch = cx.subscribe_in(&text, window, |this, _, event, window, cx| {
            // The first keystroke clears the note the editor earned, as it does in the prompt.
            if matches!(event, InputEvent::Change) {
                this.notice = None;
                cx.notify();
            }
            if let InputEvent::PressEnter {
                shift: false,
                secondary: false,
            } = event
            {
                this.save_edit(window, cx);
            }
        });
        self.editing = Some(Editing {
            message,
            text,
            _watch: watch,
        });
        cx.notify();
    }

    pub(super) fn stop_editing(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        cx.notify();
    }

    pub(super) fn save_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.as_ref() else {
            return;
        };
        let message = editing.message;
        let text = editing.text.read(cx).value().trim().to_owned();
        let holds_files = Workspace::global(cx)
            .read(cx)
            .queued(&self.thread)
            .iter()
            .find(|row| row.id == message)
            .is_some_and(|row| !row.attachments.is_empty());
        if text.is_empty() && !holds_files {
            self.notice = Some(ComposerNote::hint("A message needs text or a file."));
            cx.notify();
            return;
        }
        self.run(
            Op::Thread(ThreadOp::EditQueued {
                id: self.thread.clone(),
                message,
                text,
            }),
            window,
            cx,
            |this, result, _, cx| match result {
                Ok(_) => {
                    this.notice = None;
                    this.editing = None;
                    cx.notify();
                }
                Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
            },
        );
    }
}
