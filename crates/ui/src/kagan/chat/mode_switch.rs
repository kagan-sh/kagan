use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, FocusHandle, Focusable as _, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Styled as _, WeakEntity, Window, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;

use crate::design::note::warning_surface;
use crate::design::{self, SpaceStep, radius, space};
use crate::kagan::chat::thread_option::send;
use crate::kagan::chat::view::ChatView;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

#[derive(Clone)]
pub(super) struct PendingModeSwitch {
    pub(super) option: String,
    pub(super) value: String,
    pub(super) name: String,
    pub(super) risky: bool,
}

pub(super) struct QueuedModeSwitch {
    pub(super) option: String,
    pub(super) value: String,
    pub(super) name: String,
    pub(super) risky: bool,
}

impl ChatView {
    pub(super) fn turn_open(&self, cx: &App) -> bool {
        self.answering(cx)
    }

    pub(super) fn request_mode_switch(
        &mut self,
        switch: PendingModeSwitch,
        cx: &mut Context<Self>,
    ) {
        self.pending_mode_switch = Some(switch);
        cx.notify();
    }

    fn take_pending_mode(
        &mut self,
        action: Option<crate::kagan::PersonAction>,
    ) -> Option<(PendingModeSwitch, Option<crate::kagan::PersonAction>)> {
        let switch = self.pending_mode_switch.as_ref()?;
        if switch.risky && action.is_none() {
            return None;
        }
        Some((self.pending_mode_switch.take()?, action))
    }

    pub(super) fn apply_pending_mode(
        &mut self,
        action: Option<crate::kagan::PersonAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((switch, action)) = self.take_pending_mode(action) else {
            return;
        };
        self.queued_mode_switch = None;
        self.choose(switch.option, switch.value, action, cx);
        let focus = self.prompt.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn queue_pending_mode(
        &mut self,
        action: Option<crate::kagan::PersonAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((switch, _)) = self.take_pending_mode(action) else {
            return;
        };
        self.queued_mode_switch = Some(QueuedModeSwitch {
            option: switch.option,
            value: switch.value,
            name: switch.name,
            risky: switch.risky,
        });
        let focus = self.prompt.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn cancel_pending_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_mode_switch.take().is_none() {
            return;
        }
        let focus = self.prompt.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn flush_queued_mode(
        &mut self,
        action: impl FnOnce() -> Option<crate::kagan::PersonAction>,
        cx: &mut Context<Self>,
    ) {
        let Some(switch) = self.queued_mode_switch.as_ref() else {
            return;
        };
        let action = if switch.risky {
            if crate::synthetic::is_synthetic() {
                return;
            }
            let Some(action) = action() else {
                return;
            };
            Some(action)
        } else {
            None
        };
        let Some(switch) = self.queued_mode_switch.take() else {
            return;
        };
        self.choose(switch.option, switch.value, action, cx);
        cx.notify();
    }
}

pub(super) fn banner(view: &ChatView, cx: &mut Context<ChatView>) -> Option<AnyElement> {
    let switch = view.pending_mode_switch.as_ref()?;
    let title: gpui::SharedString =
        format!("Switch to {} while agent is running?", switch.name).into();
    let (fill, edge) = warning_surface(cx);
    let now_weak = cx.weak_entity();
    let next_weak = cx.weak_entity();
    let cancel_weak = cx.weak_entity();
    let escape_weak = cx.weak_entity();
    let risky = switch.risky;
    let now = if risky {
        design::Button::warning("chat-mode-switch-now", "Apply now")
    } else {
        design::Button::primary("chat-mode-switch-now", "Apply now")
    }
    .on_click(move |event, window, cx| {
        let action = risky
            .then(|| crate::kagan::person::PersonAction::from_click(event))
            .flatten();
        _ = now_weak.update(cx, |this, cx| this.apply_pending_mode(action, window, cx));
    })
    .into_any_element();
    let next = design::Button::secondary("chat-mode-switch-next", "Apply on next message")
        .on_click(move |event, window, cx| {
            let action = risky
                .then(|| crate::kagan::person::PersonAction::from_click(event))
                .flatten();
            _ = next_weak.update(cx, |this, cx| this.queue_pending_mode(action, window, cx));
        })
        .into_any_element();
    let cancel = design::Button::quiet("chat-mode-switch-cancel", "Cancel")
        .on_click(move |_, window, cx| {
            _ = cancel_weak.update(cx, |this, cx| this.cancel_pending_mode(window, cx));
        })
        .into_any_element();
    Some(
        v_flex()
            .id("chat-mode-switch")
            .ui_observe_as(Facts::label("Mode switch", title.clone()))
            .w_full()
            .gap(px(space(SpaceStep::Xs, cx)))
            .rounded(px(radius(cx)))
            .border_1()
            .border_color(edge)
            .bg(fill)
            .px(px(space(SpaceStep::Sm, cx)))
            .py(px(space(SpaceStep::Xs, cx)))
            .capture_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    _ = escape_weak.update(cx, |this, cx| {
                        this.cancel_pending_mode(window, cx);
                    });
                    cx.stop_propagation();
                }
            })
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap(px(space(SpaceStep::Xs, cx)))
                    .when(switch.risky, |row| {
                        row.child(
                            Icon::new(IconName::TriangleAlert)
                                .xsmall()
                                .text_color(cx.theme().warning),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .type_body(cx)
                            .text_color(cx.theme().foreground)
                            .child(title),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        "Apply now sends the new mode immediately (and approves any waiting prompt). Next message keeps this turn uninterrupted.",
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .child(now)
                    .child(next)
                    .child(cancel),
            )
            .into_any_element(),
    )
}

pub(super) fn choose_mode(
    weak: &WeakEntity<ChatView>,
    switch: PendingModeSwitch,
    chip: &FocusHandle,
    action: Option<crate::kagan::PersonAction>,
    window: &mut Window,
    cx: &mut App,
) {
    if switch.risky && action.map(|_| ()).is_none() {
        return;
    }
    let open = weak.read_with(cx, ChatView::turn_open).unwrap_or(false);
    if open {
        _ = weak.update(cx, |this, cx| this.request_mode_switch(switch, cx));
        window.focus(chip, cx);
        return;
    }
    let PendingModeSwitch {
        option,
        value,
        name,
        risky,
    } = switch;
    if risky {
        ask(weak, &name, &option, &value, chip, window, cx);
    } else {
        _ = weak.update(cx, |this, cx| {
            this.choose(option, value, None, cx);
        });
        window.focus(chip, cx);
    }
}

pub(super) fn ask(
    weak: &WeakEntity<ChatView>,
    name: &str,
    option: &str,
    value: &str,
    chip: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let weak = weak.clone();
    let chip = chip.clone();
    let (name, option, value) = (name.to_owned(), option.to_owned(), value.to_owned());
    let description = format!("{name} lets the agent act without asking you first.");
    let title = format!("Turn on {name}?");
    let confirm_focus = cx.focus_handle().tab_stop(true);
    let footer_focus = confirm_focus.clone();
    crate::design::modal::Modal::new()
        .title(title)
        .description_text(description)
        .footer(move |_, cx| {
            crate::kagan::controls::confirm_footer(
                "chat-mode-switch",
                "Turn it on",
                &footer_focus,
                cx.theme().warning,
                cx.theme().warning_foreground,
                cx,
            )
            .into_any_element()
        })
        .on_ok(move |confirm, _, cx| {
            let Some(action) = crate::kagan::PersonAction::from_action(confirm) else {
                return false;
            };
            send(&weak, &option, &value, action, cx);
            true
        })
        .on_close(move |window, cx| window.focus(&chip, cx))
        .open(window, cx);
    window.focus(&confirm_focus, cx);
}
