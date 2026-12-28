use crate::design::note::ComposerNote;
use crate::design::{SpaceStep, space};
use crate::kagan::chat::part::model::RowKind;
use crate::kagan::chat::view::{ChatView, EditTarget};
use crate::kagan::controls::confirm_footer;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, Window, div, px,
};
use kg_domain::{Op, Role, ThreadOp};
use kg_kit::component::{ActiveTheme as _, WindowExt as _, v_flex};

impl ChatView {
    pub(super) fn open_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing_loading() {
            return;
        }
        let Some(seq) = self.editing_sent_seq() else {
            return;
        };
        let (text, holds_files) = match self.editing.as_ref() {
            Some(editing) => {
                let text = editing.text.read(cx).value().trim().to_owned();
                let holds_files = matches!(&editing.target, EditTarget::Sent { staged, .. } if !staged.is_empty());
                (text, holds_files)
            }
            None => return,
        };
        if text.is_empty() && !holds_files {
            self.notice = Some(ComposerNote::hint("A message needs text or a file."));
            cx.notify();
            return;
        }
        let turns = self.turn_starts.iter().filter(|at| **at >= seq).count();
        let agent_replies = self
            .transcript
            .rows
            .iter()
            .filter(|row| {
                row.id > seq
                    && matches!(&row.kind, RowKind::Message { role, .. } if *role == Role::Agent)
            })
            .count();
        let replies = if turns > 0 { turns } else { agent_replies };
        let has_work = self.transcript.rows.iter().any(|row| {
            row.id > seq
                && matches!(
                    &row.kind,
                    RowKind::Turn(_) | RowKind::Work(_) | RowKind::Bundle(_)
                )
        });
        let waiting = crate::HostClient::global(cx).queued(&self.thread, cx).len();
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
        window.open_alert_dialog(cx, move |dialog, _, cx| {
            let ok = weak.clone();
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
                    _ = ok.update(cx, |this, cx| {
                        crate::kagan::person::with_person_action(|action| {
                            this.confirm_sent(action, window, cx);
                        });
                    });
                    true
                })
                .on_cancel(move |_, window, cx| {
                    _ = cancel.update(cx, |this, cx| this.refocus_editor(window, cx));
                    true
                })
        });
        drop(focus);
    }

    fn confirm_sent(
        &mut self,
        action: &crate::kagan::PersonAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(seq) = self.editing_sent_seq() else {
            return;
        };
        let Some(editing) = self.editing.as_ref() else {
            return;
        };
        let text = editing.text.read(cx).value().trim().to_owned();
        let holds_files =
            matches!(&editing.target, EditTarget::Sent { staged, .. } if !staged.is_empty());
        if text.is_empty() && !holds_files {
            self.notice = Some(ComposerNote::hint("A message needs text or a file."));
            cx.notify();
            return;
        }
        if self.sending.is_some() {
            return;
        }
        let sent = crate::kagan::dispatch::send_person_only(
            Op::Thread(ThreadOp::EditSent {
                id: self.thread.clone(),
                seq,
                text,
            }),
            action,
            cx,
        );
        self.await_run(
            Some(sent),
            window,
            cx,
            Box::new(|this, result, _, cx| match result {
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
            }),
        );
    }
}

struct ConfirmPrompt {
    replies: Option<String>,
    files: bool,
    waiting: usize,
}

impl gpui::Render for ConfirmPrompt {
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
