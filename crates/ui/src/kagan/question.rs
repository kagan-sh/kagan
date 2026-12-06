use crate::theme::{SpaceStep, TypeScale as _, space};
use std::rc::Rc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
    Window, div, px,
};
use kg_core::{Approval, Workspace};
use kg_domain::{
    ApprovalDetail, InteractionOption, OptionRole, PendingInteraction, PendingInteractionId,
    ThreadId,
};

use super::Kagan;
use super::ask_form::{self, Draft};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub(super) struct Question {
    thread: Option<ThreadId>,
    id: PendingInteractionId,
    title: String,
    detail: Option<ApprovalDetail>,
    options: Vec<InteractionOption>,
    asked: Option<PendingInteraction>,
    region: &'static str,
    numbered: bool,
}

impl Question {
    pub(super) fn thread(asked: &PendingInteraction) -> Self {
        Self {
            thread: Some(asked.thread_id.clone()),
            id: asked.id.clone(),
            title: asked.title.clone(),
            detail: asked.detail.clone(),
            options: asked.options.clone(),
            asked: Some(asked.clone()),
            region: "",
            numbered: false,
        }
    }

    pub(super) fn standalone(approval: &Approval) -> Self {
        Self {
            thread: None,
            id: approval.id.clone(),
            title: approval.title.clone(),
            detail: approval.detail.clone(),
            options: approval.options.clone(),
            asked: None,
            region: "",
            numbered: false,
        }
    }

    fn in_the_transcript(asked: &PendingInteraction) -> Self {
        Self {
            region: "chat-",
            ..Self::thread(asked)
        }
    }
}

pub(super) fn card(
    question: Question,
    draft: Option<&Draft>,
    entity: &Entity<Kagan>,
    kagan: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let form = question.asked.as_ref().and_then(|asked| {
        if asked.is_permission() {
            return None;
        }
        let draft = draft?;
        Some(ask_form::fields(asked, draft, entity, window, cx).into_any_element())
    });
    body(
        question,
        form,
        None,
        Some(kagan),
        &failed(kagan),
        window,
        cx,
    )
}

pub(super) fn permission_card(
    asked: &PendingInteraction,
    detail: Option<AnyElement>,
    failed: &Failed,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    body(
        Question::in_the_transcript(asked),
        None,
        detail,
        None,
        failed,
        window,
        cx,
    )
}

pub(super) fn form_card(
    asked: &PendingInteraction,
    draft: &Draft,
    entity: &Entity<Kagan>,
    kagan: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let form = asked
        .fields
        .as_ref()
        .is_some_and(|fields| !fields.is_empty())
        .then(|| ask_form::fields(asked, draft, entity, window, cx).into_any_element());
    body(
        Question {
            numbered: true,
            ..Question::thread(asked)
        },
        form,
        None,
        Some(kagan),
        &failed(kagan),
        window,
        cx,
    )
}

pub(super) type Failed = Rc<dyn Fn(&mut App, String)>;

fn failed(kagan: &WeakEntity<Kagan>) -> Failed {
    let kagan = kagan.clone();
    Rc::new(move |cx, text| {
        _ = kagan.update(cx, |kagan, cx| {
            kagan.note = Some(text.into());
            cx.notify();
        });
    })
}

pub(super) fn answer_focus(question: &str, option: &str) -> String {
    format!("answer-focus-{question}-{option}")
}

// The option a card opens on: for a permission, the one that grants nothing.
pub(super) fn opening_option(
    options: &[InteractionOption],
    permission: bool,
) -> Option<&InteractionOption> {
    if permission {
        return options
            .iter()
            .find(|option| option.role == Some(OptionRole::Safe))
            .or_else(|| {
                options
                    .iter()
                    .find(|option| option.role == Some(OptionRole::Destructive))
            });
    }
    options
        .iter()
        .find(|option| option.role == Some(OptionRole::Primary))
        .or_else(|| {
            options
                .iter()
                .find(|option| option.role == Some(OptionRole::Safe))
        })
        .or_else(|| options.first())
}

impl Question {
    fn element(&self, kind: &str, option: &str) -> String {
        format!("{kind}-{}{}-{option}", self.region, self.id.0)
    }

    fn asks_permission(&self) -> bool {
        self.asked
            .as_ref()
            .is_none_or(PendingInteraction::is_permission)
    }
}

fn body(
    question: Question,
    form: Option<AnyElement>,
    detail: Option<AnyElement>,
    kagan: Option<&WeakEntity<Kagan>>,
    failed: &Failed,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let failed = Rc::clone(failed);
    let parts = parts(&question, cx);
    let options = ordered(&question.options, question.asks_permission());
    let handles = number_focuses(
        &format!("{}{}", question.region, question.id.0),
        &question.options,
        question.asks_permission(),
        window,
        cx,
    );
    let buttons = answer_buttons(&question, &options, &handles, kagan, &failed, window, cx);
    v_flex()
        .id(ElementId::Name(
            format!("question-{}{}", question.region, question.id.0).into(),
        ))
        .ui_container()
        .p(px(space(SpaceStep::Md, cx)))
        .gap(px(space(SpaceStep::Sm, cx)))
        .rounded(px(crate::theme::radius_lg(cx)))
        .border_1()
        .border_color(cx.theme().warning)
        .bg(cx.theme().muted)
        .child(
            div()
                .id(ElementId::Name(
                    format!("question-title-{}{}", question.region, question.id.0).into(),
                ))
                .ui_observe_as(Facts::label("Question", question.title.clone()))
                .type_body(cx)
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(question.title),
        )
        .children(detail)
        .children(parts)
        .children(form)
        .child(h_flex().gap(px(space(SpaceStep::Sm, cx))).children(buttons))
}

// One focusable answer per option, with the number that picks it and Enter that answers.
fn answer_buttons(
    question: &Question,
    options: &[InteractionOption],
    handles: &[FocusHandle],
    kagan: Option<&WeakEntity<Kagan>>,
    failed: &Failed,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let mut buttons = Vec::with_capacity(options.len());
    let numbered = question.numbered;
    for (at, option) in options.iter().enumerate() {
        let focus = handles[at].clone();
        let numbers = handles.to_vec();
        let answer_now: Rc<dyn Fn(&mut App)> = match (
            question.asked.clone(),
            question.thread.clone(),
            kagan.cloned(),
        ) {
            (Some(asked), Some(thread), Some(kagan)) if asked.fields.is_some() => {
                ask_form::answer_callback(thread, asked, option.id.clone(), kagan)
            }
            _ => {
                let (thread, id, choice) = (
                    question.thread.clone(),
                    question.id.clone(),
                    option.id.clone(),
                );
                let failed = Rc::clone(failed);
                Rc::new(move |cx| {
                    answer(thread.clone(), id.clone(), choice.clone(), cx, &failed);
                })
            }
        };
        let (on_key, on_click) = (answer_now.clone(), answer_now);
        let focused = focus.is_focused(window);
        let answer = div()
            .id(ElementId::Name(
                question.element("answer", &option.id).into(),
            ))
            .ui_observe_as(Facts {
                focus: Some(focus.clone()),
                ..Facts::button(option.label.clone())
            })
            .track_focus(&focus)
            .tab_stop(true)
            .rounded(cx.theme().radius)
            .when(focused, |answer| {
                answer.border_1().border_color(cx.theme().ring)
            })
            .on_key_down(move |event, window, cx| {
                if numbered && let Some(at) = number(&event.keystroke) {
                    if let Some(focus) = numbers.get(at) {
                        window.focus(focus, cx);
                        cx.stop_propagation();
                    }
                    return;
                }
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    on_key(cx);
                }
            })
            .child({
                let mut button = Button::new(SharedString::from(
                    question.element("answer-button", &option.id),
                ))
                .small()
                .tab_stop(false)
                .label(option.label.clone());
                button = match option.role {
                    Some(OptionRole::Destructive) => button.danger(),
                    Some(OptionRole::Primary) => button.primary(),
                    _ => button.outline(),
                };
                button.on_click(move |_, _, cx| on_click(cx))
            });
        let answer = h_flex()
            .items_center()
            .gap(px(space(SpaceStep::Xs, cx)))
            .children(
                (question.numbered && at < 2)
                    .then(|| kg_core::parse_key(&(at + 1).to_string()).ok())
                    .flatten()
                    .map(|stroke| Kbd::new(stroke).outline()),
            )
            .child(answer)
            .into_any_element();
        buttons.push(answer);
    }
    buttons
}

// `1` and `2` pick the first two answers in the popup; any other key is left alone.
pub(super) fn number(keystroke: &gpui_kit::Keystroke) -> Option<usize> {
    let modifiers = &keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform || modifiers.shift {
        return None;
    }
    match keystroke.key.as_str() {
        "1" => Some(0),
        "2" => Some(1),
        _ => None,
    }
}

// Each answer's focus handle in the order it is drawn, so a key can land on one.
pub(super) fn number_focuses(
    question: &str,
    options: &[InteractionOption],
    permission: bool,
    window: &mut Window,
    cx: &mut App,
) -> Vec<FocusHandle> {
    ordered(options, permission)
        .iter()
        .map(|option| {
            super::tab_stop(
                window,
                cx,
                ElementId::Name(answer_focus(question, &option.id).into()),
            )
        })
        .collect()
}

pub(super) fn pick_number(
    keystroke: &gpui_kit::Keystroke,
    picker: &FocusHandle,
    handles: &[FocusHandle],
    window: &mut Window,
    cx: &mut App,
) {
    if !picker.is_focused(window) {
        return;
    }
    if let Some(at) = number(keystroke)
        && let Some(handle) = handles.get(at)
    {
        window.focus(handle, cx);
        cx.stop_propagation();
    }
}

// An approval's four parts under its title: where it comes from, the folder it points at, what
// it may do and the caution. Each is one line the person reads before allowing it.
fn parts(question: &Question, cx: &App) -> Vec<AnyElement> {
    let Some(detail) = &question.detail else {
        return Vec::new();
    };
    let id = |part: &str| format!("{part}-{}{}", question.region, question.id.0);
    let muted = cx.theme().muted_foreground;
    let mut parts = Vec::new();
    if let Some(source) = &detail.source {
        parts.push(
            div()
                .id(id("approval-source"))
                .ui_observe_as(Facts::label("Where it comes from", source.clone()))
                .type_small(cx)
                .text_color(muted)
                .child(source.clone())
                .into_any_element(),
        );
    }
    if let Some(path) = &detail.path {
        let shown = super::start::folder::short_path(path);
        let full = path.clone();
        let tip = full.clone();
        parts.push(
            div()
                .id(id("approval-path"))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .ui_observe_as(Facts {
                    hint: Some(full.clone().into()),
                    ..Facts::label("Folder", shown.clone())
                })
                .type_small(cx)
                .text_color(muted)
                .child(shown)
                .into_any_element(),
        );
    }
    if detail.powers.is_empty() {
        parts.push(
            div()
                .id(id("approval-powers"))
                .ui_observe_as(Facts::label(
                    "Powers",
                    "No extra powers: it cannot run programs or read your other files, but it can read its own files and store data.",
                ))
                .type_small(cx)
                .text_color(muted)
                .child("No extra powers: it cannot run programs or read your other files, but it can read its own files and store data.")
                .into_any_element(),
        );
    } else {
        for (index, power) in detail.powers.iter().enumerate() {
            parts.push(
                h_flex()
                    .id(id(&format!("approval-power-{index}")))
                    .ui_observe_as(Facts::label("Power", power.clone()))
                    .type_small(cx)
                    .text_color(muted)
                    .items_start()
                    .child(div().w(px(space(SpaceStep::Sm, cx))).child("•"))
                    .child(div().min_w_0().flex_1().child(power.clone()))
                    .into_any_element(),
            );
        }
    }
    if let Some(caution) = &detail.caution {
        parts.push(
            div()
                .id(id("approval-caution"))
                .ui_observe_as(Facts::label("Caution", caution.clone()))
                .type_small(cx)
                .text_color(crate::theme::Tone::Needs.color(cx))
                .child(caution.clone())
                .into_any_element(),
        );
    }
    parts
}

fn ordered(options: &[InteractionOption], permission: bool) -> Vec<InteractionOption> {
    if !permission {
        return options.to_vec();
    }
    let rank = |role: Option<OptionRole>| match role {
        Some(OptionRole::Destructive) => 0,
        Some(OptionRole::Primary) => 2,
        _ => 1,
    };
    let mut ordered = options.to_vec();
    ordered.sort_by_key(|option| rank(option.role));
    ordered
}

fn answer(
    thread: Option<ThreadId>,
    id: PendingInteractionId,
    option: String,
    cx: &mut App,
    failed: &Failed,
) {
    if crate::synthetic::refuse_for_person() {
        return;
    }
    let answered = match thread {
        Some(thread) => Workspace::answer(&thread, id, option, cx),
        None => Workspace::answer_standalone(id, option, cx),
    };
    let failed = Rc::clone(failed);
    cx.spawn(async move |cx| {
        if let Err(error) = answered.await {
            cx.update(|cx| failed(cx, format!("Could not answer: {error}")));
        }
    })
    .detach();
}

#[cfg(test)]
#[path = "question_test.rs"]
mod tests;
