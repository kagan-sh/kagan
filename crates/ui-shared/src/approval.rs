use std::collections::BTreeMap;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::{
    ApprovalDetail, InteractionOption, OptionRole, PendingInteraction, PendingInteractionId,
    ThreadId,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{h_flex, v_flex};

use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

pub type Failed = Rc<dyn Fn(&mut App, String)>;

pub type Respond = Rc<dyn Fn(Option<ThreadId>, PendingInteractionId, String, &Failed, &mut App)>;

pub struct Question {
    pub thread: Option<ThreadId>,
    pub id: PendingInteractionId,
    pub title: String,
    pub detail: Option<ApprovalDetail>,
    pub options: Vec<InteractionOption>,
    pub asked: Option<PendingInteraction>,
    pub region: &'static str,
}

impl Question {
    #[must_use]
    pub fn from_thread(asked: &PendingInteraction) -> Self {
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

    #[must_use]
    pub fn from_parts(
        id: PendingInteractionId,
        title: String,
        detail: Option<ApprovalDetail>,
        options: Vec<InteractionOption>,
    ) -> Self {
        Self {
            thread: None,
            id,
            title,
            detail,
            options,
            asked: None,
            region: "",
        }
    }

    #[must_use]
    pub fn in_the_transcript(asked: &PendingInteraction) -> Self {
        Self {
            region: "chat-",
            ..Self::from_thread(asked)
        }
    }

    pub fn asks_permission(&self) -> bool {
        self.asked
            .as_ref()
            .is_none_or(PendingInteraction::is_permission)
    }

    fn element(&self, kind: &str, option: &str) -> String {
        format!("{kind}-{}{}-{option}", self.region, self.id.0)
    }
}

#[derive(Clone, Copy)]
pub enum CardStyle {
    Question,
    Dock { focused: bool },
    Drawer,
}

pub fn card_chrome(id: ElementId, style: CardStyle, cx: &App) -> Stateful<gpui::Div> {
    let base = v_flex().id(id);
    match style {
        CardStyle::Question => base
            .p(px(crate::theme::space(crate::theme::SpaceStep::Md, cx)))
            .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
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
        CardStyle::Drawer => base
            .w_full()
            .py(px(crate::theme::space(crate::theme::SpaceStep::Md, cx))),
    }
}

#[must_use]
pub fn number_key(keystroke: &gpui::Keystroke, max: usize) -> Option<usize> {
    let modifiers = &keystroke.modifiers;
    if modifiers.control || modifiers.alt || modifiers.platform || modifiers.shift {
        return None;
    }
    let number = keystroke.key.parse::<usize>().ok()?;
    (1..=max.min(9)).contains(&number).then_some(number - 1)
}

#[must_use]
pub fn answer_focus(question: &str, option: &str) -> String {
    format!("answer-focus-{question}-{option}")
}

#[must_use]
pub fn opening_option(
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

#[must_use]
pub fn body_id(id: &str) -> String {
    format!("ask-body-{id}")
}

pub fn card(
    question: Question,
    failed: &Failed,
    respond: &Respond,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    body(question, None, failed, respond, window, cx)
}

pub fn permission_card(
    asked: &PendingInteraction,
    detail: Option<AnyElement>,
    failed: &Failed,
    respond: &Respond,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    body(
        Question::in_the_transcript(asked),
        detail,
        failed,
        respond,
        window,
        cx,
    )
}

fn body(
    question: Question,
    detail: Option<AnyElement>,
    failed: &Failed,
    respond: &Respond,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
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
    let buttons = answer_buttons(&question, &answers, &handles, failed, respond, window, cx);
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
            .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
            .children(buttons),
    )
}

fn answer_buttons(
    question: &Question,
    answers: &[(InteractionOption, Fill)],
    handles: &[FocusHandle],
    failed: &Failed,
    respond: &Respond,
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
            let respond = Rc::clone(respond);
            Rc::new(move |cx| {
                respond(thread.clone(), id.clone(), choice.clone(), &failed, cx);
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
        let shown = short_path(path);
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
                .px(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
                .py(px(crate::theme::space(crate::theme::SpaceStep::Xs, cx)))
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

fn power_lines(question: &Question, detail: &ApprovalDetail, cx: &App) -> Vec<AnyElement> {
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
                    .child(
                        div()
                            .w(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
                            .child("•"),
                    )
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Quiet,
    Action,
}

#[must_use]
pub fn answers(options: &[InteractionOption], permission: bool) -> Vec<(InteractionOption, Fill)> {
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

fn question_commits(option: &InteractionOption) -> bool {
    option.role == Some(OptionRole::Primary)
}

fn permission_commits(option: &InteractionOption) -> bool {
    question_commits(option) || option.id == InteractionOption::APPROVE
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Reject,
    Answer,
    Commit,
}

fn rank(option: &InteractionOption) -> Rank {
    if permission_commits(option) {
        Rank::Commit
    } else if option.role == Some(OptionRole::Destructive) {
        Rank::Reject
    } else {
        Rank::Answer
    }
}

pub fn ordered(options: &[InteractionOption], permission: bool) -> Vec<InteractionOption> {
    if !permission {
        return options.to_vec();
    }
    let mut ordered = options.to_vec();
    ordered.sort_by_key(rank);
    ordered
}

#[must_use]
pub fn short_path(shown: &str) -> String {
    let sep = std::path::MAIN_SEPARATOR;
    let parts: Vec<&str> = shown
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let joiner = sep.to_string();
    if parts.first() == Some(&"~") {
        if parts.len() <= 4 {
            return shown.to_owned();
        }
        let keep = &parts[parts.len() - 3..];
        return format!("~{sep}…{sep}{}", keep.join(&joiner));
    }
    if parts.len() <= 3 {
        return shown.to_owned();
    }
    let keep = &parts[parts.len() - 3..];
    format!("…{sep}{}", keep.join(&joiner))
}

#[must_use]
pub fn no_answer_fields() -> BTreeMap<String, serde_json::Value> {
    BTreeMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(id: &str, role: Option<OptionRole>) -> InteractionOption {
        InteractionOption {
            id: id.into(),
            label: id.into(),
            description: None,
            role,
        }
    }

    fn digit(key: &str, modifiers: gpui::Modifiers) -> gpui::Keystroke {
        gpui::Keystroke {
            modifiers,
            key: key.into(),
            key_char: None,
        }
    }

    #[test]
    fn number_keys_pick_a_one_based_choice_without_modifiers() {
        let plain = digit("2", gpui::Modifiers::default());
        assert_eq!(number_key(&plain, 3), Some(1));
        assert_eq!(number_key(&plain, 1), None);
        let over = digit("4", gpui::Modifiers::default());
        assert_eq!(number_key(&over, 3), None);
        let shifted = digit(
            "2",
            gpui::Modifiers {
                shift: true,
                ..gpui::Modifiers::default()
            },
        );
        assert_eq!(number_key(&shifted, 3), None);
        let command = digit(
            "2",
            gpui::Modifiers {
                platform: true,
                ..gpui::Modifiers::default()
            },
        );
        assert_eq!(number_key(&command, 3), None);
    }

    #[test]
    fn opening_option_prefers_safe_and_primary_roles() {
        let options = vec![
            option("primary", Some(OptionRole::Primary)),
            option("safe", Some(OptionRole::Safe)),
            option("danger", Some(OptionRole::Destructive)),
            option("plain", None),
        ];
        assert_eq!(
            opening_option(&options, true).map(|option| option.id.as_str()),
            Some("safe")
        );
        assert_eq!(
            opening_option(&options, false).map(|option| option.id.as_str()),
            Some("primary")
        );
        let fallback = vec![
            option("danger", Some(OptionRole::Destructive)),
            option("plain", None),
        ];
        assert_eq!(
            opening_option(&fallback, true).map(|option| option.id.as_str()),
            Some("danger")
        );
        assert_eq!(
            opening_option(&fallback, false).map(|option| option.id.as_str()),
            Some("danger")
        );
        assert!(opening_option(&[], true).is_none());
    }

    #[test]
    fn permission_answers_order_reject_answer_and_commit() {
        let options = vec![
            option("approve", None),
            option("decline", Some(OptionRole::Destructive)),
            option("note", Some(OptionRole::Safe)),
        ];
        let ordered = ordered(&options, true);
        let ids: Vec<_> = ordered.iter().map(|option| option.id.as_str()).collect();
        assert_eq!(ids, ["decline", "note", "approve"]);
        let filled: Vec<_> = answers(&options, true)
            .into_iter()
            .map(|(option, fill)| (option.id, fill))
            .collect();
        assert_eq!(
            filled,
            vec![
                ("decline".into(), Fill::Quiet),
                ("note".into(), Fill::Quiet),
                ("approve".into(), Fill::Action),
            ]
        );
    }

    #[test]
    fn a_question_keeps_its_options_and_fills_its_primary() {
        let options = vec![
            option("later", Some(OptionRole::Safe)),
            option("now", Some(OptionRole::Primary)),
            option("other", None),
        ];
        let ordered = ordered(&options, false);
        let ids: Vec<_> = ordered.iter().map(|option| option.id.as_str()).collect();
        assert_eq!(ids, ["later", "now", "other"]);
        let filled: Vec<_> = answers(&options, false)
            .into_iter()
            .map(|(option, fill)| (option.id, fill))
            .collect();
        assert_eq!(
            filled,
            vec![
                ("later".into(), Fill::Quiet),
                ("now".into(), Fill::Action),
                ("other".into(), Fill::Quiet),
            ]
        );
    }

    #[test]
    fn short_path_keeps_the_last_three_folders() {
        let sep = std::path::MAIN_SEPARATOR;
        let long = format!("a{sep}b{sep}c{sep}d{sep}file.rs");
        assert_eq!(short_path(&long), format!("…{sep}c{sep}d{sep}file.rs"));
        let short = format!("a{sep}b{sep}file.rs");
        assert_eq!(short_path(&short), short);
        let home = format!("~{sep}a{sep}b{sep}c{sep}d{sep}file.rs");
        assert_eq!(
            short_path(&home),
            format!("~{sep}…{sep}c{sep}d{sep}file.rs")
        );
        let home_short = format!("~{sep}a{sep}file.rs");
        assert_eq!(short_path(&home_short), home_short);
    }

    #[test]
    fn a_question_carries_its_region_and_permission_flag() {
        let transient = Question::from_parts(
            PendingInteractionId("pn_1".into()),
            "Install it?".into(),
            Some(ApprovalDetail::default()),
            Vec::new(),
        );
        assert_eq!(transient.region, "");
        assert!(transient.asks_permission());
        assert_eq!(transient.element("answer", "yes"), "answer-pn_1-yes");
        let transcript = Question {
            region: "chat-",
            ..transient
        };
        assert_eq!(transcript.element("answer", "yes"), "answer-chat-pn_1-yes");
    }
}
