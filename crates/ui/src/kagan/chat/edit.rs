use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Styled as _, Subscription, WeakEntity, Window,
    div, px,
};
use kg_core::Workspace;
use kg_domain::{Attachment, EventKind, Link, Op, OpResult, Role, ThreadOp};

use super::ChatView;
use crate::design::note::ComposerNote;
use crate::design::{Button, SpaceStep, space};
use crate::kagan::controls::confirm_footer;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) enum EditTarget {
    Queued(u64),
    Sent {
        seq: u64,
        attachments: Vec<Attachment>,
    },
}

pub(super) struct Editing {
    pub(super) target: EditTarget,
    pub(super) text: Entity<TextareaState>,
    pub(super) _watch: Subscription,
}

impl Editing {
    pub(super) fn queued_id(&self) -> Option<u64> {
        match self.target {
            EditTarget::Queued(message) => Some(message),
            EditTarget::Sent { .. } => None,
        }
    }

    pub(super) fn sent_seq(&self) -> Option<u64> {
        match self.target {
            EditTarget::Sent { seq, .. } => Some(seq),
            EditTarget::Queued(_) => None,
        }
    }
}

struct Card {
    id: &'static str,
    text_id: &'static str,
    header: Option<&'static str>,
    caption: Option<&'static str>,
    files: Option<AnyElement>,
    cancel: AnyElement,
    confirm: AnyElement,
}

fn card(text: &Entity<TextareaState>, card: Card, cx: &mut App) -> AnyElement {
    let value: SharedString = text.read(cx).value().clone();
    let focus = text.read(cx).focus_handle(cx);
    v_flex()
        .id(card.id)
        .ui_container()
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .p(px(space(SpaceStep::Sm, cx)))
        .border_1()
        .border_color(cx.theme().border)
        .rounded(cx.theme().radius)
        .bg(cx.theme().secondary)
        .when_some(card.header, |column, header| {
            column.child(
                div()
                    .id(format!("{id}-header", id = card.id))
                    .ui_observe_as(Facts::label(header, header))
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(header),
            )
        })
        .when_some(card.caption, |column, caption| {
            column.child(
                div()
                    .id(format!("{id}-caption", id = card.id))
                    .ui_observe_as(Facts::label(caption, caption))
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(caption),
            )
        })
        .child(
            div()
                .id(card.text_id)
                .ui_observe_as(Facts {
                    role: gpui_kit::Role::TextInput,
                    name: "Edit message".into(),
                    value: Some(value),
                    disabled: false,
                    selected: None,
                    focus: Some(focus),
                    hint: None,
                })
                .child(
                    Textarea::new(text)
                        .bordered(false)
                        .appearance(false)
                        .text_size(px(crate::theme::type_caption(cx)))
                        .small(),
                ),
        )
        .children(card.files)
        .child(
            h_flex()
                .justify_end()
                .gap(px(space(SpaceStep::Sm, cx)))
                .child(card.cancel)
                .child(card.confirm),
        )
        .into_any_element()
}

impl ChatView {
    pub(super) fn editing_sent_seq(&self) -> Option<u64> {
        self.editing.as_ref().and_then(Editing::sent_seq)
    }

    fn editing_loading(&self) -> bool {
        self.sending.is_some()
    }

    fn row_index(&self, seq: u64) -> Option<usize> {
        self.transcript.rows.iter().position(|row| row.id == seq)
    }

    fn remeasure_row(&mut self, seq: u64, cx: &mut Context<Self>) {
        if let Some(index) = self.row_index(seq) {
            self.row_changed(index, cx);
        }
    }

    pub(super) fn draw_queued_editor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(editing) = self.editing.as_ref() else {
            return div().into_any_element();
        };
        if editing.queued_id().is_none() {
            return div().into_any_element();
        }
        let text = editing.text.clone();
        let loading = self.editing_loading();
        let cancel = Button::quiet("chat-queue-cancel", "Cancel")
            .tooltip("Keep this message as it was")
            .on_click(cx.listener(|this, _, _, cx| this.stop_editing(cx)))
            .into_any_element();
        let confirm = if loading {
            Button::secondary("chat-queue-save", "Save")
                .loading()
                .into_any_element()
        } else {
            Button::secondary("chat-queue-save", "Save")
                .tooltip("Send this text when the reply ends")
                .on_click(cx.listener(|this, _, window, cx| this.save_queued(window, cx)))
                .into_any_element()
        };
        card(
            &text,
            Card {
                id: "chat-queue-edit",
                text_id: "chat-queue-edit-text",
                header: None,
                caption: None,
                files: None,
                cancel,
                confirm,
            },
            cx,
        )
    }

    pub(super) fn draw_sent_editor(
        weak: &WeakEntity<Self>,
        seq: u64,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some((text, attachments, kagan)) = weak
            .read_with(cx, |this, _| {
                this.editing.as_ref().and_then(|editing| {
                    (editing.sent_seq() == Some(seq)).then(|| {
                        (
                            editing.text.clone(),
                            match &editing.target {
                                EditTarget::Sent { attachments, .. } => attachments.clone(),
                                EditTarget::Queued(_) => Vec::new(),
                            },
                            this.kagan.clone(),
                        )
                    })
                })
            })
            .ok()
            .flatten()
        else {
            return div().into_any_element();
        };
        let loading = weak
            .read_with(cx, |this, _| this.editing_loading())
            .unwrap_or(false);
        let words = text.read(cx).value().to_string();
        let files = super::message::file_chips(seq, &words, &attachments, &kagan, window, cx);
        let cancel_weak = weak.clone();
        let cancel = if loading {
            Button::quiet("chat-edit-cancel", "Cancel")
                .disabled("Editing…")
                .into_any_element()
        } else {
            Button::quiet("chat-edit-cancel", "Cancel")
                .tooltip("Keep this message as it was")
                .on_click(move |_, window, cx| {
                    _ = cancel_weak.update(cx, |this, cx| {
                        this.stop_and_focus(seq, window, cx);
                    });
                })
                .into_any_element()
        };
        let rerun_weak = weak.clone();
        let confirm = if loading {
            Button::secondary("chat-edit-rerun", "Edit and rerun…")
                .loading()
                .into_any_element()
        } else {
            Button::secondary("chat-edit-rerun", "Edit and rerun…")
                .tooltip("Rerun this message with the new text")
                .on_click(move |_, window, cx| {
                    _ = rerun_weak.update(cx, |this, cx| this.open_confirm(window, cx));
                })
                .into_any_element()
        };
        let escape_weak = weak.clone();
        div()
            .child(card(
                &text,
                Card {
                    id: "chat-edit",
                    text_id: "chat-edit-text",
                    header: Some("Editing message"),
                    caption: Some("Later replies leave this thread. Files stay as they are."),
                    files,
                    cancel,
                    confirm,
                },
                cx,
            ))
            .on_key_down(move |event: &gpui_kit::KeyDownEvent, window, cx| {
                if event.keystroke.key.as_str() == "escape" {
                    _ = escape_weak.update(cx, |this, cx| {
                        this.stop_and_focus(seq, window, cx);
                    });
                    cx.stop_propagation();
                }
            })
            .into_any_element()
    }

    pub(super) fn start_queued(
        &mut self,
        message: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
            if matches!(event, InputEvent::Change) {
                this.notice = None;
                cx.notify();
            }
            if let InputEvent::PressEnter {
                shift: false,
                secondary: false,
            } = event
            {
                this.save_queued(window, cx);
            }
        });
        self.editing = Some(Editing {
            target: EditTarget::Queued(message),
            text,
            _watch: watch,
        });
        cx.notify();
    }

    pub(super) fn start_sent_here(
        &mut self,
        seq: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self.transcript.rows.iter().find_map(|row| match &row.kind {
            super::part::RowKind::Message {
                role,
                text,
                attachments,
                ..
            } if row.id == seq && *role == kg_domain::Role::User => {
                Some((text.clone(), attachments.clone()))
            }
            _ => None,
        });
        let Some((text_value, attachments)) = found else {
            return;
        };
        self.start_sent(seq, text_value, attachments, window, cx);
    }

    fn start_sent(
        &mut self,
        seq: u64,
        text_value: String,
        attachments: Vec<Attachment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.editing_sent_seq();
        let text = cx.new(|cx| {
            let mut text = TextareaState::new(window, cx).auto_grow(1, 8);
            text.insert(text_value, window, cx);
            let end = text.value().len();
            text.set_selected_range(end..end, cx);
            text
        });
        let focus = text.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        let watch = cx.subscribe_in(&text, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.notice = None;
                if let Some(open) = this.editing_sent_seq() {
                    this.remeasure_row(open, cx);
                }
                cx.notify();
            }
            if let InputEvent::PressEnter {
                shift: false,
                secondary: false,
            } = event
            {
                this.open_confirm(window, cx);
            }
        });
        self.editing = Some(Editing {
            target: EditTarget::Sent { seq, attachments },
            text,
            _watch: watch,
        });
        if previous != Some(seq)
            && let Some(previous) = previous
        {
            self.remeasure_row(previous, cx);
        }
        self.remeasure_row(seq, cx);
        cx.notify();
    }

    pub(super) fn stop_editing(&mut self, cx: &mut Context<Self>) {
        let previous = self.editing_sent_seq();
        self.editing = None;
        if let Some(previous) = previous {
            self.remeasure_row(previous, cx);
        }
        cx.notify();
    }

    fn stop_and_focus(&mut self, seq: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_loading() {
            return;
        }
        self.stop_editing(cx);
        cx.defer_in(window, move |this, window, cx| {
            this.focus_message(seq, window, cx);
        });
    }

    fn focus_message(&self, seq: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.message_focus.get(&seq) {
            window.focus(focus, cx);
        }
    }

    fn refocus_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editing) = self.editing.as_ref() {
            let focus = editing.text.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    pub(super) fn save_queued(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.as_ref() else {
            return;
        };
        let Some(message) = editing.queued_id() else {
            return;
        };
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

    fn open_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_loading() {
            return;
        }
        let Some(seq) = self.editing_sent_seq() else {
            return;
        };
        let (text, holds_files) = match self.editing.as_ref() {
            Some(editing) => {
                let text = editing.text.read(cx).value().trim().to_owned();
                let holds_files = matches!(&editing.target, EditTarget::Sent { attachments, .. } if !attachments.is_empty());
                (text, holds_files)
            }
            None => return,
        };
        if text.is_empty() && !holds_files {
            self.notice = Some(ComposerNote::hint("A message needs text or a file."));
            cx.notify();
            return;
        }
        let turns = self
            .events
            .iter()
            .filter(|event| event.seq >= seq && matches!(event.kind, EventKind::TurnStarted))
            .count();
        let agent_replies = self
            .transcript
            .rows
            .iter()
            .filter(|row| {
                row.id > seq
                    && matches!(&row.kind, super::part::RowKind::Message { role, .. } if *role == Role::Agent)
            })
            .count();
        let replies = if turns > 0 { turns } else { agent_replies };
        let has_work = self.transcript.rows.iter().any(|row| {
            row.id > seq
                && matches!(
                    &row.kind,
                    super::part::RowKind::Turn(_)
                        | super::part::RowKind::Work(_)
                        | super::part::RowKind::Bundle(_)
                )
        });
        let waiting = Workspace::global(cx).read(cx).queued(&self.thread).len();
        let weak = cx.weak_entity();
        let prompt = cx.new(|_| ConfirmPrompt {
            replies: (replies > 0).then(|| {
                if replies == 1 {
                    "1 reply after it leaves this thread.".to_owned()
                } else {
                    format!("{replies} replies after it leave this thread.")
                }
            }),
            files: replies > 0 || has_work,
            waiting,
        });
        let focus = cx.focus_handle().tab_stop(true);
        let confirm_focus = focus.clone();
        let cancel_weak = weak.clone();
        let ok_weak = weak.clone();
        window.open_alert_dialog(cx, move |dialog, _, cx| {
            let ok = ok_weak.clone();
            let cancel = cancel_weak.clone();
            dialog
                .title("Edit and rerun this message?")
                .description(prompt.clone())
                .footer(confirm_footer(
                    "edit-rerun",
                    "Edit and rerun",
                    &confirm_focus,
                    cx.theme().danger,
                    cx.theme().danger_foreground,
                    cx,
                ))
                .on_ok(move |_, window, cx| {
                    _ = ok.update(cx, |this, cx| this.confirm_sent(window, cx));
                    true
                })
                .on_cancel(move |_, window, cx| {
                    _ = cancel.update(cx, |this, cx| this.refocus_editor(window, cx));
                    true
                })
        });
        drop(focus);
    }

    fn confirm_sent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(seq) = self.editing_sent_seq() else {
            return;
        };
        let Some(editing) = self.editing.as_ref() else {
            return;
        };
        let text = editing.text.read(cx).value().trim().to_owned();
        let holds_files = matches!(&editing.target, EditTarget::Sent { attachments, .. } if !attachments.is_empty());
        if text.is_empty() && !holds_files {
            self.notice = Some(ComposerNote::hint("A message needs text or a file."));
            cx.notify();
            return;
        }
        self.run(
            Op::Thread(ThreadOp::EditSent {
                id: self.thread.clone(),
                seq,
                text,
            }),
            window,
            cx,
            |this, result, _, cx| match result {
                Ok(_) => {
                    let finished = this.editing_sent_seq();
                    this.notice = None;
                    this.editing = None;
                    if let Some(finished) = finished {
                        this.remeasure_row(finished, cx);
                    }
                    cx.notify();
                }
                Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
            },
        );
    }

    pub(super) fn continue_from(
        &mut self,
        reply: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.thread.clone();
        self.run(
            Op::Thread(ThreadOp::Continue {
                id,
                after: Some(reply),
                title: None,
            }),
            window,
            cx,
            |this, result, window, cx| match result {
                Ok(OpResult::Thread(record)) => {
                    this.notice = None;
                    let id = record.id.clone();
                    if let Some(kagan) = this.kagan.upgrade() {
                        kagan.update(cx, |kagan, cx| kagan.select(id, window, cx));
                    }
                }
                Ok(_) => {}
                Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
            },
        );
    }

    fn has_fork_point(&self, seq: u64, cx: &App) -> bool {
        let Some(thread) = Workspace::global(cx).read(cx).thread(&self.thread) else {
            return false;
        };
        match thread.read(cx).forks() {
            kg_domain::Forks::Session { before } => before.contains(&seq),
            kg_domain::Forks::None => false,
        }
    }

    fn is_acp_thread(&self, cx: &App) -> bool {
        Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .is_some_and(|thread| thread.read(cx).record().link == Link::Acp)
    }

    fn is_fork_session(&self, cx: &App) -> bool {
        Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .is_some_and(|thread| {
                matches!(thread.read(cx).forks(), kg_domain::Forks::Session { .. })
            })
    }

    fn thread_busy(&self, cx: &App) -> bool {
        Workspace::global(cx)
            .read(cx)
            .thread(&self.thread)
            .is_some_and(|thread| thread.read(cx).busy())
    }

    fn queue_empty(&self, cx: &App) -> bool {
        Workspace::global(cx)
            .read(cx)
            .queued(&self.thread)
            .is_empty()
    }

    pub(super) fn can_edit(&self, seq: u64, role: kg_domain::Role, cx: &App) -> bool {
        if role != kg_domain::Role::User || self.archived(cx) || !self.is_acp_thread(cx) {
            return false;
        }
        self.transcript
            .messages
            .iter()
            .any(|message| message.key == seq && message.role == kg_domain::Role::User)
    }

    pub(super) fn continue_after(&self, seq: u64, cx: &App) -> Option<u64> {
        if self.archived(cx) || !self.is_acp_thread(cx) {
            return None;
        }
        let next = self
            .transcript
            .messages
            .iter()
            .filter(|message| message.key > seq && message.role == kg_domain::Role::User)
            .map(|message| message.key)
            .min()?;
        if !self.has_fork_point(next, cx) && self.is_fork_session(cx) {
            return None;
        }
        Some(next)
    }

    pub(super) fn can_continue_here(&self, seq: u64, cx: &App) -> bool {
        if self.archived(cx) || !self.is_acp_thread(cx) {
            return false;
        }
        if self.continue_after(seq, cx).is_some() {
            return true;
        }
        let tail = !self
            .transcript
            .messages
            .iter()
            .any(|message| message.key > seq && message.role == kg_domain::Role::User);
        tail && !self.thread_busy(cx) && self.queue_empty(cx)
    }

    fn focused_message(&self, candidates: &[u64], window: &Window) -> Option<u64> {
        candidates.iter().copied().find(|seq| {
            self.message_focus
                .get(seq)
                .is_some_and(|focus| focus.is_focused(window))
        })
    }

    pub(super) fn edit_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let candidates: Vec<u64> = self
            .transcript
            .messages
            .iter()
            .filter(|message| {
                message.role == kg_domain::Role::User
                    && self.can_edit(message.key, message.role, cx)
            })
            .map(|message| message.key)
            .collect();
        let Some(target) = self
            .focused_message(&candidates, window)
            .or(candidates.into_iter().max())
        else {
            self.notice = Some(ComposerNote::hint(
                "This agent cannot fork this conversation.",
            ));
            cx.notify();
            return;
        };
        self.start_sent_here(target, window, cx);
    }

    pub(super) fn continue_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let candidates: Vec<u64> = self
            .transcript
            .messages
            .iter()
            .filter(|message| {
                message.role == kg_domain::Role::Agent && self.can_continue_here(message.key, cx)
            })
            .map(|message| message.key)
            .collect();
        let Some(target) = self
            .focused_message(&candidates, window)
            .or(candidates.into_iter().max())
        else {
            self.notice = Some(ComposerNote::hint("Nothing to continue yet."));
            cx.notify();
            return;
        };
        self.continue_from(target, window, cx);
    }
}

struct ConfirmPrompt {
    replies: Option<String>,
    files: bool,
    waiting: usize,
}

impl gpui_kit::Render for ConfirmPrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let waiting = (self.waiting > 0).then(|| {
            if self.waiting == 1 {
                "1 waiting message sends after it.".to_owned()
            } else {
                format!("{} waiting messages send after it.", self.waiting)
            }
        });
        v_flex()
            .id("edit-rerun-prompt")
            .gap(px(space(SpaceStep::Xs, cx)))
            .when_some(self.replies.clone(), |column, line| {
                column.child(
                    div()
                        .id("edit-rerun-replies")
                        .ui_observe_as(Facts::label(line.clone(), line.clone()))
                        .child(line),
                )
            })
            .when(self.files, |column| {
                column.child(
                    div()
                        .id("edit-rerun-files")
                        .ui_observe_as(Facts::label(
                            "Files the agent changed stay in the folder.",
                            "Files the agent changed stay in the folder.",
                        ))
                        .child("Files the agent changed stay in the folder."),
                )
            })
            .when_some(waiting, |column, line| {
                column.child(
                    div()
                        .id("edit-rerun-waiting")
                        .ui_observe_as(Facts::label(line.clone(), line.clone()))
                        .child(line),
                )
            })
            .into_any_element()
    }
}
