use crate::theme::{SpaceStep, TypeScale as _, space};
use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    div, px,
};
use kg_core::Approval;
use kg_domain::{
    ApprovalDetail, InteractionOption, OptionRole, PendingInteraction, PendingInteractionId,
    ThreadId,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{h_flex, v_flex};

use super::Kagan;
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
        }
    }

    fn in_the_transcript(asked: &PendingInteraction) -> Self {
        Self {
            region: "chat-",
            ..Self::thread(asked)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum CardStyle {
    Question,
    Dock { focused: bool },
    Drawer,
}

pub(super) fn card_chrome(id: ElementId, style: CardStyle, cx: &App) -> Stateful<gpui::Div> {
    let base = v_flex().id(id);
    match style {
        CardStyle::Question => base
            .p(px(space(SpaceStep::Md, cx)))
            .gap(px(space(SpaceStep::Sm, cx)))
            .rounded(px(crate::theme::radius(cx)))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted),
        CardStyle::Dock { focused } => base
            .w_full()
            .rounded(px(crate::theme::radius(cx)))
            .border_1()
            .border_color(if focused {
                cx.theme().ring
            } else {
                cx.theme().border
            })
            .bg(cx.theme().muted),
        CardStyle::Drawer => base.w_full().py(px(space(SpaceStep::Md, cx))),
    }
}

pub(super) fn number_key(keystroke: &gpui::Keystroke, max: usize) -> Option<usize> {
    let modifiers = &keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform || modifiers.shift {
        return None;
    }
    let number = keystroke.key.parse::<usize>().ok()?;
    (1..=max.min(9)).contains(&number).then_some(number - 1)
}

pub(super) fn card(
    question: Question,
    kagan: &WeakEntity<Kagan>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    body(question, None, &failed(kagan), window, cx)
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
        detail,
        failed,
        window,
        cx,
    )
}

pub(super) type Failed = Rc<dyn Fn(&mut App, String)>;

pub(super) fn failed(kagan: &WeakEntity<Kagan>) -> Failed {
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
    detail: Option<AnyElement>,
    failed: &Failed,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let failed = Rc::clone(failed);
    let parts = if detail.is_none() {
        parts(&question, cx)
    } else {
        Vec::new()
    };
    let answers = answers(&question.options, question.asks_permission());
    let handles = number_focuses(
        &format!("{}{}", question.region, question.id.0),
        &answers,
        window,
        cx,
    );
    let buttons = answer_buttons(&question, &answers, &handles, &failed, window, cx);
    card_chrome(
        ElementId::Name(format!("question-{}{}", question.region, question.id.0).into()),
        CardStyle::Question,
        cx,
    )
    .ui_container()
    .child(
        div()
            .id(ElementId::Name(
                format!("question-title-{}{}", question.region, question.id.0).into(),
            ))
            .ui_observe_as(Facts::label("Question", question.title.clone()))
            .type_body(cx)
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .child(question.title),
    )
    .children(detail)
    .children(parts)
    .child(
        h_flex()
            .justify_end()
            .gap(px(space(SpaceStep::Sm, cx)))
            .children(buttons),
    )
}

// One focusable answer per option, with the number that picks it and Enter that answers.
fn answer_buttons(
    question: &Question,
    answers: &[(InteractionOption, Fill)],
    handles: &[FocusHandle],
    failed: &Failed,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let mut buttons = Vec::with_capacity(answers.len());
    for (at, (option, fill)) in answers.iter().enumerate() {
        let focus = handles[at].clone();
        let answer_now: Rc<dyn Fn(&mut App)> = {
            let (thread, id, choice) = (
                question.thread.clone(),
                question.id.clone(),
                option.id.clone(),
            );
            let failed = Rc::clone(failed);
            Rc::new(move |cx| {
                crate::kagan::person::with_person_action(|action| {
                    answer(
                        thread.clone(),
                        id.clone(),
                        choice.clone(),
                        action,
                        cx,
                        &failed,
                    );
                });
            })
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
            .on_key_down(move |event, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    on_key(cx);
                }
            })
            .child({
                let button = match fill {
                    Fill::Action => crate::design::Button::primary(
                        question.element("answer-button", &option.id),
                        option.label.clone(),
                    ),
                    Fill::Quiet => crate::design::Button::quiet(
                        question.element("answer-button", &option.id),
                        option.label.clone(),
                    ),
                };
                button.skip_tab().on_click(move |_, _, cx| on_click(cx))
            });
        buttons.push(answer.into_any_element());
    }
    buttons
}

// Each answer's focus handle in the order it is drawn, so a key can land on one.
fn number_focuses(
    question: &str,
    answers: &[(InteractionOption, Fill)],
    window: &mut Window,
    cx: &mut App,
) -> Vec<FocusHandle> {
    answers
        .iter()
        .map(|(option, _)| {
            crate::design::tab_stop(
                window,
                cx,
                ElementId::Name(answer_focus(question, &option.id).into()),
            )
        })
        .collect()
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
                .type_caption(cx)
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
                    hint: Some(full.into()),
                    ..Facts::label("Folder", shown.clone())
                })
                .type_caption(cx)
                .text_color(muted)
                .child(shown)
                .into_any_element(),
        );
    }
    if let Some(command) = &detail.command {
        let shown = command.clone();
        let full = command.clone();
        let tip = command.clone();
        parts.push(
            div()
                .id(id("approval-command"))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .ui_observe_as(Facts {
                    hint: Some(full.into()),
                    ..Facts::label("Command", shown.clone())
                })
                .px(px(space(SpaceStep::Sm, cx)))
                .py(px(space(SpaceStep::Xs, cx)))
                .rounded(px(crate::theme::radius(cx)))
                .bg(cx.theme().input)
                .font_family(cx.theme().mono_font_family.clone())
                .type_caption(cx)
                .text_color(cx.theme().foreground)
                .line_clamp(6)
                .child(shown)
                .into_any_element(),
        );
    }
    parts.extend(power_lines(question, detail, cx));
    if let Some(caution) = &detail.caution {
        parts.push(
            div()
                .id(id("approval-caution"))
                .ui_observe_as(Facts::label("Caution", caution.clone()))
                .type_caption(cx)
                .text_color(crate::theme::Tone::Needs.color(cx))
                .child(caution.clone())
                .into_any_element(),
        );
    }
    parts
}

// What an approval may do: one line per power, five at most, then the count of the rest.
fn power_lines(
    question: &Question,
    detail: &kg_domain::ApprovalDetail,
    cx: &App,
) -> Vec<AnyElement> {
    let id = |part: &str| format!("{part}-{}{}", question.region, question.id.0);
    let muted = cx.theme().muted_foreground;
    let mut parts = Vec::new();
    if detail.powers.is_empty() && question.thread.is_none() {
        parts.push(
        div()
            .id(id("approval-powers"))
            .ui_observe_as(Facts::label(
                "Powers",
                "No extra powers: it cannot run programs or read your other files, but it can read its own files and store data.",
            ))
            .type_caption(cx)
            .text_color(muted)
            .child("No extra powers: it cannot run programs or read your other files, but it can read its own files and store data.")
            .into_any_element(),
    );
    } else {
        let shown = detail.powers.len().min(crate::design::POWERS);
        for (index, power) in detail.powers[..shown].iter().enumerate() {
            let tip = power.clone();
            parts.push(
                h_flex()
                    .id(id(&format!("approval-power-{index}")))
                    .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                    .ui_observe_as(Facts::label("Power", power.clone()))
                    .type_caption(cx)
                    .text_color(muted)
                    .items_start()
                    .child(div().w(px(space(SpaceStep::Sm, cx))).child("•"))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_ellipsis()
                            .child(power.clone()),
                    )
                    .into_any_element(),
            );
        }
        let more = detail.powers.len() - shown;
        if more > 0 {
            let line = format!("{more} more");
            let rest = detail.powers[shown..].join("\n");
            parts.push(
                div()
                    .id(id("approval-powers-more"))
                    .tooltip(move |window, cx| Tooltip::new(rest.clone()).build(window, cx))
                    .ui_observe_as(Facts {
                        hint: Some(detail.powers[shown..].join(" ").into()),
                        ..Facts::label("Powers", line.clone())
                    })
                    .type_caption(cx)
                    .text_color(muted)
                    .child(line)
                    .into_any_element(),
            );
        }
    }
    parts
}

// What an answer is drawn as: the one commit takes the action fill, every other answer a ghost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fill {
    Quiet,
    Action,
}

// The answers a card draws, in the order it draws them, each with its fill: the render takes this
// list and chooses nothing, so a test asserts exactly what the person sees.
pub(super) fn answers(
    options: &[InteractionOption],
    permission: bool,
) -> Vec<(InteractionOption, Fill)> {
    ordered(options, permission)
        .into_iter()
        .map(|option| {
            let commits = if permission {
                permission_commits(&option)
            } else {
                question_commits(&option)
            };
            let fill = if commits { Fill::Action } else { Fill::Quiet };
            (option, fill)
        })
        .collect()
}

// A question's answer that commits is its `Primary`. `APPROVE` is kagan's name for its own confirm,
// so it never fills a question's answer that happens to carry the id.
fn question_commits(option: &InteractionOption) -> bool {
    option.role == Some(OptionRole::Primary)
}

// A permission's committing answer is an agent's grant, its `Primary`, or kagan's own confirm.
fn permission_commits(option: &InteractionOption) -> bool {
    question_commits(option) || option.id == InteractionOption::APPROVE
}

// The order a permission's answers are drawn in: a reject the agent marked `Destructive` first as a
// plain ghost, then every other answer as it came, and the commit last on the action fill, so the
// safe answer is the one the hand meets first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Reject,
    Answer,
    Commit,
}

fn rank(option: &InteractionOption) -> Rank {
    // Only a permission ranks; a question keeps the order it was asked in.
    if permission_commits(option) {
        Rank::Commit
    } else if option.role == Some(OptionRole::Destructive) {
        Rank::Reject
    } else {
        Rank::Answer
    }
}

fn ordered(options: &[InteractionOption], permission: bool) -> Vec<InteractionOption> {
    if !permission {
        return options.to_vec();
    }
    let mut ordered = options.to_vec();
    ordered.sort_by_key(rank);
    ordered
}

fn answer(
    thread: Option<ThreadId>,
    id: PendingInteractionId,
    option: String,
    action: &crate::kagan::PersonAction,
    cx: &mut App,
    failed: &Failed,
) {
    let client = crate::HostClient::global(cx);
    let answered = match thread {
        Some(thread) => client.answer(&thread, id, option, BTreeMap::new(), action, cx),
        None => client.answer_standalone(id, option, action, cx),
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

pub(super) fn body_id(id: &str) -> String {
    format!("ask-body-{id}")
}
