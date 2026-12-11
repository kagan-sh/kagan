use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, FocusHandle, Focusable as _, InteractiveElement as _, IntoElement,
    KeyBinding, KeyDownEvent, ParentElement as _, Role, StatefulInteractiveElement as _,
    Styled as _, WeakEntity, Window, actions, div, px,
};
use kg_core::Workspace;
use kg_domain::{InteractionOption, PendingInteraction, PendingInteractionId};

use super::Kagan;
use super::ask_form::{self, Draft};
use crate::design::choice::ChoiceExt as _;
use crate::theme::{SpaceStep, TypeScale as _, control_height, fixed, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

const OTHER: &str = "Other…";
const DRAWER_OTHER: &str = "Something else";

/// Where a question is drawn: the chat's dock, or a row on the drawer's sky.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Dock,
    Drawer,
}

pub(super) const CONTEXT: &str = "AskCard";
pub(super) const HEADER: &str = "AskHeader";

actions!(kagan, [CollapseAsk, ToggleAsk]);

pub(super) fn bindings() -> Vec<KeyBinding> {
    let mut keys = Vec::new();
    for context in [CONTEXT, HEADER] {
        keys.push(KeyBinding::new("escape", CollapseAsk, Some(context)));
    }
    keys.push(KeyBinding::new("enter", ToggleAsk, Some(HEADER)));
    keys.push(KeyBinding::new("space", ToggleAsk, Some(HEADER)));
    keys
}

pub(super) fn body_id(id: &str) -> String {
    format!("ask-body-{id}")
}

#[derive(Clone)]
struct Parts {
    id: String,
    ask: PendingInteractionId,
    body: FocusHandle,
    header: FocusHandle,
    cancel: FocusHandle,
    submit: FocusHandle,
    other: Option<FocusHandle>,
}

impl Parts {
    fn new(asked: &PendingInteraction, draft: &Draft, window: &mut Window, cx: &mut App) -> Self {
        let id = asked.id.0.clone();
        let stop = |key: String, window: &mut Window, cx: &mut App| {
            crate::kagan::tab_stop(window, cx, ElementId::Name(key.into()))
        };
        Self {
            body: stop(format!("ask-body-{id}"), window, cx),
            header: stop(format!("ask-header-{id}"), window, cx),
            cancel: stop(format!("ask-cancel-{id}"), window, cx),
            submit: stop(format!("ask-submit-{id}"), window, cx),
            other: draft
                .other
                .as_ref()
                .map(|input| input.focus_handle(cx).tab_stop(true)),
            ask: asked.id.clone(),
            id,
        }
    }
}

struct Moves {
    submit: Rc<dyn Fn(&mut App)>,
    cancel: Rc<dyn Fn(&mut App)>,
}

type Flip = Rc<dyn Fn(&mut Window, &mut App)>;

struct Spot<'a> {
    ask: &'a str,
    body: &'a FocusHandle,
}

struct Line<'a> {
    id: &'a str,
    label: &'a str,
    description: Option<&'a str>,
}

// The docked card: a question, its options, an Other row, and the two actions. It takes the
// prompt box's place, as a permission does, so the person answers instead of typing over it.
pub(super) fn card(
    asked: &PendingInteraction,
    draft: &Draft,
    collapsed: bool,
    kagan: &WeakEntity<Kagan>,
    place: Place,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let parts = Parts::new(asked, draft, window, cx);
    let rows = rows(asked, draft, &parts.body, place, cx);
    let extra = (asked
        .fields
        .as_ref()
        .is_some_and(|fields| !fields.is_empty()))
    .then(|| ask_form::fields(asked, draft, window, cx).into_any_element());
    let moves = Moves {
        submit: {
            let asked = asked.clone();
            Rc::new(move |cx: &mut App| send(&asked, cx))
        },
        cancel: {
            let asked = asked.clone();
            let failed = super::question::failed(kagan);
            Rc::new(move |cx: &mut App| dismiss(&asked, &failed, cx))
        },
    };
    let pieces = Pieces {
        parts,
        rows,
        extra,
        moves,
    };
    match place {
        Place::Dock => dock(asked, draft, collapsed, pieces, window, cx),
        Place::Drawer => drawer(asked, draft, pieces, cx),
    }
}

/// The parts a card has built before it picks its presentation.
struct Pieces {
    parts: Parts,
    rows: Vec<AnyElement>,
    extra: Option<AnyElement>,
    moves: Moves,
}

fn dock(
    asked: &PendingInteraction,
    draft: &Draft,
    collapsed: bool,
    pieces: Pieces,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let Pieces {
        parts,
        rows,
        extra,
        moves,
    } = pieces;
    let ready = ready_to_send(draft, cx);
    let reason = (!ready).then(|| hint(asked, draft, cx));
    let flip: Flip = {
        let parts = parts.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            if toggle(&parts.ask, cx) {
                window.focus(&parts.body, cx);
            }
        })
    };
    let keys = keyboard(asked, &parts, Place::Dock, None);
    v_flex()
        .id(ElementId::Name(format!("ask-card-{}", parts.id).into()))
        .track_focus(&parts.body)
        .tab_stop(true)
        .key_context(CONTEXT)
        .capture_key_down(keys)
        .on_action({
            let parts = parts.clone();
            move |_: &CollapseAsk, window, cx| {
                if collapse(&parts.ask, cx) {
                    window.focus(&parts.header, cx);
                }
            }
        })
        .on_action({
            let parts = parts.clone();
            move |_: &ToggleAsk, window, cx| {
                if toggle(&parts.ask, cx) {
                    window.focus(&parts.body, cx);
                }
            }
        })
        .w_full()
        .rounded(px(crate::theme::radius(cx)))
        .border_1()
        .border_color(if parts.body.is_focused(window) {
            cx.theme().ring
        } else {
            cx.theme().border
        })
        .bg(cx.theme().muted)
        .child(head(collapsed, &parts, &flip, cx))
        .when(!collapsed, |card| {
            card.child(body(asked, &parts, reason, rows, extra, moves, cx))
        })
        .ui_observe_as(Facts {
            focus: Some(parts.body.clone()),
            ..Facts::label("Question", asked.title.clone())
        })
        .into_any_element()
}

// The drawer draws the question straight on its sky: no frame, one caption, and the answer's
// footer under the options.
fn drawer(asked: &PendingInteraction, draft: &Draft, pieces: Pieces, cx: &mut App) -> AnyElement {
    let Pieces {
        parts,
        rows,
        extra,
        moves,
    } = pieces;
    let ready = ready_to_send(draft, cx);
    let hint = hint(asked, draft, cx);
    let keys = keyboard(asked, &parts, Place::Drawer, Some(moves.cancel.clone()));
    v_flex()
        .id(ElementId::Name(format!("ask-card-{}", parts.id).into()))
        .track_focus(&parts.body)
        .tab_stop(true)
        .key_context(CONTEXT)
        .capture_key_down(keys)
        .w_full()
        .py(px(space(SpaceStep::Md, cx)))
        .child(
            v_flex()
                .id(ElementId::Name(format!("ask-scroll-{}", parts.id).into()))
                .max_h(px(fixed::QUESTION_BODY))
                .overflow_y_scrollbar()
                .gap(px(fixed::GAP_TIGHT))
                .child(meta(asked, cx))
                .child(question(asked, Place::Drawer, cx))
                .children(rows)
                .children(extra),
        )
        .child(answer_row(&parts, hint, ready, moves, cx))
        .ui_observe_as(Facts {
            focus: Some(parts.body.clone()),
            ..Facts::label("Question", asked.title.clone())
        })
        .into_any_element()
}

fn meta(asked: &PendingInteraction, cx: &App) -> AnyElement {
    let (title, age) = caption_parts(asked, cx);
    let said = if title.is_empty() {
        age.clone()
    } else {
        format!("{title} · {age}")
    };
    div()
        .id(ElementId::Name(format!("ask-meta-{}", asked.id.0).into()))
        .ui_observe_as(Facts::label("Question", said))
        .w_full()
        .min_w_0()
        .px(px(space(SpaceStep::Sm, cx)))
        .type_caption(cx)
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(cx.theme().muted_foreground)
        .child(caption(title, age))
        .into_any_element()
}

// `<thread> · asked 2 min ago`; the title gives way first, the age never.
fn caption_parts(asked: &PendingInteraction, cx: &App) -> (String, String) {
    let title = Workspace::global(cx)
        .read(cx)
        .thread(&asked.thread_id)
        .map_or_default(|thread| thread.read(cx).record().title.clone());
    (title, asked_when(asked.created_at, super::activity::now()))
}

pub(super) fn caption(title: String, age: String) -> AnyElement {
    let mut row = h_flex().w_full().min_w_0().items_center();
    if !title.is_empty() {
        row = row
            .child(div().flex_1().min_w_0().text_ellipsis().child(title))
            .child(div().flex_none().child(" · "));
    }
    row.child(div().flex_none().child(age)).into_any_element()
}

fn answer_row(
    parts: &Parts,
    hint: &'static str,
    ready: bool,
    moves: Moves,
    cx: &App,
) -> AnyElement {
    let reason = (!ready).then_some(hint);
    h_flex()
        .pt(px(space(SpaceStep::Sm, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .child(
            div()
                .id(ElementId::Name(format!("ask-why-{}", parts.id).into()))
                .ui_observe_as(Facts::label("Why", hint.to_owned()))
                .flex_1()
                .min_w_0()
                .type_caption(cx)
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(cx.theme().muted_foreground)
                .child(hint),
        )
        .child(action(
            format!("ask-cancel-{}", parts.id),
            "Cancel",
            &parts.cancel,
            Kind::Secondary,
            None,
            moves.cancel,
            cx,
        ))
        .child(action(
            format!("ask-submit-{}", parts.id),
            "Answer",
            &parts.submit,
            if ready { Kind::Primary } else { Kind::Quiet },
            reason,
            moves.submit,
            cx,
        ))
        .into_any_element()
}

fn hint(asked: &PendingInteraction, draft: &Draft, cx: &App) -> &'static str {
    if draft.choice.is_none() {
        if asked.options.is_empty() {
            "Type your answer."
        } else {
            "Pick one."
        }
    } else if !ready_to_send(draft, cx) {
        "Type your answer."
    } else {
        "⏎ answers"
    }
}

// `asked 2 min ago`, at reading distance; a question has no reason to count seconds.
pub(super) fn asked_when(created_at: kg_domain::Timestamp, now: kg_domain::Timestamp) -> String {
    let minutes = (now.0 - created_at.0).max(0) / 60_000;
    match minutes {
        0 => "asked just now".to_owned(),
        1..=59 => format!("asked {minutes} min ago"),
        60..=1439 => format!("asked {} h ago", minutes / 60),
        _ => format!("asked {} d ago", minutes / 1440),
    }
}

fn head(collapsed: bool, parts: &Parts, flip: &Flip, cx: &App) -> AnyElement {
    let flip = flip.clone();
    h_flex()
        .id(ElementId::Name(
            format!("ask-header-row-{}", parts.id).into(),
        ))
        .h(px(control_height(cx)))
        .px(px(space(SpaceStep::Md, cx)))
        .gap(px(space(SpaceStep::Sm, cx)))
        .items_center()
        .track_focus(&parts.header)
        .tab_stop(true)
        .key_context(HEADER)
        .rounded(px(crate::theme::radius(cx)))
        .focus_visible(|row| row.border_1().border_color(cx.theme().ring))
        .on_click({
            let flip = flip.clone();
            move |_, window, cx| flip(window, cx)
        })
        .ui_observe_as(Facts {
            selected: Some(!collapsed),
            focus: Some(parts.header.clone()),
            ..Facts::button("Question")
        })
        .child(
            div()
                .size(px(fixed::CHOICE_DOT))
                .rounded_full()
                .bg(crate::theme::Tone::Needs.color(cx)),
        )
        .child(
            div()
                .type_caption(cx)
                .text_color(cx.theme().foreground)
                .child("Question"),
        )
        .child(div().flex_1())
        .child(
            Icon::new(if collapsed {
                IconName::ChevronDown
            } else {
                IconName::ChevronUp
            })
            .xsmall()
            .text_color(cx.theme().muted_foreground),
        )
        .into_any_element()
}

fn body(
    asked: &PendingInteraction,
    parts: &Parts,
    reason: Option<&'static str>,
    rows: Vec<AnyElement>,
    extra: Option<AnyElement>,
    moves: Moves,
    cx: &App,
) -> AnyElement {
    v_flex()
        .id(ElementId::Name(format!("ask-body-{}", parts.id).into()))
        .ui_container()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            v_flex()
                .id(ElementId::Name(format!("ask-scroll-{}", parts.id).into()))
                .max_h(px(fixed::QUESTION_BODY))
                .overflow_y_scrollbar()
                .px(px(space(SpaceStep::Md, cx)))
                .gap_1()
                .child(question(asked, Place::Dock, cx))
                .children(rows)
                .children(extra),
        )
        .child(
            v_flex()
                .px(px(space(SpaceStep::Md, cx)))
                .pb(px(space(SpaceStep::Md, cx)))
                .gap_1()
                .children(reason.map(|reason| why(asked, reason, cx)))
                .child(
                    h_flex()
                        .pt(px(space(SpaceStep::Sm, cx)))
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .items_center()
                        .child(action(
                            format!("ask-cancel-{}", parts.id),
                            "Cancel",
                            &parts.cancel,
                            Kind::Secondary,
                            None,
                            moves.cancel,
                            cx,
                        ))
                        .child(div().flex_1())
                        .child(action(
                            format!("ask-submit-{}", parts.id),
                            "Submit answer",
                            &parts.submit,
                            Kind::Primary,
                            reason,
                            moves.submit,
                            cx,
                        )),
                ),
        )
        .into_any_element()
}

fn question(asked: &PendingInteraction, place: Place, cx: &App) -> AnyElement {
    let size = match place {
        Place::Drawer => crate::theme::type_title(cx),
        Place::Dock => crate::theme::type_body(cx),
    };
    div()
        .id(ElementId::Name(
            format!("ask-question-{}", asked.id.0).into(),
        ))
        .ui_observe_as(Facts::label("Question", asked.title.clone()))
        .when(place == Place::Drawer, |title| {
            title
                .px(px(space(SpaceStep::Sm, cx)))
                .pt(px(space(SpaceStep::Xs, cx)))
                .pb(px(space(SpaceStep::Sm, cx)))
        })
        .when(place == Place::Dock, |title| {
            title.py(px(space(SpaceStep::Sm, cx)))
        })
        .w_full()
        .min_w_0()
        .text_size(px(size))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .text_color(cx.theme().foreground)
        .child(asked.title.clone())
        .into_any_element()
}

fn rows(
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
type Escape = Option<Rc<dyn Fn(&mut App)>>;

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
    match place {
        Place::Drawer => drawer_row(spot, chosen, line, number, pick, label, cx),
        Place::Dock => dock_row(spot, chosen, line, number, pick, label, cx),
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
) -> crate::ui_registry::Observed<gpui_kit::Stateful<gpui_kit::Div>> {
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

fn drawer_row(
    spot: &Spot,
    chosen: bool,
    line: &Line,
    number: usize,
    pick: Pick,
    label: AnyElement,
    cx: &mut App,
) -> AnyElement {
    let ink = cx.theme().foreground;
    let mark = div()
        .size(px(fixed::CHOICE_RADIO))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(if chosen {
            ink
        } else {
            cx.theme().muted_foreground
        })
        .children(chosen.then(|| {
            div()
                .size(px(fixed::CHOICE_DOT))
                .rounded_full()
                .bg(ink)
                .into_any_element()
        }));
    row_base(spot, chosen, line, pick, cx)
        // A long label or description wraps and the row grows with it, so no row covers the
        // question above it or the answer below. The mark and the key sit on the first line.
        .items_start()
        .min_h(px(if line.description.is_some() {
            crate::design::ROW_TWO_LINE
        } else {
            crate::design::ROW_ONE_LINE
        }))
        .when(chosen, |row| row.bg(cx.theme().secondary))
        .when(!chosen, |row| {
            row.hover(|row| row.bg(cx.theme().list_hover))
        })
        .child(div().mt(px(fixed::GAP_TIGHT)).child(mark))
        .child(label)
        .children((number <= 9).then(|| {
            div()
                .pt(px(fixed::GAP_TIGHT))
                .child(key_chip(spot.ask, number, cx))
        }))
        .into_any_element()
}

fn dock_row(
    spot: &Spot,
    chosen: bool,
    line: &Line,
    number: usize,
    pick: Pick,
    label: AnyElement,
    cx: &mut App,
) -> AnyElement {
    let ask = spot.ask;
    let id = line.id;
    let mark = crate::design::choice::slot(Some(if chosen {
        crate::design::choice::check(format!("ask-check-{ask}-{id}"), cx)
    } else {
        div()
            .size(px(fixed::CHOICE_RADIO))
            .rounded_full()
            .border_1()
            .border_color(cx.theme().muted_foreground)
            .into_any_element()
    }));
    let row = row_base(spot, chosen, line, pick, cx)
        .items_start()
        .py(px(space(SpaceStep::Xs, cx)))
        // The border is drawn at rest, transparent, so choosing a row never changes its height.
        .border_1()
        .border_color(cx.theme().transparent)
        .child(div().mt(px(fixed::GAP_TIGHT)).child(mark))
        .child(label)
        .child(
            div()
                .pt(px(fixed::GAP_TIGHT))
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(number.to_string()),
        );
    if chosen {
        row.chosen(cx).into_any_element()
    } else {
        row.hover(|row| row.bg(cx.theme().list_hover))
            .into_any_element()
    }
}

fn key_chip(ask: &str, number: usize, cx: &App) -> AnyElement {
    div()
        .id(ElementId::Name(format!("ask-key-{ask}-{number}").into()))
        .ui_container()
        .h(px(fixed::KEY_CHIP))
        .min_w(px(fixed::MARK_SLOT))
        .px(px(space(SpaceStep::Xs, cx)))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(crate::theme::radius(cx) / 2.))
        .border_1()
        .border_color(cx.theme().border)
        .type_caption(cx)
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(cx.theme().muted_foreground)
        .child(number.to_string())
        .into_any_element()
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

fn why(asked: &PendingInteraction, reason: &str, cx: &App) -> AnyElement {
    div()
        .id(ElementId::Name(format!("ask-why-{}", asked.id.0).into()))
        .ui_observe_as(Facts::label("Why", reason.to_owned()))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(reason.to_owned())
        .into_any_element()
}

#[derive(Clone, Copy)]
enum Kind {
    Primary,
    Secondary,
    Quiet,
}

fn ready_to_send(draft: &Draft, cx: &App) -> bool {
    draft.choice.as_ref().is_some_and(|choice| {
        choice != InteractionOption::OTHER || !ask_form::other_text(draft, cx).trim().is_empty()
    })
}

fn action(
    id: String,
    label: &str,
    focus: &FocusHandle,
    kind: Kind,
    reason: Option<&str>,
    on_click: Rc<dyn Fn(&mut App)>,
    cx: &App,
) -> AnyElement {
    let mut button = Button::new(ElementId::Name(format!("{id}-button").into()))
        .small()
        .label(label.to_owned())
        .track_focus(focus)
        .disabled(reason.is_some())
        .on_click(move |_, _, cx| on_click(cx));
    button = match kind {
        Kind::Primary => button
            .primary()
            .border_1()
            .border_color(cx.theme().transparent),
        Kind::Secondary => button.ghost(),
        Kind::Quiet => button
            .ghost()
            .border_1()
            .border_color(cx.theme().border)
            .text_color(crate::design::disabled_ink(cx)),
    };
    if let Some(reason) = reason {
        button = button.tooltip(reason.to_owned());
    }
    super::controls::reported(
        id,
        Facts {
            disabled: reason.is_some(),
            focus: Some(focus.clone()),
            ..Facts::button(label.to_owned())
        },
        button,
    )
    .into_any_element()
}

fn keyboard(
    asked: &PendingInteraction,
    parts: &Parts,
    place: Place,
    escape: Escape,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static + use<> {
    let choices: Vec<String> = asked
        .options
        .iter()
        .map(|option| option.id.clone())
        .chain(asked.other.then(|| InteractionOption::OTHER.to_owned()))
        .collect();
    let asked = asked.clone();
    let body = parts.body.clone();
    let cancel = parts.cancel.clone();
    let submit = parts.submit.clone();
    let other = parts.other.clone();
    move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let plain = !(modifiers.platform || modifiers.alt || modifiers.control || modifiers.shift);
        if place == Place::Drawer
            && plain
            && key == "escape"
            && let Some(cancel) = escape.as_ref()
        {
            cancel(cx);
            cx.stop_propagation();
            return;
        }
        if other.as_ref().is_some_and(|focus| focus.is_focused(window)) {
            // The field takes the typing; Enter is its submit, because it holds one line.
            if plain && key == "enter" {
                send(&asked, cx);
            }
            return;
        }
        if cancel.is_focused(window) || submit.is_focused(window) {
            return;
        }
        if !plain {
            return;
        }
        match key {
            "escape" => {}
            "enter" => send(&asked, cx),
            "up" | "down" => {
                let current = picked(&asked.id, cx);
                let at = current.and_then(|choice| choices.iter().position(|id| id == &choice));
                let next = match (key, at) {
                    ("up", None) => choices.len().checked_sub(1),
                    ("up", Some(0)) => None,
                    ("up", Some(at)) => Some(at - 1),
                    ("down", None) => (!choices.is_empty()).then_some(0),
                    ("down", Some(at)) => (at + 1 < choices.len()).then_some(at + 1),
                    _ => None,
                };
                if let Some(next) = next
                    && let Some(choice) = choices.get(next)
                {
                    choose(&asked.id, choice, &body, window, cx);
                }
            }
            digit => {
                if let Ok(number) = digit.parse::<usize>()
                    && (1..=choices.len()).contains(&number)
                    && let Some(choice) = choices.get(number - 1)
                {
                    choose(&asked.id, choice, &body, window, cx);
                }
            }
        }
    }
}

fn picked(id: &PendingInteractionId, cx: &App) -> Option<String> {
    ask_form::global(cx).read(cx).drafts.get(id)?.choice.clone()
}

fn choose(
    id: &PendingInteractionId,
    choice: &str,
    body: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    let asks = ask_form::global(cx);
    let target = asks.update(cx, |asks, cx| {
        let draft = asks.drafts.get_mut(id)?;
        draft.clear_errors();
        draft.choice = Some(choice.to_owned());
        let focus = if choice == InteractionOption::OTHER {
            draft
                .other
                .as_ref()
                .map(|input| input.focus_handle(cx).tab_stop(true))
        } else {
            None
        };
        cx.notify();
        focus
    });
    let target = target.unwrap_or_else(|| body.clone());
    window.defer(cx, move |window, cx| window.focus(&target, cx));
}

fn collapse(id: &PendingInteractionId, cx: &mut App) -> bool {
    ask_form::global(cx).update(cx, |asks, cx| {
        let collapsed = asks.collapsed.insert(id.clone());
        if collapsed {
            cx.notify();
        }
        collapsed
    })
}

fn toggle(id: &PendingInteractionId, cx: &mut App) -> bool {
    ask_form::global(cx).update(cx, |asks, cx| {
        let open = if asks.collapsed.remove(id) {
            true
        } else {
            asks.collapsed.insert(id.clone());
            false
        };
        cx.notify();
        open
    })
}

fn send(asked: &PendingInteraction, cx: &mut App) {
    let draft = ask_form::global(cx).read(cx).drafts.get(&asked.id).cloned();
    let Some(draft) = draft else {
        return;
    };
    let Some(choice) = draft.choice.clone() else {
        return;
    };
    if !ready_to_send(&draft, cx) {
        return;
    }
    ask_form::answer_with_fields(&asked.thread_id, asked, choice, &draft, cx);
}

fn dismiss(asked: &PendingInteraction, failed: &super::question::Failed, cx: &mut App) {
    let cancelled = Workspace::cancel_question(&asked.thread_id, asked.id.clone(), cx);
    let failed = Rc::clone(failed);
    cx.spawn(async move |cx| {
        if let Err(error) = cancelled.await {
            cx.update(|cx| failed(cx, format!("Could not cancel: {error}")));
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::asked_when;
    use kg_domain::Timestamp;

    fn said(minutes: i64) -> String {
        asked_when(Timestamp(0), Timestamp(minutes * 60_000))
    }

    #[test]
    fn a_question_says_when_it_was_asked_in_words() {
        assert_eq!(said(0), "asked just now");
        assert_eq!(said(1), "asked 1 min ago");
        assert_eq!(said(59), "asked 59 min ago");
        assert_eq!(said(60), "asked 1 h ago");
        assert_eq!(said(24 * 60), "asked 1 d ago");
    }
}
