use std::time::Duration;

use super::Kagan;
use super::controls;
use super::screen::Center;
use crate::theme::{
    SpaceStep, TypeScale as _, control_height, space, type_body, type_small, type_title,
};

use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ClickEvent, Context, ElementId, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div, ease_in_out, px,
};
use kg_domain::ThreadId;
use kg_plugins::RunCommand;

pub(super) const CONTEXT: &str = "Toast";
const MAX: usize = 3;
const WIDTH: f32 = 380.;
const PLAIN: Duration = Duration::from_secs(5);
const UNDO: Duration = Duration::from_secs(10);
const ACTION: Duration = Duration::from_secs(8);
const SETTLE: Duration = Duration::from_millis(140);

#[derive(Clone)]
pub(super) struct Toast {
    pub(super) message: SharedString,
    pub(super) action: Option<ToastCommand>,
    pub(super) undo: Vec<ThreadId>,
}

impl Toast {
    pub(super) fn said(message: String) -> Self {
        Self {
            message: message.into(),
            action: None,
            undo: Vec::new(),
        }
    }
}

#[derive(Clone)]
struct ShownToast {
    toast: Toast,
    id: u64,
    timer: u64,
    timeout: Duration,
    hovered: bool,
}

#[derive(Clone)]
pub(super) struct ToastCommand {
    pub(super) plugin: kg_domain::PluginId,
    pub(super) command: String,
    pub(super) label: SharedString,
}

pub(super) struct Toasts {
    shown: Vec<ShownToast>,
    seq: u64,
    focus: FocusHandle,
    back: Option<FocusHandle>,
    focused: bool,
    visible: bool,
    watch: Vec<Subscription>,
}

impl Toasts {
    pub(super) fn new(focus: FocusHandle) -> Self {
        Self {
            shown: Vec::new(),
            seq: 0,
            focus,
            back: None,
            focused: false,
            visible: false,
            watch: Vec::new(),
        }
    }

    pub(super) fn watch(&mut self, window: &mut Window, cx: &mut Context<Kagan>) {
        let focus = self.focus.clone();
        self.watch = vec![
            cx.on_focus_in(&focus, window, |this, _, _| this.pause_toasts()),
            cx.on_focus_out(&focus, window, |this, _, _, cx| this.resume_toasts(cx)),
        ];
    }
}

impl Kagan {
    // A key with nothing to act on says why, so a person never wonders whether it was heard.
    pub(super) fn say(&mut self, message: &'static str, cx: &mut Context<Self>) {
        self.show_toast(Toast::said(message.to_owned()), cx);
    }

    pub(super) fn show_toast(&mut self, toast: Toast, cx: &mut Context<Self>) {
        let id = self.toasts.seq.wrapping_add(1);
        self.toasts.seq = id;
        let timeout = if toast.action.is_some() {
            ACTION
        } else if toast.undo.is_empty() {
            PLAIN
        } else {
            UNDO
        };
        self.toasts.shown.insert(
            0,
            ShownToast {
                toast,
                id,
                timer: 0,
                timeout,
                hovered: false,
            },
        );
        self.toasts.shown.truncate(MAX);
        self.arm_toast(id, cx);
        cx.notify();
    }

    // A timer belongs to one toast and one arming of it: a pause bumps the number, so the task that
    // was waiting finds the toast changed and leaves it alone.
    fn arm_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.toasts.visible || self.toasts.focused {
            return;
        }
        let Some(index) = self.toasts.shown.iter().position(|toast| toast.id == id) else {
            return;
        };
        if self.toasts.shown[index].hovered {
            return;
        }
        let shown = &mut self.toasts.shown[index];
        shown.timer = shown.timer.wrapping_add(1);
        let timer = shown.timer;
        let wait = shown.timeout;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            _ = this.update(cx, |this, cx| {
                let before = this.toasts.shown.len();
                this.toasts
                    .shown
                    .retain(|toast| toast.id != id || toast.timer != timer);
                if before != this.toasts.shown.len() {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn hover_toast(&mut self, id: u64, hovered: bool, cx: &mut Context<Self>) {
        let Some(index) = self.toasts.shown.iter().position(|toast| toast.id == id) else {
            return;
        };
        if self.toasts.shown[index].hovered == hovered {
            return;
        }
        self.toasts.shown[index].hovered = hovered;
        if hovered {
            self.toasts.shown[index].timer = self.toasts.shown[index].timer.wrapping_add(1);
        } else {
            self.arm_toast(id, cx);
        }
    }

    fn pause_toasts(&mut self) {
        self.toasts.focused = true;
        for toast in &mut self.toasts.shown {
            toast.timer = toast.timer.wrapping_add(1);
        }
    }

    fn resume_toasts(&mut self, cx: &mut Context<Self>) {
        self.toasts.focused = false;
        self.toasts.back = None;
        self.arm_shown(cx);
    }

    // A card under the pointer keeps its clock; every other one waits again.
    fn arm_shown(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self
            .toasts
            .shown
            .iter()
            .filter(|toast| !toast.hovered)
            .map(|toast| toast.id)
            .collect();
        for id in ids {
            self.arm_toast(id, cx);
        }
    }

    // The screen the toast would cover holds a control: the stack waits, and its clock stops.
    fn set_toasts_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.toasts.visible == visible {
            return;
        }
        self.toasts.visible = visible;
        if visible {
            self.arm_shown(cx);
        } else {
            for toast in &mut self.toasts.shown {
                toast.timer = toast.timer.wrapping_add(1);
            }
        }
    }

    fn close_toast(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.toasts.focus.contains_focused(window, cx);
        self.toasts.shown.retain(|toast| toast.id != id);
        if held {
            let back = self
                .toasts
                .back
                .take()
                .unwrap_or_else(|| self.focus.clone());
            window.focus(&back, cx);
        }
        cx.notify();
    }

    pub(super) fn focus_latest_toast(
        &mut self,
        _: &super::FocusLatestToast,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.toasts.shown.is_empty() {
            self.show_toast(Toast::said("No toast to focus.".into()), cx);
            return;
        }
        self.toasts.back = window.focused(cx);
        self.pause_toasts();
        window.focus(&self.toasts.focus, cx);
        cx.notify();
    }

    pub(super) fn dismiss_toast(
        &mut self,
        _: &super::DismissToast,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.toasts.shown.first().map(|toast| toast.id) {
            self.close_toast(id, window, cx);
        }
    }

    // Every center screen owns its top band, so the stack starts under it: a page's Close and
    // file filter, Archived's Close and search field, and Skills' toolbar stay clear.
    fn toast_top(&self, cx: &App) -> f32 {
        let gap = space(SpaceStep::Sm, cx);
        let body = line(type_body(cx));
        let small = line(type_small(cx));
        let title = line(type_title(cx));
        // A text button: the body's line and the padding the header's buttons carry.
        let text_row = 2. * space(SpaceStep::Xs, cx) + body;
        // A small input: the control's height and the space around its text.
        let input = control_height(cx) + space(SpaceStep::Sm, cx);
        match self.screen.current() {
            Center::Work(_) => space(SpaceStep::Lg, cx),
            Center::Settings => space(SpaceStep::Xl, cx) + text_row + gap,
            Center::Archived(_) => {
                space(SpaceStep::Sm, cx)
                    + control_height(cx)
                    + space(SpaceStep::Lg, cx)
                    + input
                    + space(SpaceStep::Sm, cx)
                    + gap
            }
            // The header is one h_11 row.
            Center::Review(_) => 44. + gap,
            Center::Page(_) => 2. * space(SpaceStep::Sm, cx) + text_row.max(title) + gap,
            Center::Project(_) => space(SpaceStep::Xl, cx) + title + small + gap,
            Center::Skills(_) => {
                space(SpaceStep::Lg, cx)
                    + small
                    + space(SpaceStep::Xs, cx)
                    + body
                    + space(SpaceStep::Md, cx)
                    + input
                    + gap
            }
        }
    }

    pub(super) fn render_toasts(
        &mut self,
        visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.set_toasts_visible(visible, cx);
        if !visible || self.toasts.shown.is_empty() {
            return None;
        }
        let top = self.toast_top(cx);
        let ring =
            self.toasts.focus.contains_focused(window, cx) && window.last_input_was_keyboard();
        let toasts = self.toasts.shown.clone();
        let focus = self.toasts.focus.clone();
        let cards: Vec<AnyElement> = toasts
            .iter()
            .enumerate()
            .map(|(index, toast)| Self::render_toast(toast, index == 0, ring, cx))
            .collect();
        Some(
            v_flex()
                .id("toast-stack")
                .absolute()
                .top(px(top))
                .right(px(space(SpaceStep::Lg, cx)))
                .max_w(px(WIDTH))
                .gap(px(space(SpaceStep::Sm, cx)))
                .track_focus(&self.toasts.focus)
                .key_context(CONTEXT)
                .on_action(cx.listener(Self::dismiss_toast))
                .children(cards)
                .ui_report_as(Facts {
                    role: gpui_kit::Role::Unknown,
                    focus: Some(focus),
                    ..Facts::button("Toasts")
                })
                .into_any_element(),
        )
    }

    fn render_toast(
        shown: &ShownToast,
        newest: bool,
        ring: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Toast {
            message,
            action,
            undo,
        } = &shown.toast;
        let id = shown.id;
        let name = |base: &str| toast_id(base, newest, id);
        let shown_message = message.clone();
        let undo = (!undo.is_empty()).then(|| {
            let ids = undo.clone();
            toast_button(
                &name("toast-undo"),
                "Undo".into(),
                cx.listener(move |this, _, window, cx| {
                    this.close_toast(id, window, cx);
                    this.undo_archive(ids.clone(), window, cx);
                }),
            )
        });
        let action = action.clone().map(|action| {
            let run = RunCommand::new(action.plugin.clone(), action.command.clone());
            toast_button(
                &name("toast-action"),
                action.label.clone(),
                move |_, window, cx| {
                    window.dispatch_action(Box::new(run.clone()), cx);
                },
            )
        });
        let close = controls::control(
            name("toast-dismiss"),
            Facts::button("Dismiss"),
            Button::new(SharedString::from(format!(
                "{}-control",
                name("toast-dismiss")
            )))
            .small()
            .ghost()
            .icon(IconName::Close)
            .accessibility_label("Dismiss")
            .tooltip("Dismiss")
            .on_click(cx.listener(move |this, _, window, cx| this.close_toast(id, window, cx))),
        );
        let card = h_flex()
            .id(name("toast"))
            .ui_container()
            .items_center()
            .max_w(px(WIDTH))
            .min_w_0()
            .gap(px(space(SpaceStep::Sm, cx)))
            .px(px(space(SpaceStep::Md, cx)))
            .py(px(space(SpaceStep::Xs, cx)))
            .bg(cx.theme().popover)
            .border_1()
            .border_color(if ring {
                cx.theme().ring
            } else {
                cx.theme().border
            })
            .rounded(cx.theme().radius)
            .type_body(cx)
            .text_color(cx.theme().foreground)
            .on_hover(cx.listener(move |this, hovered, _, cx| this.hover_toast(id, *hovered, cx)))
            .child(
                div()
                    .id(name("toast-message"))
                    .flex_initial()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .tooltip({
                        let text = shown_message.clone();
                        move |window, cx| Tooltip::new(text.clone()).build(window, cx)
                    })
                    .role(gpui_kit::Role::Status)
                    .aria_label(shown_message.clone())
                    .child(shown_message.clone())
                    .ui_observe_as(Facts {
                        role: gpui_kit::Role::Status,
                        value: Some(shown_message),
                        ..Facts::button(message.clone())
                    }),
            )
            .children(undo)
            .children(action)
            .child(close);
        if cx.reduce_motion() {
            return card.into_any_element();
        }
        card.with_animation(
            ElementId::NamedInteger("toast-in".into(), id),
            Animation::new(SETTLE).with_easing(ease_in_out),
            |card, delta| card.mt(px(4. * (1. - delta))),
        )
        .into_any_element()
    }
}

// GPUI lays text out at its size times the golden ratio, rounded to whole points.
fn line(size: f32) -> f32 {
    (size * std::f32::consts::GOLDEN_RATIO).round()
}

fn toast_id(base: &str, newest: bool, id: u64) -> SharedString {
    if newest {
        base.to_owned().into()
    } else {
        format!("{base}-{id}").into()
    }
}

pub(super) fn toast_button(
    id: &str,
    label: SharedString,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    controls::control(
        ElementId::Name(id.to_owned().into()),
        Facts::button(label.clone()),
        Button::new(SharedString::from(format!("{id}-control")))
            .small()
            .ghost()
            .label(label)
            .on_click(on_click),
    )
    .into_any_element()
}
