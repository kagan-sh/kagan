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
        let sentence = self.start_sentence(kind, cx);
        let choosable = self.fold_choosable(kind);
        let tip = self.start.reuse.as_ref().map(|reuse| reuse.shown.clone());
        h_flex()
            .id("start-summary-row")
            .w_full()
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(
                        div()
                            .id("start-summary")
                            .ui_container()
                            .type_body(cx)
                            .text_color(muted)
                            .aria_label(sentence.clone())
                            .when_some(tip, |line, tip| {
                                line.tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                        .build(window, cx)
                                })
                            })
                            .child(sentence),
                    ),
            )
            .children(choosable.then(|| self.change_control(window, cx)))
            .into_any_element()
    }

    // The sentence's words: how the program answers, and where it writes.
    fn start_sentence(&self, kind: Option<ProjectKind>, cx: &App) -> String {
        let mode = match self.picker.read(cx).command(cx) {
            Ok(program) if self.start.link(&program) == kg_domain::Link::Acp => "Chat",
            _ => "Terminal",
        };
        format!("{mode} · {}", self.start_place(kind))
    }

    fn start_place(&self, kind: Option<ProjectKind>) -> String {
        if let Some(reuse) = &self.start.reuse {
            return format!("runs in {}", reuse.name);
        }
        if kind == Some(ProjectKind::Personal) {
            return "your Personal folder".to_owned();
        }
        let Branches::Loaded(branches) = &self.start.branches else {
            return match &self.start.branches {
                Branches::Loading => "checking the folder…".to_owned(),
                Branches::Failed(_) => "the folder could not be read".to_owned(),
                Branches::Loaded(_) => unreachable!("just matched"),
            };
        };
        if branches.head.is_none() {
            return "project folder".to_owned();
        }
        match self.chosen_folder() {
            Some(StartFolder::Worktree) => {
                let base = match &self.start.pick {
                    BranchPick::Current => base_label(branches),
                    BranchPick::Named(name) | BranchPick::NewFrom(name) => name.clone(),
                };
                format!("new worktree from {base}")
            }
            _ => match &self.start.pick {
                BranchPick::Current => "project folder".to_owned(),
                BranchPick::Named(name) => format!("project folder, {name}"),
                BranchPick::NewFrom(base) => format!("project folder, new branch from {base}"),
            },
        }
    }

    // A choice the fold holds, and only then: with one folder and one mode there is nothing to
    // open, and the sentence alone says where the run writes.
    fn fold_choosable(&self, kind: Option<ProjectKind>) -> bool {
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
                    .px(px(space(SpaceStep::Sm, cx)))
                    .track_focus(&focus)
                    .child(div().type_body(cx).child(label))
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
        (self.start.fold == Fold::Open).then(|| {
            v_flex()
                .w_full()
                .gap(px(space(SpaceStep::Xl, cx)))
                .children(self.run_as(window, cx))
                .children(kind.and_then(|kind| self.folder_controls(kind, window, cx)))
                .into_any_element()
        })
    }

    // Run as: Terminal or Chat, for an agent that answers ACP. Anything else only has a terminal.
    fn run_as(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let program = self.picker.read(cx).command(cx).ok()?;
        kg_domain::acp_command(&program)?;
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
                .gap(px(space(SpaceStep::Sm, cx)))
                .child(
                    div()
                        .id("run-as-caption")
                        .ui_container()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .aria_label("Run as")
                        .child("Run as"),
                )
                .child(group)
                // The footer already says where the first message goes; this note would only cost
                // the folder below it room.
                .children((chat && self.start.ask.is_none()).then(|| {
                    div()
                        .id("run-as-chat-note")
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child("This agent answers in the thread’s transcript. You type prompts here; there is no terminal.")
                }))
                .into_any_element(),
        )
    }
}
