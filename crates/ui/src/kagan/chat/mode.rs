//! One chip per option the agent offers, and the menu that changes it.

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, ClickEvent, Context, ElementId, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, SharedString, Styled as _, WeakEntity, Window, div, px,
};
use kg_domain::{MODE_CATEGORY, ModeRisk, ThreadOption, ThreadOptionValue};

use super::ChatView;
use super::composer::Shown;
use crate::kagan::controls::control;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// A group longer than this opens the searchable overlay instead of a menu.
const SEARCH_FROM: usize = 8;

// The words agents give the two ends of one switch, checked on a value's id and its name.
const OFF_WORDS: [&str; 3] = ["off", "false", "disabled"];
const ON_WORDS: [&str; 3] = ["on", "true", "enabled"];

// The agent's own word for each option it offers, one chip each, in the order the session lists
// them: mode first, then model, then effort, then any other group. Each chip opens only its own
// group's menu, so mode, model and effort are three controls rather than three headings in one.
pub(super) fn chips(view: &ChatView, shown: &Shown, cx: &mut Context<ChatView>) -> Vec<AnyElement> {
    if !shown.chip() {
        return Vec::new();
    }
    let mut options: Vec<&ThreadOption> = view
        .transcript
        .options
        .iter()
        .filter(|option| option.current().is_some())
        .collect();
    options.sort_by_key(|option| rank(option));
    options
        .into_iter()
        .filter_map(|option| {
            let current = option.current()?.clone();
            let open = view
                .option_menu
                .as_ref()
                .is_some_and(|menu| menu.option.id == option.id);
            Some(chip(option, &current, open, cx))
        })
        .collect()
}

fn rank(option: &ThreadOption) -> u8 {
    match option.id.as_str() {
        MODE_CATEGORY => 0,
        "model" => 1,
        "thought_level" => 2,
        _ => 3,
    }
}

// The icon that stands for a group. The group's word is in the tooltip and the name, so a person
// who cannot see the icon still hears it.
fn icon(option: &ThreadOption) -> IconName {
    if option.is_mode() {
        IconName::Bot
    } else {
        match option.id.as_str() {
            "model" => IconName::Cpu,
            "thought_level" => IconName::Gauge,
            _ => IconName::SlidersHorizontal,
        }
    }
}

fn describe(option: &ThreadOption, current: &ThreadOptionValue) -> String {
    match (&current.description, &option.description) {
        (Some(description), _) | (None, Some(description)) => {
            format!("{}: {}. {description}", option.name, current.name)
        }
        (None, None) => format!("{}: {}", option.name, current.name),
    }
}

fn chip(
    option: &ThreadOption,
    current: &ThreadOptionValue,
    open: bool,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    if let Some(ends) = switch(option) {
        return switch_chip(option, current, &ends, cx);
    }
    value_chip(option, current, open, cx)
}

struct Ends<'a> {
    off: &'a ThreadOptionValue,
    on: &'a ThreadOptionValue,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Off,
    On,
}

fn switch(option: &ThreadOption) -> Option<Ends<'_>> {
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

fn value_chip(
    option: &ThreadOption,
    current: &ThreadOptionValue,
    open: bool,
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let risky = option.is_mode() && ModeRisk::of(&current.value, &current.name);
    let value = SharedString::from(current.name.clone());
    // The group's word is in the name, so `Auto` alone never has to be guessed at.
    let label = SharedString::from(format!("{}: {value}", option.name));
    let tooltip = describe(option, current);
    let id = format!("chat-option-{}", option.id);
    let button_id = format!("{id}-button");
    let muted = cx.theme().muted_foreground;
    let mut button = Button::new(SharedString::from(button_id))
        .small()
        .min_w_0()
        // A long value gives way to its own ellipsis instead of pushing Send out of the bar.
        .flex_shrink(1.)
        .accessibility_label(label.clone())
        .tooltip(tooltip)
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
    let option = option.clone();
    let weak = cx.weak_entity();
    let weak_menu = weak.clone();
    let facts = Facts {
        value: Some(value),
        ..Facts::button(label)
    };
    if option.values.len() >= SEARCH_FROM {
        // A group too long to read by eye opens the searchable overlay, anchored to its chip.
        let opened = option.clone();
        let weak_open = weak.clone();
        let weak_content = weak.clone();
        return control(
            ElementId::Name(id.clone().into()),
            facts,
            Popover::new(ElementId::Name(format!("chat-option-overlay-{id}").into()))
                .anchor(Anchor::BottomLeft)
                .appearance(false)
                .open(open)
                .on_open_change(move |open, window, cx| {
                    let opened = opened.clone();
                    _ = weak_open.update(cx, |this, cx| {
                        if *open {
                            this.open_option_menu(&opened, window, cx);
                        } else {
                            this.close_option_menu(window, cx);
                        }
                    });
                })
                .trigger(button)
                .content(move |_, _, cx| {
                    let card = weak_content
                        .update(cx, |this, cx| {
                            this.option_menu
                                .as_ref()
                                .map(|menu| super::option_menu::card(menu, &weak_content, cx))
                        })
                        .ok()
                        .flatten();
                    card.unwrap_or_else(|| div().into_any_element())
                }),
        )
        .min_w_0()
        .flex_shrink(1.)
        .into_any_element();
    }
    control(
        ElementId::Name(id.into()),
        facts,
        button
            .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                options_menu(menu, &option, &weak)
            })
            // One panel at a time: the menu takes the place of a list left open over the box.
            .on_open_change(move |open, _, cx| {
                if *open {
                    _ = weak_menu.update(cx, |this, cx| {
                        this.picker = None;
                        cx.notify();
                    });
                }
            }),
    )
    .min_w_0()
    .flex_shrink(1.)
    .into_any_element()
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
    cx: &mut Context<ChatView>,
) -> AnyElement {
    let live = current.value == ends.on.value;
    let risky = asks_first(option, ends.on);
    let (label, tooltip) = switch_text(option, current, live);
    let id = format!("chat-option-{}", option.id);
    let weak = cx.weak_entity();
    // A switch has no menu, so the tooltip says what the click does and the name says what it is.
    let (target, confirm) = match clicked(option, live, ends) {
        Click::Send(target) => (target, false),
        Click::Confirm(target) => (target, true),
    };
    let (target_value, target_name) = (target.value.clone(), target.name.clone());
    let option_id = option.id.clone();
    let flip = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
        if confirm {
            ask(&weak, &target_name, &option_id, &target_value, window, cx);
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
        .flex_shrink(1.)
        .accessibility_label(label.clone())
        .tooltip(tooltip)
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
    control(
        ElementId::Name(id.into()),
        Facts {
            value: Some(current.name.clone().into()),
            selected: Some(live),
            ..Facts::button(label)
        },
        toggle,
    )
    .min_w_0()
    .flex_shrink(1.)
    .into_any_element()
}

// The values of one group, with the agent's description under each and a check on the one in
// force. The chip already names the group, so the menu holds no heading.
fn options_menu(menu: PopupMenu, option: &ThreadOption, weak: &WeakEntity<ChatView>) -> PopupMenu {
    let mut menu = menu.scrollable(true).max_h(px(320.));
    for value in &option.values {
        let chosen = value.value == option.value;
        let id = format!("chat-option-{}-{}", option.id, value.value);
        let weak = weak.clone();
        let chosen_option = option.id.clone();
        let chosen_value = value.value.clone();
        let risky = option.is_mode() && ModeRisk::of(&value.value, &value.name);
        let name = value.name.clone();
        menu = menu.item(
            value_item(&id, value, chosen, risky).on_click(move |_, window, cx| {
                if risky {
                    ask(&weak, &name, &chosen_option, &chosen_value, window, cx);
                } else {
                    send(&weak, &chosen_option, &chosen_value, cx);
                }
            }),
        );
    }
    menu
}

fn send(weak: &WeakEntity<ChatView>, option: &str, value: &str, cx: &mut App) {
    weak.update(cx, |this, cx| {
        this.choose(option.to_owned(), value.to_owned(), cx);
    })
    .ok();
}

// A mode that asks nothing is one click away from every other mode, so it asks once here.
pub(super) fn ask(
    weak: &WeakEntity<ChatView>,
    name: &str,
    option: &str,
    value: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let weak = weak.clone();
    let (name, option, value) = (name.to_owned(), option.to_owned(), value.to_owned());
    window.open_alert_dialog(cx, move |dialog, _, cx| {
        let weak = weak.clone();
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
    });
}

fn value_item(id: &str, value: &ThreadOptionValue, chosen: bool, risky: bool) -> PopupMenuItem {
    let name = value.name.clone();
    let value = value.clone();
    let id = id.to_owned();
    let mark = format!("{id}-risk");
    PopupMenuItem::element(move |_, cx| {
        div()
            .id(ElementId::Name(id.clone().into()))
            .ui_observe_as(Facts {
                role: Role::MenuItem,
                selected: Some(chosen),
                ..Facts::button(name.clone())
            })
            .child(value_line(&value, risky, &mark, cx))
    })
    .checked(chosen)
}

// One option value as the menu and the overlay card both draw it: the name in the risk colour, a
// triangle beside a mode that asks nothing, and the agent's description under it in muted. The
// check on the value in force stays with each row, so the menu keeps it in the kit's slot.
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
    div()
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0()
        .child(line)
        .when_some(value.description.clone(), |row, description| {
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
        })
}

#[cfg(test)]
#[path = "mode_test.rs"]
mod tests;
