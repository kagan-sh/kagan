//! The When field: the repeat, and the time's own controls, typed. A day is an hour menu and a minute
//! menu, an interval is a menu of spans, and only a cron expression keeps a text field.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::{FocusableExt as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Styled as _, Window, div, px,
};
use kg_domain::Clock;

use super::Page;
use super::draft::Draft;
use super::sentence::{bracket, quiet, word};
use super::words::Kind;
use crate::design::almanac;
use crate::kagan::controls::choice_item;
use crate::theme::{control_height, mono_font};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

// The spans a minutes menu offers: a quarter hour to a day, in minutes.
const MINUTE_PRESETS: [u16; 13] = [5, 10, 15, 20, 30, 45, 60, 120, 180, 240, 360, 720, 1440];

/// What the schedule's bracket calls itself: the words its kind puts before the value.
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
        &edit.kind_focus(),
        menu,
        cx,
    )
}

/// The time's own controls, typed: a clock for a day or weekday, a minutes menu for an interval
/// or a one-time delay, and the one text field a cron expression needs.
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

/// A cron expression, typed: the one free text the time takes, because an expression is text.
fn cron_input(edit: &Draft, window: &Window, cx: &mut Context<Page>) -> AnyElement {
    let state = edit.value();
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
        .when(focused, gpui_kit::Styled::border_b_2)
        .when(!focused, gpui_kit::Styled::border_b_1)
        .border_color(if focused {
            ring
        } else {
            cx.theme().muted_foreground
        })
        .child(input.h_full())
        .into_any_element()
}

/// The hour and the minute, each a menu of its own range, so the time cannot be typed wrong.
fn clock_pickers(edit: &Draft, cx: &mut Context<Page>) -> AnyElement {
    let clock = edit.clock(cx);
    let hour = clock_menu(edit, cx, ClockPart::Hour, clock);
    let minute = clock_menu(edit, cx, ClockPart::Minute, clock);
    h_flex()
        .items_center()
        .gap_0()
        .child(hour)
        .child(word(":", crate::theme::type_body(cx), cx))
        .child(minute)
        .into_any_element()
}

/// Which part of the clock a menu sets: the hour or the minute.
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

    fn current(self, clock: Clock) -> u8 {
        match self {
            Self::Hour => clock.hour,
            Self::Minute => clock.minute,
        }
    }

    fn with(self, clock: Clock, value: u8) -> Clock {
        match self {
            Self::Hour => Clock {
                hour: value,
                minute: clock.minute,
            },
            Self::Minute => Clock {
                hour: clock.hour,
                minute: value,
            },
        }
    }
}

/// One part's menu. A part that is not picked yet says `--`, and picking it starts from 09:00.
fn clock_menu(
    edit: &Draft,
    cx: &mut Context<Page>,
    part: ClockPart,
    clock: Option<Clock>,
) -> AnyElement {
    let id = part.id();
    let current = clock.map(|clock| part.current(clock));
    let base = clock.unwrap_or(Clock { hour: 9, minute: 0 });
    let page = cx.entity().downgrade();
    let label = current.map_or("--".to_owned(), |current| format!("{current:02}"));
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        part.range().fold(menu.scrollable(true), |menu, value| {
            let page = page.clone();
            let chosen = part.with(base, value);
            menu.item(
                choice_item(
                    format!("{id}-{value:02}"),
                    format!("{value:02}"),
                    Some(value) == current,
                )
                .on_click(move |_, window, cx| {
                    _ = page.update(cx, |page, cx| {
                        if let Some(open) = &mut page.open {
                            open.edit.set_clock(chosen, window, cx);
                        }
                        cx.notify();
                    });
                }),
            )
        })
    };
    let focus = match part {
        ClockPart::Hour => edit.hour_focus(),
        ClockPart::Minute => edit.minute_focus(),
    };
    let width = match part {
        ClockPart::Hour => almanac::CLOCK,
        ClockPart::Minute => almanac::MINUTES,
    };
    let trigger = quiet(label.clone(), &focus, cx)
        .h(px(control_height(cx)))
        .w(px(width))
        .tooltip(id)
        .dropdown_menu(menu);
    div()
        .id(id)
        .ui_report_as(Facts {
            value: Some(label.into()),
            focus: Some(focus),
            ..Facts::button(id)
        })
        .child(trigger)
        .into_any_element()
}

/// Every N minutes, or once in N minutes: a menu of common spans, and the stored one when it is
/// not among them, so an edit that leaves the time alone keeps its instant.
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
    let focus = edit.minutes_focus();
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
