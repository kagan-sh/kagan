use crate::theme::{SpaceStep, TypeScale as _, fixed, space};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use kg_domain::ProjectKind;

use super::{BranchPick, Branches, Fold, StartFolder, base_label};
use crate::kagan::controls::{CONTROL_HEIGHT, dispatch, reported};
use crate::kagan::{Kagan, ToggleStartFold, UseChatLink, UseTerminalLink};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

impl Kagan {
    // How the program answers and where it writes, in one muted line, and the door to the controls
    // the sentence stands for.
    pub(super) fn start_sentence_row(
        &self,
        kind: Option<ProjectKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let (before, strong) = self.start_sentence(kind, cx);
        let sentence = match &strong {
            Some(strong) => format!("{before} {strong}"),
            None => before.clone(),
        };
        let choosable = self.fold_choosable(kind, cx);
        let tip = self.start.reuse.as_ref().map(|reuse| reuse.shown.clone());
        h_flex()
            .id("start-summary-row")
            .w_full()
            .min_w_0()
            .items_center()
            .justify_center()
            .gap(px(space(SpaceStep::Lg, cx)))
            .child(
                div().min_w_0().whitespace_nowrap().text_ellipsis().child(
                    div()
                        .id("start-summary")
                        .ui_container()
                        .type_body(cx)
                        .text_color(muted)
                        .aria_label(sentence)
                        .when_some(tip, |line, tip| {
                            line.tooltip(move |window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                    .build(window, cx)
                            })
                        })
                        .child(
                            h_flex()
                                .min_w_0()
                                .items_baseline()
                                .whitespace_nowrap()
                                .child(div().flex_shrink_0().child(before))
                                .children(strong.map(|strong| {
                                    div()
                                        .min_w_0()
                                        .text_ellipsis()
                                        .ml(px(space(SpaceStep::Xs, cx)))
                                        .text_color(cx.theme().foreground)
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .child(strong)
                                })),
                        ),
                ),
            )
            .children(choosable.then(|| self.change_control(window, cx)))
            .into_any_element()
    }

    // The sentence's words: how the program answers, and where it writes, with the branch the run
    // starts from read in ink.
    fn start_sentence(&self, kind: Option<ProjectKind>, cx: &App) -> (String, Option<String>) {
        let mode = match self.picker.read(cx).command(cx) {
            Ok(program) if self.start.link(&program) == kg_domain::Link::Acp => "Chat",
            _ => "Terminal",
        };
        let (place, strong) = self.start_place(kind);
        (format!("{mode} · {place}"), strong)
    }

    fn start_place(&self, kind: Option<ProjectKind>) -> (String, Option<String>) {
        if let Some(reuse) = &self.start.reuse {
            return (format!("runs in {}", reuse.name), None);
        }
        if kind == Some(ProjectKind::Personal) {
            return ("your Personal folder".to_owned(), None);
        }
        let Branches::Loaded(branches) = &self.start.branches else {
            let place = match &self.start.branches {
                Branches::Loading => "checking the folder…",
                Branches::Failed(_) => "the folder could not be read",
                Branches::Loaded(_) => unreachable!("just matched"),
            };
            return (place.to_owned(), None);
        };
        if branches.head.is_none() {
            return ("project folder".to_owned(), None);
        }
        match self.chosen_folder() {
            Some(StartFolder::Worktree) => {
                let base = match &self.start.pick {
                    BranchPick::Current => base_label(branches),
                    BranchPick::Named(name) | BranchPick::NewFrom(name) => name.clone(),
                };
                ("new worktree from".to_owned(), Some(base))
            }
            _ => match &self.start.pick {
                BranchPick::Current => ("project folder".to_owned(), None),
                BranchPick::Named(name) => ("project folder,".to_owned(), Some(name.clone())),
                BranchPick::NewFrom(base) => (
                    "project folder, new branch from".to_owned(),
                    Some(base.clone()),
                ),
            },
        }
    }

    // A choice the fold holds, and only then. A program that answers ACP always offers `Run as`,
    // whatever the folder, so its fold is reachable in a Personal, non-git, loading, failed or
    // ended-thread folder too; the folder's controls join it where the folder is a choice.
    fn fold_choosable(&self, kind: Option<ProjectKind>, cx: &App) -> bool {
        self.run_as_available(cx) || self.folder_choosable(kind)
    }

    fn run_as_available(&self, cx: &App) -> bool {
        self.acp_program(cx).is_some()
    }

    // The chosen command when it answers ACP, which is what `Run as` exists for.
    fn acp_program(&self, cx: &App) -> Option<String> {
        let program = self.picker.read(cx).command(cx).ok()?;
        kg_domain::acp_command(&program)
            .is_some()
            .then_some(program)
    }

    fn folder_choosable(&self, kind: Option<ProjectKind>) -> bool {
        matches!(kind, Some(ProjectKind::Standard))
            && self.start.reuse.is_none()
            && matches!(&self.start.branches, Branches::Loaded(branches) if branches.head.is_some())
    }

    fn change_control(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let open = self.start.fold == Fold::Open;
        let label = if open { "Done" } else { "Change" };
        let focus = crate::kagan::tab_stop(window, cx, "start-change-focus");
        h_flex()
            .flex_shrink_0()
            .child(reported(
                "start-change",
                Facts {
                    focus: Some(focus.clone()),
                    ..Facts::button(label)
                },
                Button::new("start-change-button")
                    .ghost()
                    .h(px(fixed::ICON_SLOT))
                    .px_0()
                    .track_focus(&focus)
                    .child(
                        div()
                            .type_body(cx)
                            .text_color(cx.theme().foreground)
                            .underline()
                            .child(label),
                    )
                    .on_click(dispatch(ToggleStartFold)),
            ))
            .into_any_element()
    }

    // The fold's controls: how the program answers, and where the thread runs.
    pub(super) fn start_fold(
        &self,
        kind: Option<ProjectKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        (self.start.fold == Fold::Open && self.fold_choosable(kind, cx)).then(|| {
            v_flex()
                .w_full()
                .gap(px(space(SpaceStep::Xl, cx)))
                .pt(px(space(SpaceStep::Lg, cx)))
                .border_t_1()
                .border_color(cx.theme().border)
                .children(self.run_as(window, cx))
                .children(kind.and_then(|kind| self.folder_controls(kind, window, cx)))
                .into_any_element()
        })
    }

    // Run as: Terminal or Chat, for an agent that answers ACP. Anything else only has a terminal.
    fn run_as(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let program = self.acp_program(cx)?;
        let chat = self.start.link(&program) == kg_domain::Link::Acp;
        let starting = self.start.starting;
        let group = crate::design::Segmented::new("run-as-segments", "Run as")
            .full_width()
            .height(CONTROL_HEIGHT)
            .segment(
                crate::design::Segment::new(
                    "run-as-terminal",
                    "Terminal",
                    !chat,
                    move |_, window, cx| {
                        window.dispatch_action(Box::new(UseTerminalLink), cx);
                    },
                )
                .disabled(starting),
            )
            .segment(
                crate::design::Segment::new("run-as-chat", "Chat", chat, move |_, window, cx| {
                    window.dispatch_action(Box::new(UseChatLink), cx);
                })
                .disabled(starting),
            )
            .render(window, cx);
        Some(
            v_flex()
                .w_full()
                .gap(px(space(SpaceStep::Sm, cx)))
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap(px(space(SpaceStep::Md, cx)))
                        .child(
                            div()
                                .id("run-as-caption")
                                .ui_container()
                                .w(px(crate::design::FORM_LABEL))
                                .flex_shrink_0()
                                .type_caption(cx)
                                .text_color(cx.theme().muted_foreground)
                                .aria_label("Run as")
                                .child("Run as"),
                        )
                        .child(div().flex_1().min_w_0().child(group)),
                )
                // The foot already says where the first message goes; this note would only cost
                // the folder below it room.
                .children((chat && self.start.ask.is_none()).then(|| {
                    div()
                        .id("run-as-chat-note")
                        .pl(px(crate::design::FORM_LABEL + space(SpaceStep::Md, cx)))
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child("This agent answers in the thread’s transcript. You type prompts here; there is no terminal.")
                }))
                .into_any_element(),
        )
    }
}
