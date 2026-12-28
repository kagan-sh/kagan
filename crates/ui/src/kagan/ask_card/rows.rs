use super::answer::choose;
use crate::design::Keycap;
use crate::design::choice::ChoiceExt as _;
use crate::kagan::ask_form::Draft;
use crate::theme::{SpaceStep, TypeScale as _, fixed, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{InteractionOption, PendingInteraction, PendingInteractionId};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::input::Input;
use kg_kit::component::{h_flex, v_flex};
use std::rc::Rc;

const OTHER: &str = "Other…";
const DRAWER_OTHER: &str = "Something else";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Dock,
    Drawer,
}

struct Spot<'a> {
    ask: &'a str,
    body: &'a FocusHandle,
}

struct Line<'a> {
    id: &'a str,
    label: &'a str,
    description: Option<&'a str>,
}

pub(super) fn rows(
    asked: &PendingInteraction,
    draft: &Draft,
    body: &FocusHandle,
    place: Place,
    cx: &mut App,
) -> Vec<AnyElement> {
    let spot = Spot {
        ask: &asked.id.0,
        body,
    };
    let mut rows: Vec<AnyElement> = asked
        .options
        .iter()
        .enumerate()
        .map(|(at, option)| {
            row(
                &spot,
                draft.choice.as_deref() == Some(option.id.as_str()),
                &Line {
                    id: &option.id,
                    label: &option.label,
                    description: option.description.as_deref(),
                },
                at + 1,
                place,
                cx,
            )
        })
        .collect();
    if asked.other {
        rows.push(row(
            &spot,
            draft.choice.as_deref() == Some(InteractionOption::OTHER),
            &Line {
                id: InteractionOption::OTHER,
                label: match place {
                    Place::Drawer => DRAWER_OTHER,
                    Place::Dock => OTHER,
                },
                description: None,
            },
            asked.options.len() + 1,
            place,
            cx,
        ));
        if draft.choice.as_deref() == Some(InteractionOption::OTHER) {
            rows.push(other_field(asked, draft, cx));
        }
    }
    rows
}

type Pick = Rc<dyn Fn(&mut Window, &mut App)>;
pub(super) type Escape = Option<Rc<dyn Fn(&crate::kagan::PersonAction, &mut App)>>;

fn row(
    spot: &Spot,
    chosen: bool,
    line: &Line,
    number: usize,
    place: Place,
    cx: &mut App,
) -> AnyElement {
    let pick: Pick = {
        let ask = spot.ask.to_owned();
        let id = line.id.to_owned();
        let body = spot.body.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            choose(&PendingInteractionId(ask.clone()), &id, &body, window, cx);
        })
    };
    let label = option_label(line, spot.ask, cx);
    let ink = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let circle = |color| {
        div()
            .size(px(fixed::CHOICE_RADIO))
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(color)
    };
    let mark = match place {
        Place::Drawer => circle(if chosen { ink } else { muted })
            .children(chosen.then(|| {
                div()
                    .size(px(fixed::CHOICE_DOT))
                    .rounded_full()
                    .bg(ink)
                    .into_any_element()
            }))
            .into_any_element(),
        Place::Dock => crate::design::choice::slot(Some(if chosen {
            crate::design::choice::check(format!("ask-check-{}-{}", spot.ask, line.id), cx)
        } else {
            circle(muted).into_any_element()
        }))
        .into_any_element(),
    };
    let badge = match place {
        Place::Drawer => (number <= 9).then(|| {
            div()
                .pt(px(fixed::GAP_TIGHT))
                .child(Keycap::unset(
                    format!("ask-key-{}-{number}", spot.ask),
                    number.to_string(),
                ))
                .into_any_element()
        }),
        Place::Dock => (number <= 9).then(|| {
            div()
                .pt(px(fixed::GAP_TIGHT))
                .type_caption(cx)
                .text_color(muted)
                .child(number.to_string())
                .into_any_element()
        }),
    };
    let row = row_base(spot, chosen, line, pick, cx)
        .items_start()
        .child(div().mt(px(fixed::GAP_TIGHT)).child(mark))
        .child(label)
        .children(badge);
    match place {
        Place::Drawer => row
            .min_h(px(if line.description.is_some() {
                crate::design::ROW_TWO_LINE
            } else {
                crate::design::ROW_ONE_LINE
            }))
            .when(chosen, |row| row.bg(cx.theme().secondary))
            .when(!chosen, |row| {
                row.hover(|row| row.bg(cx.theme().list_hover))
            })
            .into_any_element(),
        Place::Dock => {
            let row = row
                .py(px(space(SpaceStep::Xs, cx)))
                .border_1()
                .border_color(cx.theme().transparent);
            if chosen {
                row.chosen(cx).into_any_element()
            } else {
                row.hover(|row| row.bg(cx.theme().list_hover))
                    .into_any_element()
            }
        }
    }
}

fn option_label(line: &Line, ask: &str, cx: &App) -> AnyElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap(px(fixed::GAP_TIGHT))
        .child(
            div()
                .text_size(px(crate::theme::type_body(cx)))
                .text_color(cx.theme().foreground)
                .child(line.label.to_owned()),
        )
        .children(line.description.map(|description| {
            div()
                .id(ElementId::Name(
                    format!("ask-option-detail-{ask}-{}", line.id).into(),
                ))
                .ui_observe_as(Facts::label("Description", description.to_owned()))
                .w_full()
                .min_w_0()
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(description.to_owned())
        }))
        .into_any_element()
}

fn row_base(
    spot: &Spot,
    chosen: bool,
    line: &Line,
    pick: Pick,
    cx: &mut App,
) -> crate::ui_registry::Observed<gpui::Stateful<gpui::Div>> {
    h_flex()
        .id(ElementId::Name(
            format!("ask-option-{}-{}", spot.ask, line.id).into(),
        ))
        .w_full()
        .min_w_0()
        .gap(px(space(SpaceStep::Sm, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .rounded(cx.theme().radius)
        .on_click(move |_, window, cx| pick(window, cx))
        .ui_observe_as(Facts {
            role: Role::RadioButton,
            selected: Some(chosen),
            ..Facts::button(line.label.to_owned())
        })
}

fn other_field(asked: &PendingInteraction, draft: &Draft, cx: &mut App) -> AnyElement {
    let Some(input) = draft.other.as_ref() else {
        return div().into_any_element();
    };
    let focus = input.focus_handle(cx).tab_stop(true);
    div()
        .id(ElementId::Name(
            format!("ask-other-field-{}", asked.id.0).into(),
        ))
        .ui_container()
        .w_full()
        .pl(px(space(SpaceStep::Xl, cx)))
        .pr(px(space(SpaceStep::Sm, cx)))
        .pb(px(space(SpaceStep::Sm, cx)))
        .child(
            div()
                .id(ElementId::Name(format!("ask-other-{}", asked.id.0).into()))
                .track_focus(&focus)
                .ui_observe_as(Facts::input("Other", input, cx))
                .child(
                    Input::new(input)
                        .text_size(px(crate::theme::type_body(cx)))
                        .into_any_element(),
                ),
        )
        .into_any_element()
}
