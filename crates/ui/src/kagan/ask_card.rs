mod answer;
mod rows;

use answer::{choose, collapse, dismiss, picked, ready_to_send, send, toggle};
use rows::{Escape, Place, rows};
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, Focusable as _, InteractiveElement as _, IntoElement,
    KeyBinding, KeyDownEvent, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, actions, div, px,
};
use kg_domain::{InteractionOption, PendingInteraction, PendingInteractionId, ThreadId};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::scroll::ScrollableElement as _;
use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;

use super::Kagan;
use super::ask_form::{self, Draft};
use super::question::{CardStyle, Failed, card_chrome, number_key};
use crate::kagan::chat::view::{ChatRequest, ChatView};
use crate::theme::{SpaceStep, TypeScale as _, control_height, fixed, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

#[derive(Clone, Copy)]
pub(super) enum Host<'a> {
    Chat(&'a WeakEntity<ChatView>),
    Window(&'a WeakEntity<Kagan>),
}

impl Host<'_> {
    fn place(self) -> Place {
        match self {
            Self::Chat(_) => Place::Dock,
            Self::Window(_) => Place::Drawer,
        }
    }

    fn failed(self) -> Failed {
        match self {
            Self::Chat(chat) => {
                let chat = chat.clone();
                Rc::new(move |cx, text| {
                    _ = chat.update(cx, |_, cx| cx.emit(ChatRequest::Note(text)));
                })
            }
            Self::Window(kagan) => super::question::failed(kagan),
        }
    }
}

pub(super) const CONTEXT: &str = "AskCard";
pub(super) const HEADER: &str = "AskHeader";

actions!(kagan, [CollapseAsk, ToggleAsk]);

pub(super) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("escape", CollapseAsk, Some(CONTEXT)),
        KeyBinding::new("escape", CollapseAsk, Some(HEADER)),
        KeyBinding::new("enter", ToggleAsk, Some(HEADER)),
        KeyBinding::new("space", ToggleAsk, Some(HEADER)),
    ]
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
            crate::design::tab_stop(window, cx, ElementId::Name(key.into()))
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

type PersonClick = Rc<dyn Fn(crate::kagan::PersonAction, &mut App)>;

struct Moves {
    submit: PersonClick,
    cancel: PersonClick,
}

type Flip = Rc<dyn Fn(&mut Window, &mut App)>;

// The docked card: a question, its options, an Other row, and the two actions. It takes the
// prompt box's place, as a permission does, so the person answers instead of typing over it.
pub(super) fn card(
    asked: &PendingInteraction,
    draft: &Draft,
    collapsed: bool,
    host: Host<'_>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let place = host.place();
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
            Rc::new(move |action, cx: &mut App| send(&asked, action, cx))
        },
        cancel: {
            let asked = asked.clone();
            let failed = host.failed();
            Rc::new(move |action, cx: &mut App| dismiss(&asked, &failed, action, cx))
        },
    };
    let ready = ready_to_send(draft, cx);
    let hint_text = hint(asked, draft, cx);
    let style = match place {
        Place::Dock => CardStyle::Dock {
            focused: parts.body.is_focused(window),
        },
        Place::Drawer => CardStyle::Drawer,
    };
    let escape = (place == Place::Drawer).then(|| moves.cancel.clone());
    let keys = keyboard(asked, &parts, place, escape);
    let mut card = card_chrome(
        ElementId::Name(format!("ask-card-{}", parts.id).into()),
        style,
        cx,
    )
    .track_focus(&parts.body)
    .tab_stop(true)
    .key_context(CONTEXT)
    .capture_key_down(keys);
    card = match host {
        Host::Chat(_) => {
            let reason = (!ready).then_some(hint_text);
            let flip: Flip = {
                let parts = parts.clone();
                Rc::new(move |window: &mut Window, cx: &mut App| {
                    if toggle(&parts.ask, cx) {
                        window.focus(&parts.body, cx);
                    }
                })
            };
            let (p1, p2) = (parts.clone(), parts.clone());
            card.on_action(move |_: &CollapseAsk, window, cx| {
                if collapse(&p1.ask, cx) {
                    window.focus(&p1.header, cx);
                }
            })
            .on_action(move |_: &ToggleAsk, window, cx| {
                if toggle(&p2.ask, cx) {
                    window.focus(&p2.body, cx);
                }
            })
            .child(head(collapsed, &parts, &flip, cx))
            .when(!collapsed, |card| {
                card.child(body(asked, &parts, reason, rows, extra, moves, cx))
            })
        }
        Host::Window(kagan) => card
            .child(
                v_flex()
                    .id(ElementId::Name(format!("ask-scroll-{}", parts.id).into()))
                    .max_h(px(fixed::QUESTION_BODY))
                    .overflow_y_scrollbar()
                    .gap(px(fixed::GAP_TIGHT))
                    .child(meta(asked, kagan, cx))
                    .child(question(asked, Place::Drawer, cx))
                    .children(rows)
                    .children(extra),
            )
            .child(answer_row(&parts, hint_text, ready, moves, cx)),
    };
    card.ui_observe_as(Facts {
        focus: Some(parts.body.clone()),
        ..Facts::label("Question", asked.title.clone())
    })
    .into_any_element()
}

fn meta(asked: &PendingInteraction, kagan: &WeakEntity<Kagan>, cx: &App) -> AnyElement {
    let (title, age) = caption_parts(asked, cx);
    let said = if title.is_empty() {
        age.clone()
    } else {
        format!("{title} · {age}")
    };
    let caption = if title.is_empty() {
        div().flex_none().child(age).into_any_element()
    } else {
        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(thread_link(
                        format!("ask-thread-{}", asked.id.0),
                        &asked.thread_id,
                        title,
                        kagan,
                    )),
            )
            .child(div().flex_none().child(" · "))
            .child(div().flex_none().child(age))
            .into_any_element()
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
        .child(caption)
        .into_any_element()
}

// `<thread> · asked 2 min ago`; the title gives way first, the age never.
fn caption_parts(asked: &PendingInteraction, cx: &App) -> (String, String) {
    let title = crate::HostClient::global(cx)
        .thread(&asked.thread_id, cx)
        .map_or_default(|thread| thread.title);
    (title, asked_when(asked.created_at, super::activity::now()))
}

pub(super) fn thread_link(
    id: String,
    thread_id: &ThreadId,
    title: String,
    kagan: &WeakEntity<Kagan>,
) -> AnyElement {
    let tip = title.clone();
    let jump = thread_id.clone();
    let kagan = kagan.clone();
    crate::design::Button::link(id, title)
        .tooltip(tip)
        .height(crate::design::Height::Row)
        .on_click(move |_, window, cx| {
            _ = kagan.update(cx, |kagan, cx| {
                kagan.select(jump.clone(), window, cx);
            });
        })
        .into_any_element()
}

fn footer_actions(
    parts: &Parts,
    submit_label: &str,
    submit_kind: Kind,
    reason: Option<&str>,
    moves: Moves,
) -> (AnyElement, AnyElement) {
    (
        action(
            format!("ask-cancel-{}", parts.id),
            "Cancel",
            &parts.cancel,
            Kind::Secondary,
            None,
            moves.cancel,
        ),
        action(
            format!("ask-submit-{}", parts.id),
            submit_label,
            &parts.submit,
            submit_kind,
            reason,
            moves.submit,
        ),
    )
}

fn answer_row(
    parts: &Parts,
    hint: &'static str,
    ready: bool,
    moves: Moves,
    cx: &App,
) -> AnyElement {
    let (cancel, submit) = footer_actions(
        parts,
        "Answer",
        if ready { Kind::Primary } else { Kind::Quiet },
        (!ready).then_some(hint),
        moves,
    );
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
        .child(cancel)
        .child(submit)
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
    let (cancel, submit) = footer_actions(parts, "Submit answer", Kind::Primary, reason, moves);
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
                .gap(px(space(SpaceStep::Xs, cx)))
                .child(question(asked, Place::Dock, cx))
                .children(rows)
                .children(extra),
        )
        .child(
            v_flex()
                .px(px(space(SpaceStep::Md, cx)))
                .pb(px(space(SpaceStep::Md, cx)))
                .gap(px(space(SpaceStep::Xs, cx)))
                .children(reason.map(|reason| why(asked, reason, cx)))
                .child(
                    h_flex()
                        .pt(px(space(SpaceStep::Sm, cx)))
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .items_center()
                        .child(cancel)
                        .child(div().flex_1())
                        .child(submit),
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
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(cx.theme().foreground)
        .child(asked.title.clone())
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

fn action(
    id: String,
    label: &str,
    focus: &FocusHandle,
    kind: Kind,
    reason: Option<&str>,
    on_click: PersonClick,
) -> AnyElement {
    let mut button = match kind {
        Kind::Primary => crate::design::Button::primary(id, label),
        Kind::Secondary | Kind::Quiet => crate::design::Button::quiet(id, label),
    };
    button = button.focus(focus).on_click(move |event, _, cx| {
        if let Some(action) = crate::kagan::person::PersonAction::from_click(event) {
            on_click(action, cx);
        }
    });
    if let Some(reason) = reason {
        button = button.disabled(reason);
    }
    button.into_any_element()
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
    let header = parts.header.clone();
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
            if let Some(action) = crate::kagan::person::PersonAction::from_key(event) {
                cancel(action, cx);
            }
            cx.stop_propagation();
            return;
        }
        if other.as_ref().is_some_and(|focus| focus.is_focused(window)) {
            // The field takes the typing; Enter is its submit, because it holds one line.
            if plain
                && key == "enter"
                && let Some(action) = crate::kagan::person::PersonAction::from_key(event)
            {
                send(&asked, action, cx);
            }
            return;
        }
        if cancel.is_focused(window) || submit.is_focused(window) {
            return;
        }
        if !body.is_focused(window)
            && !header.is_focused(window)
            && body.contains_focused(window, cx)
        {
            return;
        }
        if !plain {
            return;
        }
        match key {
            "escape" => {}
            "enter" => {
                if let Some(action) = crate::kagan::person::PersonAction::from_key(event) {
                    send(&asked, action, cx);
                }
            }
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
            _ => {
                if let Some(index) = number_key(&event.keystroke, choices.len())
                    && let Some(choice) = choices.get(index)
                {
                    choose(&asked.id, choice, &body, window, cx);
                }
            }
        }
    }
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
