use crate::kagan::actions::CHAT_MENU;
use crate::kagan::chat::mode_switch::PendingModeSwitch;
use crate::kagan::chat::thread_option::{Ends, current, describe, icon, send, switch, value_line};
use crate::kagan::chat::view::{ActivePopover, ChatView, ComposerMenu, PickComposerRow};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Anchor, AnyElement, App, ClickEvent, Context, ElementId, FocusHandle, InteractiveElement as _,
    IntoElement, KeyDownEvent, ParentElement as _, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};
use kg_domain::{ModeRisk, ThreadOption, ThreadOptionValue, is_approve_all_mode};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::WindowExt as _;
use kg_kit::component::popover::Popover;
use kg_kit::component::scroll::ScrollableElement as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Sizable as _, h_flex};
use kg_kit::icons::IconName;

use crate::design::choice::ChoiceExt as _;
use crate::design::popover::PopoverTrigger;
use crate::design::{self, SpaceStep, control_height, geometry::composer as geo, radius, space};
use crate::kagan::chat::chip::interactive_chip;
use crate::kagan::chat::composer::state::Shown;
use crate::kagan::controls::reported;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// Mode keeps its visibility while a long model chip gives way.
pub(super) fn controls(
    view: &ChatView,
    shown: &Shown,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Vec<AnyElement> {
    if shown.archived {
        return Vec::new();
    }
    let offered: Vec<&ThreadOption> = view
        .transcript
        .options
        .iter()
        .filter(|option| option.current().is_some())
        .collect();
    let mut controls: Vec<AnyElement> = Vec::new();
    if shown.chip() {
        controls.extend(
            offered
                .iter()
                .filter(|option| option.is_mode())
                .map(|option| {
                    let open = matches!(
                        &view.popover,
                        Some(ActivePopover::Composer(menu)) if menu.is_mode(&option.id)
                    );
                    let queued = view
                        .queued_mode_switch
                        .as_ref()
                        .filter(|queued| queued.option == option.id);
                    value_chip(option, &current(option), queued, open, window, cx)
                }),
        );
    }
    let rest: Vec<&ThreadOption> = offered
        .iter()
        .copied()
        .filter(|option| !option.is_mode())
        .collect();
    if !rest.is_empty() || view.handoff.is_some() || (!shown.chip() && offered.is_empty()) {
        let menu = match &view.popover {
            Some(ActivePopover::Option(m)) => Some(m),
            _ => None,
        };
        controls.push(super::option_menu::model_chip(
            view, &rest, menu, window, cx,
        ));
    }
    controls
}

fn mode_chip(chip: gpui::Stateful<gpui::Div>, cx: &App) -> gpui::Stateful<gpui::Div> {
    chip.h(px(control_height(cx)))
        .min_w_0()
        .flex_shrink(0.)
        .max_w(px(geo::MODE_MAX))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Xs, cx)))
        .rounded(px(radius(cx)))
        .type_caption(cx)
}

fn value_chip(
    option: &ThreadOption,
    current: &ThreadOptionValue,
    queued: Option<&PendingModeSwitch>,
    open: bool,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    if let Some(ends) = switch(option) {
        return switch_chip(option, current, &ends, window, cx);
    }
    let risky = option.is_mode()
        && (ModeRisk::of(&current.value, &current.name)
            || queued.is_some_and(|queued| queued.risky));
    let value_text = queued.map_or_else(
        || current.name.clone(),
        |queued| format!("{} → {} (next)", current.name, queued.name),
    );
    let value = SharedString::from(value_text.clone());
    let label = SharedString::from(format!("{}: {value_text}", option.name));
    let tooltip = queued.map_or_else(
        || describe(option, current),
        |queued| {
            format!(
                "{}. Next message switches to {}.",
                describe(option, current),
                queued.name
            )
        },
    );
    let id = format!("chat-option-{}", option.id);
    let focus = crate::design::tab_stop(window, cx, format!("{id}-focus"));
    let muted = cx.theme().muted_foreground;
    let ink = if risky {
        cx.theme().warning
    } else {
        cx.theme().foreground
    };
    // A mode takes no ceiling from its text, so without MODE_MAX it pushes the chip and Send out;
    // 220 leaves the chip and the 24pt Send room in the narrowest bar.
    let button = mode_chip(
        interactive_chip(SharedString::from(format!("{id}-button")), &focus, cx),
        cx,
    )
    .text_color(ink)
    .hover(|chip| chip.bg(cx.theme().list_hover))
    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
    .when(risky, |chip| {
        chip.child(Icon::new(IconName::TriangleAlert).xsmall().text_color(ink))
    })
    .child(Icon::new(icon(option)).xsmall().text_color(muted))
    .child(
        div()
            .min_w_0()
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .child(value.clone()),
    )
    .child(Icon::new(IconName::ChevronDown).xsmall().text_color(muted));
    let handles: Vec<FocusHandle> = option
        .values
        .iter()
        .map(|value| crate::design::tab_stop(window, cx, format!("{id}-{}-focus", value.value)))
        .collect();
    let chosen = option
        .values
        .iter()
        .position(|value| value.value == current.value)
        .unwrap_or(0);
    reported(
        ElementId::Name(id.into()),
        Facts {
            value: Some(value),
            focus: Some(focus.clone()),
            ..Facts::button(label)
        },
        mode_opener(option, button, focus, &handles, chosen, open, cx),
    )
    .min_w_0()
    .flex_shrink(0.)
    .max_w(px(geo::MODE_MAX))
    .into_any_element()
}

fn mode_opener(
    option: &ThreadOption,
    button: impl IntoElement + 'static,
    chip: FocusHandle,
    handles: &[FocusHandle],
    chosen: usize,
    open: bool,
    cx: &mut Context<ChatView>,
) -> impl IntoElement {
    let weak = cx.weak_entity();
    let opened = weak.clone();
    let opened_handles = handles.to_vec();
    let opened_option = option.id.clone();
    let closed = weak.clone();
    let escaped = weak.clone();
    let escape_focus = chip.clone();
    let content_option = option.clone();
    let content_handles = handles.to_vec();
    div()
        .capture_key_down(move |event: &KeyDownEvent, window, cx| {
            if open && event.keystroke.key == "escape" {
                _ = escaped.update(cx, ChatView::close_composer_menu);
                window.focus(&escape_focus, cx);
                cx.stop_propagation();
            }
        })
        .child(
            Popover::new(format!("{}-popover", option.id))
                .anchor(Anchor::BottomLeft)
                .appearance(false)
                .open(open)
                .on_open_change(move |open, window, cx| {
                    if *open {
                        _ = opened.update(cx, |this, cx| {
                            this.open_composer_menu(ComposerMenu::Mode(opened_option.clone()), cx);
                            this.composer_scroll.scroll_to_item(chosen);
                        });
                        window.focus(&opened_handles[chosen], cx);
                    } else {
                        _ = closed.update(cx, ChatView::close_composer_menu);
                    }
                })
                .trigger(PopoverTrigger(button))
                .content(move |_, _window, cx| {
                    weak.update(cx, |this, cx| {
                        mode_menu(
                            &content_option,
                            &weak,
                            &content_handles,
                            &chip,
                            &this.composer_scroll,
                            cx,
                        )
                    })
                    .unwrap_or_else(|_| div().into_any_element())
                }),
        )
}

fn mode_row(
    option: &ThreadOption,
    value: &ThreadOptionValue,
    focus: &FocusHandle,
    weak: &WeakEntity<ChatView>,
    chip: &FocusHandle,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let id = format!("chat-option-{}-{}", option.id, value.value);
    let chosen = value.value == option.value;
    let risky = option.is_mode() && ModeRisk::of(&value.value, &value.name);
    let mark = format!("{id}-risk");
    let spoken = value.name.clone();
    let row_weak = weak.clone();
    let row_option = option.clone();
    let row_value = value.clone();
    let chip = chip.clone();
    let line = h_flex()
        .w_full()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(value_line(value, risky, &mark, cx)),
        )
        .when(chosen, |line| {
            line.child(
                Icon::new(IconName::Check)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
        });
    let button = interactive_chip(ElementId::Name(format!("{id}-button").into()), focus, cx)
        .w_full()
        .rounded(px(radius(cx)))
        .h(px(if value.description.is_some() {
            design::ROW_TWO_LINE
        } else {
            design::ROW_ONE_LINE
        }))
        .px(px(space(SpaceStep::Sm, cx)))
        .py(px(space(SpaceStep::Xs, cx)))
        .when(chosen, |row| row.chosen(cx))
        .when(!chosen, |row| {
            row.hover(|row| row.bg(cx.theme().list_hover))
        })
        .on_click(move |_, window, cx| {
            pick_mode(&row_weak, &row_option, &row_value, &chip, window, cx);
        })
        .child(line);
    reported(
        id,
        Facts {
            role: Role::MenuItem,
            selected: Some(chosen),
            focus: Some(focus.clone()),
            ..Facts::button(spoken)
        },
        button,
    )
    .into_any_element()
}

fn mode_divider(option: &ThreadOption, cx: &App) -> AnyElement {
    div()
        .id(ElementId::Name(
            format!("chat-option-{}-divider", option.id).into(),
        ))
        .ui_observe_as(Facts::label("Mode divider", "divider"))
        .w_full()
        .px(px(space(SpaceStep::Xs, cx)))
        .py(px(space(SpaceStep::Xs, cx)))
        .child(design::hairline(cx))
        .into_any_element()
}

fn mode_menu(
    option: &ThreadOption,
    weak: &WeakEntity<ChatView>,
    handles: &[FocusHandle],
    chip: &FocusHandle,
    scroll: &ScrollHandle,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let keys = weak.clone();
    let keys_handles = handles.to_vec();
    let keys_chip = chip.clone();
    let keys_scroll = scroll.clone();
    let action_weak = weak.clone();
    let action_handles = handles.to_vec();
    let action_chip = chip.clone();
    let action_option = option.clone();
    let action_values = option.values.clone();
    let mut rows: Vec<AnyElement> = Vec::new();
    for (value, focus) in option.values.iter().zip(handles) {
        if is_approve_all_mode(&value.value) && !rows.is_empty() {
            rows.push(mode_divider(option, cx));
        }
        rows.push(mode_row(option, value, focus, weak, chip, cx));
    }
    design::popover::card(
        "chat-mode-menu",
        design::popover::Width::At(design::popover::NARROW),
        cx,
    )
    .key_context(CHAT_MENU)
    .track_scroll(scroll)
    .overflow_y_scroll()
    // Past 320 a long mode list ran off the window, and rows the keyboard reached were never on screen.
    .max_h(px(geo::MODE_MENU_MAX))
    .on_action(move |_: &PickComposerRow, window, cx| {
        if let Some(value) = action_handles
            .iter()
            .position(|focus| focus.is_focused(window))
            .and_then(|at| action_values.get(at))
        {
            cx.stop_propagation();
            pick_mode(
                &action_weak,
                &action_option,
                value,
                &action_chip,
                window,
                cx,
            );
        }
    })
    .capture_key_down(move |event: &KeyDownEvent, window, cx| {
        let key = event.keystroke.key.as_str();
        match key {
            "up" | "down" if !keys_handles.is_empty() => {
                let step = if key == "down" { 1 } else { -1 };
                let len = keys_handles.len().cast_signed();
                let next = keys_handles
                    .iter()
                    .position(|focus| focus.is_focused(window))
                    .map_or(0, |at| {
                        usize::try_from((at.cast_signed() + step).rem_euclid(len)).unwrap_or(0)
                    });
                window.focus(&keys_handles[next], cx);
                keys_scroll.scroll_to_item(next);
                cx.stop_propagation();
            }
            "tab" | "escape" => {
                _ = keys.update(cx, ChatView::close_composer_menu);
                window.focus(&keys_chip, cx);
                cx.stop_propagation();
            }
            _ => {}
        }
    })
    .children(rows)
    .vertical_scrollbar(scroll)
    .ui_container()
    .into_any_element()
}

enum Click<'a> {
    Send(&'a ThreadOptionValue),
    Confirm(&'a ThreadOptionValue),
}

fn clicked<'a>(option: &ThreadOption, live: bool, ends: &Ends<'a>) -> Click<'a> {
    if live {
        Click::Send(ends.off)
    } else if asks_first(option, ends.on) {
        Click::Confirm(ends.on)
    } else {
        Click::Send(ends.on)
    }
}

fn asks_first(option: &ThreadOption, on: &ThreadOptionValue) -> bool {
    option.is_mode() && ModeRisk::of(&on.value, &on.name)
}

fn switch_text(
    option: &ThreadOption,
    current: &ThreadOptionValue,
    live: bool,
) -> (SharedString, String) {
    let label = SharedString::from(format!("{}: {}", option.name, current.name));
    let hint = if live { "Turn it off." } else { "Turn it on." };
    (label, format!("{}. {hint}", describe(option, current)))
}

fn switch_chip(
    option: &ThreadOption,
    current: &ThreadOptionValue,
    ends: &Ends<'_>,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let live = current.value == ends.on.value;
    let risky = asks_first(option, ends.on);
    let (label, tooltip) = switch_text(option, current, live);
    let id = format!("chat-option-{}", option.id);
    let focus = crate::design::tab_stop(window, cx, format!("{id}-focus"));
    let weak = cx.weak_entity();
    let (target, confirm) = match clicked(option, live, ends) {
        Click::Send(target) => (target, false),
        Click::Confirm(target) => (target, true),
    };
    let switch = PendingModeSwitch {
        option: option.id.clone(),
        value: target.value.clone(),
        name: target.name.clone(),
        risky: confirm,
    };
    let confirm_focus = focus.clone();
    let flip = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
        choose_mode(&weak, switch.clone(), &confirm_focus, window, cx);
    };
    let (fill, ink) = if risky {
        (cx.theme().warning, cx.theme().warning_foreground)
    } else {
        (cx.theme().primary, cx.theme().primary_foreground)
    };
    let icon_color = if live {
        ink
    } else {
        cx.theme().muted_foreground
    };
    let mark = risky.then(|| {
        Icon::new(IconName::TriangleAlert)
            .xsmall()
            .text_color(if live { ink } else { cx.theme().warning })
    });
    let toggle = mode_chip(
        interactive_chip(ElementId::Name(format!("{id}-button").into()), &focus, cx),
        cx,
    )
    .when(live, |chip| chip.bg(fill).text_color(ink))
    .when(!live, |chip| {
        chip.text_color(cx.theme().foreground)
            .hover(|chip| chip.bg(cx.theme().list_hover))
    })
    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
    .on_click(flip)
    .child(Icon::new(icon(option)).xsmall().text_color(icon_color))
    .child(
        div()
            .min_w_0()
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .child(option.name.clone()),
    )
    .children(mark);
    reported(
        ElementId::Name(id.into()),
        Facts {
            value: Some(current.name.clone().into()),
            selected: Some(live),
            focus: Some(focus),
            ..Facts::button(label)
        },
        toggle,
    )
    .min_w_0()
    .flex_shrink(0.)
    .max_w(px(geo::MODE_MAX))
    .into_any_element()
}

fn pick_mode(
    weak: &WeakEntity<ChatView>,
    option: &ThreadOption,
    value: &ThreadOptionValue,
    chip: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let risky = option.is_mode() && ModeRisk::of(&value.value, &value.name);
    let (option_id, value_id, name) = (option.id.clone(), value.value.clone(), value.name.clone());
    _ = weak.update(cx, ChatView::close_composer_menu);
    choose_mode(
        weak,
        PendingModeSwitch {
            option: option_id,
            value: value_id,
            name,
            risky,
        },
        chip,
        window,
        cx,
    );
}

fn choose_mode(
    weak: &WeakEntity<ChatView>,
    switch: PendingModeSwitch,
    chip: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if switch.risky && crate::synthetic::refuse_for_person() {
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
        crate::kagan::person::with_person_action(|action| {
            send(weak, &option, &value, action, cx);
        });
        window.focus(chip, cx);
    }
}

// Modal dialog unmounts the row, so closing returns focus to the chip.
pub(super) fn ask(
    weak: &WeakEntity<ChatView>,
    name: &str,
    option: &str,
    value: &str,
    chip: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if crate::kagan::person::with_person_action(|_| ()).is_none() {
        return;
    }
    let weak = weak.clone();
    let chip = chip.clone();
    let (name, option, value) = (name.to_owned(), option.to_owned(), value.to_owned());
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let weak = weak.clone();
        let close_chip = chip.clone();
        let (option, value) = (option.clone(), value.clone());
        dialog
            .icon(Icon::new(IconName::TriangleAlert).text_color(cx.theme().warning))
            .title(format!("Turn on {name}?"))
            .description(format!(
                "{name} lets the agent act without asking you first."
            ))
            .ok_text("Turn it on")
            .show_cancel(true)
            .on_ok(move |_, _, cx| {
                crate::kagan::person::with_person_action(|action| {
                    send(&weak, &option, &value, action, cx);
                })
                .is_some()
            })
            .on_close(move |_, window, cx| window.focus(&close_chip, cx))
    });
}

#[cfg(test)]
#[path = "mode_test.rs"]
mod tests;
