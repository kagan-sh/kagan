use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, ElementId, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, Window, div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::input::Input;
use kg_kit::component::menu::{DropdownMenu as _, PopupMenu};
use kg_kit::component::{FocusableExt as _, h_flex};

use super::doors::{bracket, word};
use crate::design::{almanac, quiet};
use crate::kagan::automations::draft::state::{Draft, Kind, Picked};
use crate::kagan::automations::state::Page;
use crate::kagan::controls::choice_item;
use crate::theme::{control_height, mono_font};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The spans a minutes menu offers: a quarter hour to a day, in minutes.
const MINUTE_PRESETS: [u16; 13] = [5, 10, 15, 20, 30, 45, 60, 120, 180, 240, 360, 720, 1440];

pub(super) fn kind_bracket(edit: &Draft, kind: Kind, cx: &mut Context<Page>) -> AnyElement {
    let page = cx.entity().downgrade();
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        Kind::ALL.into_iter().fold(menu, |menu, choice| {
            let page = page.clone();
            menu.item(
                choice_item(
                    format!("automation-when-{}", choice.menu()),
                    choice.menu().to_owned(),
                    choice == kind,
                )
                .on_click(move |_, window, cx| {
                    _ = page.update(cx, |page, cx| {
                        if let Some(open) = &mut page.open {
                            open.edit.set_kind(choice, window, cx);
                        }
                        cx.notify();
                    });
                }),
            )
        })
    };
    bracket(
        "automation-when-kind",
        kind.words().0,
        "When it runs",
        kind.menu().to_owned(),
        &edit.kind_focus,
        menu,
        cx,
    )
}

pub(super) fn time_controls(
    edit: &Draft,
    kind: Kind,
    window: &Window,
    cx: &mut Context<Page>,
) -> AnyElement {
    match kind {
        Kind::Daily | Kind::Weekdays => clock_pickers(edit, cx),
        Kind::Every | Kind::Once => minutes_picker(edit, cx),
        Kind::Cron => cron_input(edit, window, cx),
    }
}

fn cron_input(edit: &Draft, window: &Window, cx: &mut Context<Page>) -> AnyElement {
    let state = &edit.value;
    let focused = state.focus_handle(cx).is_focused(window);
    let ring = cx.theme().ring;
    let input = Input::new(state)
        .id(ElementId::Name("automation-when-input".into()))
        .bordered(false)
        .focus_ring(false)
        .bg(cx.theme().background)
        .text_size(px(crate::theme::type_body(cx)))
        .font(mono_font(cx))
        .w(px(almanac::CRON))
        .h(px(control_height(cx)));
    div()
        .id("automation-when")
        .ui_observe_as(Facts::input("When it runs", state, cx))
        .w(px(almanac::CRON))
        .h(px(control_height(cx)))
        .flex_shrink_0()
        .overflow_hidden()
        .when(focused, gpui::Styled::border_b_2)
        .when(!focused, gpui::Styled::border_b_1)
        .border_color(if focused {
            ring
        } else {
            cx.theme().muted_foreground
        })
        .child(input.h_full())
        .into_any_element()
}

fn clock_pickers(edit: &Draft, cx: &mut Context<Page>) -> AnyElement {
    let hour = clock_menu(edit, cx, ClockPart::Hour);
    let minute = clock_menu(edit, cx, ClockPart::Minute);
    h_flex()
        .items_center()
        .gap_0()
        .child(hour)
        .child(word(":", crate::theme::type_body(cx), cx))
        .child(minute)
        .into_any_element()
}

#[derive(Clone, Copy)]
enum ClockPart {
    Hour,
    Minute,
}

impl ClockPart {
    fn id(self) -> &'static str {
        match self {
            Self::Hour => "automation-hour",
            Self::Minute => "automation-minute",
        }
    }

    fn range(self) -> std::ops::Range<u8> {
        match self {
            Self::Hour => 0..24,
            Self::Minute => 0..60,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Hour => "Hour",
            Self::Minute => "Minute",
        }
    }

    fn picked(self, value: u8) -> Picked {
        match self {
            Self::Hour => Picked::Hour(value),
            Self::Minute => Picked::Minute(value),
        }
    }
}

fn clock_menu(edit: &Draft, cx: &mut Context<Page>, part: ClockPart) -> AnyElement {
    let id = part.id();
    let (hour, minute) = edit.held(cx);
    let current = match part {
        ClockPart::Hour => hour,
        ClockPart::Minute => minute,
    };
    let page = cx.entity().downgrade();
    let label = current.map_or("--".to_owned(), |current| format!("{current:02}"));
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        part.range().fold(menu.scrollable(true), |menu, value| {
            let page = page.clone();
            let picked = part.picked(value);
            menu.item(
                choice_item(
                    format!("{id}-{value:02}"),
                    format!("{value:02}"),
                    Some(value) == current,
                )
                .on_click(move |_, window, cx| {
                    _ = page.update(cx, |page, cx| {
                        if let Some(open) = &mut page.open {
                            open.edit.pick_clock(picked, window, cx);
                        }
                        cx.notify();
                    });
                }),
            )
        })
    };
    let focus = match part {
        ClockPart::Hour => edit.hour_focus.clone(),
        ClockPart::Minute => edit.minute_focus.clone(),
    };
    let width = match part {
        ClockPart::Hour => almanac::CLOCK,
        ClockPart::Minute => almanac::MINUTES,
    };
    let trigger = quiet(label.clone(), &focus, cx)
        .h(px(control_height(cx)))
        .w(px(width))
        .tooltip(part.name())
        .dropdown_menu(menu);
    div()
        .id(id)
        .ui_report_as(Facts {
            value: Some(label.into()),
            focus: Some(focus),
            ..Facts::button(part.name())
        })
        .child(trigger)
        .into_any_element()
}

fn minutes_picker(edit: &Draft, cx: &mut Context<Page>) -> AnyElement {
    let current = edit.minutes(cx);
    let page = cx.entity().downgrade();
    let mut spans: Vec<u16> = MINUTE_PRESETS.to_vec();
    if let Some(current) = current
        && let Err(index) = spans.binary_search(&current)
    {
        spans.insert(index, current);
    }
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        spans.iter().fold(menu.scrollable(true), |menu, &span| {
            let page = page.clone();
            menu.item(
                choice_item(
                    format!("automation-minutes-{span}"),
                    format!("{span} minutes"),
                    Some(span) == current,
                )
                .on_click(move |_, window, cx| {
                    _ = page.update(cx, |page, cx| {
                        if let Some(open) = &mut page.open {
                            open.edit.set_minutes(span, window, cx);
                        }
                        cx.notify();
                    });
                }),
            )
        })
    };
    let focus = edit.minutes_focus.clone();
    let label = current.map_or("--".to_owned(), |current| format!("{current} minutes"));
    let trigger = quiet(label.clone(), &focus, cx)
        .h(px(control_height(cx)))
        .tooltip("Minutes")
        .dropdown_menu(menu);
    div()
        .id("automation-minutes")
        .ui_report_as(Facts {
            value: Some(label.into()),
            focus: Some(focus),
            ..Facts::button("Minutes")
        })
        .child(trigger)
        .into_any_element()
}
