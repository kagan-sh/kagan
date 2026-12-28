use crate::kagan::chat::thread_option;
use crate::kagan::chat::thread_option::{EFFORT, MODEL};
use gpui::{
    Anchor, AnyElement, App, Bounds, Context, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, point, px,
};
use kg_domain::{ThreadOption, ThreadOptionValue};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::popover::Popover;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Sizable as _, h_flex};

use super::card::card;
use crate::design::{SpaceStep, control_height, popover::PopoverTrigger, radius, space};
use crate::kagan::chat::chip::interactive_chip;
use crate::kagan::chat::option_menu::state::{Menu, place};
use crate::kagan::chat::view::{ActivePopover, ChatView, Handoff};
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

fn headline(
    primary: &ThreadOption,
    rest: &[&ThreadOption],
) -> (
    ThreadOptionValue,
    Option<ThreadOptionValue>,
    String,
    String,
    String,
) {
    let value = thread_option::current(primary);
    let mut name = format!("{}: {}", primary.name, value.name);
    let mut shown = value.name.clone();
    let mut tip = thread_option::describe(primary, &value);
    let effort = rest
        .iter()
        .copied()
        .find(|option| option.is(EFFORT) && option.id != primary.id)
        .and_then(|option| {
            let picked = option.current()?.clone();
            name = format!("{name}, {}: {}", option.name, picked.name);
            shown = format!("{shown} {}", picked.name);
            tip = format!("{tip}. {}: {}", option.name, picked.name);
            Some(picked)
        });
    tip = format!("{tip}. Opens every option the agent offers.");
    (value, effort, name, shown, tip)
}

fn chip_label(
    primary: &ThreadOption,
    value: &ThreadOptionValue,
    effort: Option<&ThreadOptionValue>,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .min_w_0()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            Icon::new(thread_option::icon(primary))
                .xsmall()
                .text_color(muted),
        )
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(value.name.clone()),
        )
        .children(effort.map(|picked| {
            div()
                .min_w_0()
                // Model truncates before effort so a narrow bar never leaves `M…`.
                .flex_shrink_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_color(muted)
                .child(picked.name.clone())
        }))
        .into_any_element()
}

fn handoff_headline(
    handoff: &Handoff,
) -> (
    ThreadOptionValue,
    Option<ThreadOptionValue>,
    String,
    String,
    String,
) {
    let value = handoff.model.clone().unwrap_or(ThreadOptionValue {
        value: "default".into(),
        name: "Default".into(),
        description: None,
    });
    let shown = format!("{} · {}", handoff.provider_label, value.name);
    let name = format!("Model: {shown}");
    let tip = format!(
        "Handoff to a new {} thread with {}. Opens every option the agent offers.",
        handoff.provider_label, value.name
    );
    (value, None, name, shown, tip)
}

fn handoff_label(handoff: &Handoff, cx: &App) -> AnyElement {
    let text = handoff.model.as_ref().map_or_else(
        || format!("{} · Default", handoff.provider_label),
        |model| format!("{} · {}", handoff.provider_label, model.name),
    );
    h_flex()
        .min_w_0()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(crate::kagan::chat::handoff::mark(&handoff.provider, cx))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(text),
        )
        .into_any_element()
}

fn no_model_headline(
    who: &str,
) -> (
    ThreadOptionValue,
    Option<ThreadOptionValue>,
    String,
    String,
    String,
) {
    (
        ThreadOptionValue {
            value: "default".into(),
            name: "Default".into(),
            description: None,
        },
        None,
        format!("Model: {who}"),
        who.to_owned(),
        format!("Opens every option the agent offers. {who}."),
    )
}

fn no_model_label(shown: &str, cx: &App) -> AnyElement {
    h_flex()
        .min_w_0()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            Icon::new(kg_kit::icons::IconName::Cpu)
                .xsmall()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(shown.to_owned()),
        )
        .into_any_element()
}

pub(in crate::kagan::chat) fn model_chip(
    view: &ChatView,
    rest: &[&ThreadOption],
    menu: Option<&Menu>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let primary = rest
        .iter()
        .copied()
        .find(|option| option.is(MODEL))
        .or_else(|| rest.first().copied());
    let (value, effort, name, shown, tip) = match (view.handoff.as_ref(), primary) {
        (Some(handoff), _) => handoff_headline(handoff),
        (None, Some(primary)) => headline(primary, rest),
        (None, None) => no_model_headline(&view.who(cx)),
    };
    let focus = crate::design::tab_stop(window, cx, "chat-model-chip-focus");
    let muted = cx.theme().muted_foreground;
    let label: AnyElement = match (view.handoff.as_ref(), primary) {
        (Some(handoff), _) => handoff_label(handoff, cx),
        (None, Some(primary)) => chip_label(primary, &value, effort.as_ref(), cx),
        (None, None) => no_model_label(&shown, cx),
    };
    let button = interactive_chip("chat-model-chip-button", &focus, cx)
        .h(px(control_height(cx)))
        .min_w_0()
        .flex_shrink(1.)
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(px(radius(cx)))
        .type_caption(cx)
        .text_color(cx.theme().foreground)
        .hover(|chip| chip.bg(cx.theme().list_hover))
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(label)
        .child(
            Icon::new(kg_kit::icons::IconName::ChevronDown)
                .xsmall()
                .text_color(muted),
        );
    let weak = cx.weak_entity();
    let opened = weak.clone();
    let content = weak.clone();
    let escape = weak;
    let boundary = if menu.is_some() {
        place(window, view.frame_bounds.bounds("chat-column"))
    } else {
        Bounds::new(point(px(0.), px(0.)), window.viewport_size())
    };
    div()
        .id("chat-model-chip")
        .ui_observe_as(Facts {
            value: Some(shown.into()),
            focus: Some(focus),
            ..Facts::button(name)
        })
        .min_w_0()
        .flex_shrink(1.)
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                _ = escape.update(cx, |this, cx| this.close_option_menu(window, cx));
            }
        })
        .child(
            Popover::new("chat-options-popover")
                .anchor(Anchor::BottomLeft)
                .boundary(boundary)
                .appearance(false)
                .open(menu.is_some())
                .on_open_change(move |open, window, cx| {
                    _ = opened.update(cx, |this, cx| {
                        if *open {
                            this.open_option_menu(window, cx);
                        } else {
                            this.close_option_menu(window, cx);
                        }
                    });
                })
                .trigger(PopoverTrigger(button))
                .content(move |_, window, cx| {
                    content
                        .update(cx, |this, cx| match &this.popover {
                            Some(ActivePopover::Option(m)) => Some(card(
                                m,
                                &this.transcript.options,
                                this.handoff.as_ref(),
                                &content,
                                this.frame_bounds.bounds("chat-column"),
                                window,
                                cx,
                            )),
                            _ => None,
                        })
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| div().into_any_element())
                }),
        )
        .into_any_element()
}
