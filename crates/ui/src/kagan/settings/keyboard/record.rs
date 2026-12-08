use gpui_kit::{Context, Keystroke, Subscription, Window};
use kg_core::Workspace;
use kg_domain::{FIXED_KEYS, KeymapAction, KeymapOp, Op, OpError};

use super::super::Kagan;
use super::Save;
use super::caps::{parse, taken};
use super::label;
use super::labels;
use crate::kagan::controls::keys_text;

// The recorded key is already spelled for this machine, and so is the default.
fn is_default(action: &str, key: &str) -> bool {
    let Ok(KeymapAction::BuiltIn(shortcut)) = KeymapAction::parse(action) else {
        return false;
    };
    let default =
        kg_domain::default_chord(shortcut.name, kg_domain::KeyPlatform::host()).unwrap_or_default();
    !default.is_empty() && parse(key) == parse(&default)
}

#[derive(Default)]
pub(in crate::kagan) struct Recorder {
    pub(super) recording: Option<(String, Subscription)>,
    /// The first key of a chord the person is recording; the next key or a one-second wait ends it.
    pub(super) first: Option<String>,
    pub(super) epoch: u64,
    pub(super) fault: Option<(String, String)>,
    /// A key a refused save wanted, the command that holds it, and the key itself, kept so the
    /// row can offer to take it anyway.
    pub(super) replace: Option<(String, String, String)>,
    /// The command a take freed, with the key it lost, so the row says what happened.
    pub(super) freed: Option<(String, String)>,
}

impl Recorder {
    /// The epoch only grows, so a timer left by an earlier recording cannot end a new one early.
    fn anew(&self, recording: Option<(String, Subscription)>) -> Self {
        Self {
            recording,
            epoch: self.epoch,
            ..Self::default()
        }
    }
}

impl Kagan {
    // Escape stops without saving. Only this window's keys count: About has its own.
    pub(super) fn begin_shortcut(
        &mut self,
        action: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kagan = cx.entity().downgrade();
        let here = window.window_handle();
        let intercept = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != here
                || matches!(
                    event.keystroke.key.as_str(),
                    "shift" | "control" | "alt" | "platform" | "function"
                )
            {
                return;
            }
            let key = event.keystroke.clone();
            if kagan
                .update(cx, |this, cx| this.record_key(&key, cx))
                .unwrap_or(false)
            {
                cx.stop_propagation();
            }
        });
        self.settings.keyboard = self.settings.keyboard.anew(Some((action, intercept)));
        cx.notify();
    }

    // A key pressed after Settings closed some other way still reaches the window. The first key
    // waits a second for a second one, so a two-key chord can be recorded.
    fn record_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some((action, _)) = self.settings.keyboard.recording.as_ref() else {
            return false;
        };
        let action = action.clone();
        cx.notify();
        if !self.in_settings() {
            return false;
        }
        let text = key.unparse(kg_core::host_os());
        if text == "escape" {
            self.recording_off();
            cx.notify();
            return true;
        }
        let Some(first) = self.settings.keyboard.first.take() else {
            self.settings.keyboard.first = Some(text);
            self.settings.keyboard.epoch = self.settings.keyboard.epoch.wrapping_add(1);
            let epoch = self.settings.keyboard.epoch;
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(1))
                    .await;
                _ = this.update(cx, |this, cx| {
                    if this.settings.keyboard.epoch == epoch
                        && this.settings.keyboard.first.is_some()
                    {
                        this.finish_recording(cx);
                    }
                });
            })
            .detach();
            cx.notify();
            return true;
        };
        self.recording_off();
        self.save_shortcut(action, Save::Key(format!("{first} {text}")), cx);
        true
    }

    fn finish_recording(&mut self, cx: &mut Context<Self>) {
        let Some((action, _)) = self.settings.keyboard.recording.take() else {
            return;
        };
        let first = self.settings.keyboard.first.take().unwrap_or_default();
        if !first.is_empty() {
            self.save_shortcut(action, Save::Key(first), cx);
        }
        cx.notify();
    }

    fn recording_off(&mut self) {
        self.settings.keyboard.recording = None;
        self.settings.keyboard.first = None;
    }

    pub(super) fn reset_shortcut(&mut self, action: String, cx: &mut Context<Self>) {
        self.settings.keyboard.fault = None;
        self.settings.keyboard.replace = None;
        self.settings.keyboard.freed = None;
        let task = Workspace::dispatch(
            Op::Keymap(KeymapOp::Set {
                action,
                key: String::new(),
                reset: true,
                replace: false,
            }),
            cx,
        );
        cx.spawn(async move |this, cx| {
            _ = task.await;
            _ = this.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    // Cancel leaves the old key as it was: the refused save never wrote anything.
    pub(super) fn dismiss_conflict(&mut self, cx: &mut Context<Self>) {
        self.settings.keyboard.fault = None;
        self.settings.keyboard.replace = None;
        cx.notify();
    }

    pub(super) fn save_shortcut(&mut self, action: String, save: Save, cx: &mut Context<Self>) {
        let op = match &save {
            // A key that is the shortcut's own default saves nothing: the default comes back when
            // the file holds no binding, so the row never reads as changed for a no-op.
            Save::Key(key) if is_default(&action, key) => KeymapOp::Set {
                action: action.clone(),
                key: String::new(),
                reset: true,
                replace: false,
            },
            Save::Key(key) => KeymapOp::Set {
                action: action.clone(),
                key: key.clone(),
                reset: false,
                replace: false,
            },
            Save::Take { key, .. } => KeymapOp::Set {
                action: action.clone(),
                key: key.clone(),
                reset: false,
                replace: true,
            },
            Save::Remove => KeymapOp::Remove {
                action: action.clone(),
            },
        };
        let asked = match &save {
            Save::Key(key) | Save::Take { key, .. } => Some(key.clone()),
            Save::Remove => None,
        };
        self.settings.keyboard.fault = None;
        self.settings.keyboard.replace = None;
        self.settings.keyboard.freed = None;
        let saved = Workspace::dispatch(Op::Keymap(op), cx);
        cx.spawn(async move |this, cx| {
            let result = saved.await;
            this.update(cx, |this, cx| {
                let message = match result {
                    Ok(_) => {
                        if let Save::Take { owner, .. } = &save {
                            let freed = label(&labels(cx), owner);
                            this.settings.keyboard.freed = Some((action.clone(), freed));
                        }
                        cx.notify();
                        return;
                    }
                    Err(OpError::Conflict(owner)) => {
                        let chord = asked.as_deref().unwrap_or_default();
                        if FIXED_KEYS.iter().any(|key| key.name == owner) {
                            format!(
                                "{} belongs to {owner}, a fixed system key.",
                                keys_text(&parse(chord))
                            )
                        } else if matches!(
                            KeymapAction::parse(&owner),
                            Ok(KeymapAction::Plugin { .. })
                        ) {
                            format!(
                                "{} is a plugin command. Change or remove its key on its row first.",
                                label(&labels(cx), &owner)
                            )
                        } else {
                            this.settings.keyboard.replace =
                                Some((action.clone(), chord.to_owned(), owner.clone()));
                            taken(chord, &label(&labels(cx), &owner))
                        }
                    }
                    Err(error) => error.to_string(),
                };
                this.settings.keyboard.fault = Some((action.clone(), message));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(in crate::kagan) fn stop_recording(&mut self) {
        self.settings.keyboard = self.settings.keyboard.anew(None);
    }
}
