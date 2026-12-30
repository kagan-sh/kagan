use crate::kagan::toast::state::Toast;
use gpui::{Context, Focusable as _, Window};
use kg_domain::{Attachment, Op, ThreadOp};
use kg_kit::component::input::InputEvent;

use super::draft;
use crate::design::note::ComposerNote;
use crate::kagan::Kagan;
use crate::kagan::chat::composer::history;
use crate::kagan::chat::view::{ActivePopover, ChatView, ComposerMenu};

type Done = Box<
    dyn for<'a> FnOnce(
        &mut ChatView,
        Result<kg_domain::OpResult, kg_domain::OpError>,
        &mut Window,
        &mut Context<'a, ChatView>,
    ),
>;

impl ChatView {
    pub(super) fn picker(&self) -> Option<&crate::kagan::chat::picker::state::Picker> {
        match &self.popover {
            Some(ActivePopover::Picker(p)) => Some(p),
            _ => None,
        }
    }

    pub(super) fn picker_mut(&mut self) -> Option<&mut crate::kagan::chat::picker::state::Picker> {
        match &mut self.popover {
            Some(ActivePopover::Picker(p)) => Some(p),
            _ => None,
        }
    }

    // One panel at a time: a small card takes the place of the model card or a list over the box.
    pub(super) fn open_composer_menu(&mut self, menu: ComposerMenu, cx: &mut Context<Self>) {
        self.popover = Some(ActivePopover::Composer(menu));
        cx.notify();
    }

    pub(super) fn close_composer_menu(&mut self, cx: &mut Context<Self>) {
        if matches!(self.popover, Some(ActivePopover::Composer(_))) {
            self.popover = None;
            cx.notify();
        }
    }

    pub(in crate::kagan) fn close_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old) = self.popover.take() else {
            return;
        };
        if matches!(old, ActivePopover::Option(_) | ActivePopover::Project(_)) {
            window.focus(&self.prompt.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    // The box goes with this view when the center shows another thread, so every change is kept
    // with its thread. A keystroke touches the text alone: the files already kept for that thread
    // stay where they are, so typing never copies their bytes.
    pub(super) fn prompt_event(
        &mut self,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change) {
            // The first keystroke clears the note the person just earned: it was about the box
            // as it stood before they typed.
            self.notice = None;
            let text = self.prompt.read(cx).value().to_string();
            let entries = history::entries(&self.transcript.rows);
            if self.history.changed(&text, &entries) {
                cx.notify();
            }
            draft::text(&self.thread, text, cx);
            self.track_picker(cx);
        }
        match event {
            InputEvent::PressEnter {
                shift: false,
                secondary: false,
            } => self.submit(
                || crate::kagan::PersonAction::from_input_event(event),
                window,
                cx,
            ),
            // The secondary Enter sends now: it cancels the reply and holds this text first.
            InputEvent::PressEnter {
                shift: false,
                secondary: true,
            } => self.steer_draft(
                || crate::kagan::PersonAction::from_input_event(event),
                window,
                cx,
            ),
            _ => {}
        }
        self.sync_placeholder(window, cx);
    }

    pub(super) fn run(
        &mut self,
        op: Op,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(
            &mut Self,
            Result<kg_domain::OpResult, kg_domain::OpError>,
            &mut Window,
            &mut Context<Self>,
        ) + 'static,
    ) {
        let sent = self
            .sending
            .is_none()
            .then(|| crate::kagan::dispatch::send(op, cx));
        self.await_run(sent, window, cx, Box::new(done));
    }

    pub(super) fn await_run(
        &mut self,
        sent: Option<gpui::Task<Result<kg_domain::OpResult, kg_domain::OpError>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
        done: Done,
    ) {
        let Some(sent) = sent else {
            return;
        };
        self.sending = Some(cx.spawn_in(window, async move |this, cx| {
            let result = sent.await;
            _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                done(this, result, window, cx);
                this.sync_placeholder(window, cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn composition(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(String, Vec<Attachment>)> {
        let text = self.prompt.read(cx).value().trim().to_owned();
        let mut attachments = self.attachments();
        attachments.extend(self.mention_attachments(cx));
        if text.is_empty() && attachments.is_empty() {
            self.notice = Some(ComposerNote::hint("Type a prompt or add a file."));
            cx.notify();
            return None;
        }
        Some((text, attachments))
    }

    pub(super) fn clear_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        self.history.reset();
        self.prompt
            .update(cx, |prompt, cx| prompt.set_value("", window, cx));
        self.clear_attachments(cx);
        self.thread_refs.clear();
        draft::clear(&self.thread, cx);
        self.sync_placeholder(window, cx);
    }

    pub(super) fn history_key(
        &mut self,
        keystroke: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = keystroke.key.as_str();
        if !matches!(key, "up" | "down") {
            return false;
        }
        let (text, selection) = {
            let prompt = self.prompt.read(cx);
            if !prompt.is_editable()
                || prompt.is_composing()
                || !prompt.focus_handle(cx).is_focused(window)
            {
                return false;
            }
            (prompt.value().to_string(), prompt.selected_range())
        };
        let entries = history::entries(&self.transcript.rows);
        let modifiers = keystroke.modifiers;
        let snapshot = history::Snapshot {
            text: &text,
            selection,
            entries: &entries,
            modified: modifiers.shift || modifiers.alt || modifiers.control || modifiers.platform,
            menu_open: self.popover.is_some(),
        };
        let recalled = if key == "up" {
            self.history.up(&snapshot)
        } else {
            self.history.down(&snapshot)
        };
        let Some(recalled) = recalled else {
            return false;
        };
        let end = recalled.len();
        self.prompt.update(cx, |prompt, cx| {
            prompt.set_value(recalled.clone(), window, cx);
            prompt.set_selected_range(end..end, cx);
        });
        draft::text(&self.thread, recalled, cx);
        self.notice = None;
        self.sync_placeholder(window, cx);
        cx.notify();
        true
    }

    pub(super) fn take_submission<F: FnOnce() -> Option<crate::kagan::PersonAction>>(
        &mut self,
        action: F,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(String, Vec<Attachment>, F)> {
        if self.handoff.is_some() {
            self.submit_handoff(action, window, cx);
            return None;
        }
        let (text, attachments) = self.composition(cx)?;
        Some((text, attachments, action))
    }

    pub(super) fn submit(
        &mut self,
        action: impl FnOnce() -> Option<crate::kagan::PersonAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((text, attachments, action)) = self.take_submission(action, window, cx) else {
            return;
        };
        if !self.turn_open(cx) {
            self.flush_queued_mode(action, cx);
        }
        let op = Op::Thread(ThreadOp::Input {
            id: self.thread.clone(),
            terminal: None,
            text,
            attachments,
        });
        self.run(op, window, cx, |this, result, window, cx| match result {
            Ok(_) => this.clear_composer(window, cx),
            Err(error) => this.notice = Some(ComposerNote::failed(format!("{error}"))),
        });
    }

    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let op = Op::Thread(ThreadOp::Cancel {
            id: self.thread.clone(),
        });
        self.run(op, window, cx, |this, result, _window, _cx| {
            if let Err(error) = result {
                this.notice = Some(ComposerNote::failed(format!("{error}")));
            }
        });
    }

    // Start again sends its own thread, so an embed starts its thread and not the one on screen.
    pub(super) fn start_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let op = Op::Thread(ThreadOp::StartAgain {
            id: self.thread.clone(),
        });
        self.run(op, window, cx, |this, result, _window, _cx| {
            if let Err(error) = result {
                this.notice = Some(ComposerNote::failed(format!(
                    "Could not start the thread again: {error}"
                )));
            }
        });
    }

    // Escape cancels this chat's reply; with none to cancel it goes on, so a page behind it closes.
    pub(super) fn cancel_turn(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_some() {
            self.close_search(window, cx);
            return;
        }
        if self.pending_mode_switch.is_some() {
            self.cancel_pending_mode(window, cx);
            return;
        }
        if !self.answering(cx) {
            cx.propagate();
            return;
        }
        self.cancel(window, cx);
    }
}

pub(in crate::kagan) fn said_copied(kagan: &mut Kagan, cx: &mut Context<Kagan>) {
    // A copy never covers an Undo waiting where the toast would sit.
    if !kagan.toasts.holds_undo() {
        kagan.show_toast(Toast::said("Copied".to_owned()), cx);
    }
}
