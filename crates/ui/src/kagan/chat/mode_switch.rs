use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, Focusable as _, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Styled as _, Window, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;

use crate::design::note::warning_surface;
use crate::design::{self, SpaceStep, radius, space};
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

    fn refuses_pending_risky(&self) -> bool {
        self.pending_mode_switch
            .as_ref()
            .is_some_and(|switch| switch.risky)
            && crate::synthetic::refuse_for_person()
    }

    pub(super) fn apply_pending_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuses_pending_risky() {
            return;
        }
        let Some(switch) = self.pending_mode_switch.take() else {
            return;
        };
        self.queued_mode_switch = None;
        self.choose(switch.option, switch.value, cx);
        let focus = self.prompt.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn queue_pending_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuses_pending_risky() {
            return;
        }
        let Some(switch) = self.pending_mode_switch.take() else {
            return;
        };
        self.queued_mode_switch = Some(switch);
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

    pub(super) fn flush_queued_mode(&mut self, cx: &mut Context<Self>) {
        let Some(switch) = self.queued_mode_switch.take() else {
            return;
        };
        self.choose(switch.option, switch.value, cx);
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
    let now = if switch.risky {
        design::Button::warning("chat-mode-switch-now", "Apply now")
    } else {
        design::Button::primary("chat-mode-switch-now", "Apply now")
    }
    .on_click(move |_, window, cx| {
        _ = now_weak.update(cx, |this, cx| this.apply_pending_mode(window, cx));
    })
    .into_any_element();
    let next = design::Button::secondary("chat-mode-switch-next", "Apply on next message")
        .on_click(move |_, window, cx| {
            _ = next_weak.update(cx, |this, cx| this.queue_pending_mode(window, cx));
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
