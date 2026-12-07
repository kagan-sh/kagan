//! The composer's mode control, and the helpers the model chip's popover shares with it.

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, ClickEvent, Context, ElementId, FocusHandle, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Role, ScrollHandle,
    SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px,
};
use kg_domain::{ModeRisk, ThreadOption, ThreadOptionValue};

use super::composer::Shown;
use super::{ChatView, ComposerMenu, PickComposerRow};
use crate::design;
use crate::design::choice::ChoiceExt as _;
use crate::kagan::controls::reported;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) const MODEL: &str = "model";
pub(super) const EFFORT: &str = "thought_level";

// The words agents give the two ends of one switch, checked on a value's id and its name.
const OFF_WORDS: [&str; 3] = ["off", "false", "disabled"];
const ON_WORDS: [&str; 3] = ["on", "true", "enabled"];

// The mode keeps its word beside a long model, but a word past this ceiling truncates: a mode
// takes no ceiling from its text, so without this it pushes the chip and Send out. 220 leaves the
// chip and the 24-point Send their room in the narrowest bar the composer draws.
const MODE_MAX: f32 = 220.;

// The card stops at this height and scrolls, as the kit menu it replaced did: past 320 a long
// mode list ran off the window, and rows the keyboard reached were never on screen.
const MENU_MAX: f32 = 320.;

// The bar holds the mode and then one model chip. The mode is a control of its own, so a mode
// that lets the agent act without asking stays visible in the bar instead of hiding under a chip.
pub(super) fn controls(
    view: &ChatView,
    shown: &Shown,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> Vec<AnyElement> {
    if !shown.chip() {
        return Vec::new();
    }
    let offered: Vec<&ThreadOption> = view
        .transcript
        .options
        .iter()
        .filter(|option| option.current().is_some())
        .collect();
    let mut controls: Vec<AnyElement> = offered
        .iter()
        .filter(|option| option.is_mode())
        .map(|option| {
            let open = view
                .composer_menu
                .as_ref()
                .is_some_and(|menu| menu.is_mode(&option.id));
            value_chip(option, &current(option), open, window, cx)
        })
        .collect();
    let rest: Vec<&ThreadOption> = offered
        .iter()
        .copied()
        .filter(|option| !option.is_mode())
        .collect();
    if !rest.is_empty() {
        controls.push(super::option_menu::model_chip(
            &rest,
            view.option_menu.as_ref(),
            window,
            cx,
        ));
    }
    controls
}

pub(super) fn current(option: &ThreadOption) -> ThreadOptionValue {
    option
        .current()
        .cloned()
        .unwrap_or_else(|| ThreadOptionValue {
            value: option.value.clone(),
            name: option.value.clone(),
            description: None,
        })
}

// The icon that stands for a group. The group's word is in the tooltip and the name, so a person
// who cannot see the icon still hears it.
pub(super) fn icon(option: &ThreadOption) -> IconName {
    if option.is_mode() {
        IconName::Bot
    } else if option.is(MODEL) {
        IconName::Cpu
    } else if option.is(EFFORT) {
        IconName::Gauge
    } else {
        IconName::SlidersHorizontal
    }
}

pub(super) fn describe(option: &ThreadOption, current: &ThreadOptionValue) -> String {
    match (&current.description, &option.description) {
        (Some(description), _) | (None, Some(description)) => {
            format!("{}: {}. {description}", option.name, current.name)
        }
        (None, None) => format!("{}: {}", option.name, current.name),
    }
}

fn value_chip(
    option: &ThreadOption,
    current: &ThreadOptionValue,
    open: bool,
    window: &mut Window,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    if let Some(ends) = switch(option) {
        return switch_chip(option, current, &ends, window, cx);
    }
    let risky = option.is_mode() && ModeRisk::of(&current.value, &current.name);
    let value = SharedString::from(current.name.clone());
    // The group's word is in the name, so `Auto` alone never has to be guessed at.
    let label = SharedString::from(format!("{}: {value}", option.name));
    let tooltip = describe(option, current);
    let id = format!("chat-option-{}", option.id);
    let focus = crate::kagan::tab_stop(window, cx, format!("{id}-focus"));
    let button_id = format!("{id}-button");
    let muted = cx.theme().muted_foreground;
    let mut button = Button::new(SharedString::from(button_id))
        .small()
        .min_w_0()
        // The mode is the one choice that must stay visible, so it keeps its width and the model
        // chip beside it gives way instead.
        .flex_shrink(0.)
        .max_w(px(MODE_MAX))
        .accessibility_label(label.clone())
        .tooltip(tooltip)
        .track_focus(&focus)
        .dropdown_caret(true)
        .when(risky, |button| button.icon(IconName::TriangleAlert))
        .child(
            h_flex()
                .min_w_0()
                .items_center()
                .gap_1()
                .child(Icon::new(icon(option)).xsmall().text_color(muted))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(value.clone()),
                ),
        );
    button = if risky {
        button.custom(ButtonCustomVariant::new(cx).foreground(cx.theme().warning))
    } else {
        button.ghost()
    };
    // The rows' handles are made here, so opening the card can give the value in force the
    // keyboard before the card is painted.
    let handles: Vec<FocusHandle> = option
        .values
        .iter()
        .map(|value| crate::kagan::tab_stop(window, cx, format!("{id}-{}-focus", value.value)))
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
    .max_w(px(MODE_MAX))
    .into_any_element()
}

fn mode_opener(
    option: &ThreadOption,
    button: Button,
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
    let content = weak.clone();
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
                .trigger(button)
                .content(move |_, _window, cx| {
                    content
                        .update(cx, |this, cx| {
                            mode_menu(
                                &content_option,
                                &content,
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
        .gap_2()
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
    let button = Button::new(ElementId::Name(format!("{id}-button").into()))
        .ghost()
        .w_full()
        .justify_start()
        .h_auto()
        .border_1()
        .border_color(cx.theme().transparent)
        // The kit's button draws its border outside the height it is given, so a row that
        // reserves one asks for the remaining two points.
        .h(px(if value.description.is_some() {
            design::ROW_TWO_LINE - 2.
        } else {
            design::ROW_ONE_LINE - 2.
        }))
        .px_2()
        .py_1()
        .track_focus(focus)
        .on_click(move |_, window, cx| {
            pick_mode(&row_weak, &row_option, &row_value, &chip, window, cx);
        })
        .child(line);
    let row = reported(
        id,
        Facts {
            role: Role::MenuItem,
            selected: Some(chosen),
            focus: Some(focus.clone()),
            ..Facts::button(spoken)
        },
        button,
    );
    row.when(chosen, |row| row.chosen(cx).rounded(cx.theme().radius))
        .into_any_element()
}

// The mode's values as rows: the name and the agent's description, a check on the value in
// force. Up and Down move the keyboard between rows, Enter takes the focused one, and Tab or
// Escape closes the card back to the chip, so a floating card is never left behind.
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
    let rows: Vec<AnyElement> = option
        .values
        .iter()
        .zip(handles)
        .map(|(value, focus)| mode_row(option, value, focus, weak, chip, cx))
        .collect();
    design::popover::card(
        "chat-mode-menu",
        design::popover::Width::At(design::popover::NARROW),
        cx,
    )
    .key_context(crate::kagan::keys::CHAT_MENU)
    .track_scroll(scroll)
    .overflow_y_scroll()
    .max_h(px(MENU_MAX))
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

pub(super) struct Ends<'a> {
    pub(super) off: &'a ThreadOptionValue,
    pub(super) on: &'a ThreadOptionValue,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Off,
    On,
}

pub(super) fn switch(option: &ThreadOption) -> Option<Ends<'_>> {
    let [first, second] = option.values.as_slice() else {
        return None;
    };
    match (end(first), end(second)) {
        (Some(End::Off), Some(End::On)) => Some(Ends {
            off: first,
            on: second,
        }),
        (Some(End::On), Some(End::Off)) => Some(Ends {
            off: second,
            on: first,
        }),
        _ => None,
    }
}

fn end(value: &ThreadOptionValue) -> Option<End> {
    let words = [value.value.to_lowercase(), value.name.to_lowercase()];
    if words.iter().any(|word| OFF_WORDS.contains(&word.as_str())) {
        Some(End::Off)
    } else if words.iter().any(|word| ON_WORDS.contains(&word.as_str())) {
        Some(End::On)
    } else {
        None
    }
}

// A mode that asks nothing is confirmed once, before it is on.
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

// The name is the group and the value in force, and never the tooltip: a person who cannot see the
// icon still hears which control this is and where it stands.
fn switch_text(
    option: &ThreadOption,
    current: &ThreadOptionValue,
    live: bool,
) -> (SharedString, String) {
    let label = SharedString::from(format!("{}: {}", option.name, current.name));
    let hint = if live { "Turn it off." } else { "Turn it on." };
    (label, format!("{}. {hint}", describe(option, current)))
}

// A group of two, one off and one on: the chip is the switch, so it names the group and flips on a
// click rather than opening a menu of two rows.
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
    let focus = crate::kagan::tab_stop(window, cx, format!("{id}-focus"));
    let weak = cx.weak_entity();
    // A switch has no menu, so the tooltip says what the click does and the name says what it is.
    let (target, confirm) = match clicked(option, live, ends) {
        Click::Send(target) => (target, false),
        Click::Confirm(target) => (target, true),
    };
    let (target_value, target_name) = (target.value.clone(), target.name.clone());
    let option_id = option.id.clone();
    let confirm_focus = focus.clone();
    let flip = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
        if confirm {
            ask(
                &weak,
                &target_name,
                &option_id,
                &target_value,
                &confirm_focus,
                window,
                cx,
            );
        } else {
            send(&weak, &option_id, &target_value, cx);
        }
    };
    // The on switch is a filled pill, so its state is a shape the off chip does not have: the ink
    // fill with the window's `bg` (its primary foreground), or the warning fill for a mode
    // that asks nothing.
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
    let toggle = Button::new(ElementId::Name(format!("{id}-button").into()))
        .small()
        .min_w_0()
        .flex_shrink(0.)
        .max_w(px(MODE_MAX))
        .accessibility_label(label.clone())
        .tooltip(tooltip)
        .track_focus(&focus)
        .toggled(live)
        .on_click(flip)
        .child(
            h_flex()
                .min_w_0()
                .items_center()
                .gap_1()
                .child(Icon::new(icon(option)).xsmall().text_color(icon_color))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(option.name.clone()),
                ),
        )
        .children(mark);
    // A lit pill keeps its fill under the pointer and while pressed; only the lit state carries one.
    let toggle = if live {
        toggle
            .custom(
                ButtonCustomVariant::new(cx)
                    .foreground(ink)
                    .hover(fill)
                    .active(fill),
            )
            .bg(fill)
            .text_color(ink)
    } else {
        toggle.ghost()
    };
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
    .max_w(px(MODE_MAX))
    .into_any_element()
}

// One mode row, taken by a click or by Enter on the focused row.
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
    if risky {
        ask(weak, &name, &option_id, &value_id, chip, window, cx);
    } else {
        send(weak, &option_id, &value_id, cx);
        window.focus(chip, cx);
    }
}

pub(super) fn send(weak: &WeakEntity<ChatView>, option: &str, value: &str, cx: &mut App) {
    weak.update(cx, |this, cx| {
        this.choose(option.to_owned(), value.to_owned(), cx);
    })
    .ok();
}

// A mode that asks nothing is one click away from every other mode, so it asks once here. The
// dialog is modal and the row that opened it is gone, so every way out gives the keyboard back to
// the chip rather than leaving it on the unmounted row.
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
                send(&weak, &option, &value, cx);
                true
            })
            .on_close(move |_, window, cx| window.focus(&close_chip, cx))
    });
}

// One option value as the menu draws it: the name in the risk colour, a triangle beside a mode
// that asks nothing, and the agent's description under it in muted. The check on the value in
// force stays with each row, so the menu keeps it in the kit's slot.
pub(super) fn value_line(
    value: &ThreadOptionValue,
    risky: bool,
    mark: &str,
    cx: &App,
) -> gpui_kit::Div {
    let muted = cx.theme().muted_foreground;
    let color = if risky {
        cx.theme().warning
    } else {
        cx.theme().foreground
    };
    let mut line = h_flex().items_center().gap_1().child(
        div()
            .min_w_0()
            .overflow_hidden()
            .text_ellipsis()
            .whitespace_nowrap()
            .font_weight(FontWeight::MEDIUM)
            .text_color(color)
            .child(value.name.clone()),
    );
    if risky {
        line = line.child(
            div()
                .id(ElementId::Name(mark.to_owned().into()))
                .flex_none()
                .ui_observe_as(Facts::label("Risk", "asks nothing"))
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .xsmall()
                        .text_color(color),
                ),
        );
    }
    div().flex().flex_col().min_w_0().child(line).when_some(
        value.description.clone(),
        |row, description| {
            row.child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .type_caption(cx)
                    .text_color(muted)
                    .child(description),
            )
        },
    )
}

#[cfg(test)]
#[path = "mode_test.rs"]
mod tests;
