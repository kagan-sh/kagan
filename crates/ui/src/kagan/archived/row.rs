use crate::design::Empty;
use crate::kagan::Kagan;
use crate::kagan::archived::state::OpenArchivedRow;
use crate::kagan::toast::state::Toast;
use crate::theme::{SpaceStep, TypeScale as _, fixed, row_height, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, ElementId, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use kg_domain::{EnvironmentId, EnvironmentOp, Op, Thread, ThreadId, ThreadOp};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{StyledExt as _, h_flex, v_flex};

pub(super) fn archived_empty(
    title: &'static str,
    body: &'static str,
    icon: kg_kit::icons::IconName,
) -> (AnyElement, Vec<FocusHandle>) {
    (
        Empty::new("archived-empty", title, body, icon)
            .page()
            .into_any_element(),
        Vec::new(),
    )
}

pub(super) struct RowControls {
    pub(super) row: FocusHandle,
    pub(super) restore: FocusHandle,
    pub(super) delete: FocusHandle,
    pub(super) retry: Option<FocusHandle>,
}

#[expect(
    clippy::too_many_lines,
    reason = "one archived row is its line and its two actions, one unit a reader follows top to bottom"
)]
pub(super) fn retired_row(
    thread: &Thread,
    project: String,
    selected: bool,
    controls: RowControls,
    removal: Option<(EnvironmentId, String)>,
    cx: &mut Context<Kagan>,
) -> impl IntoElement {
    let RowControls {
        row: focus,
        restore: restore_focus,
        delete: delete_focus,
        retry,
    } = controls;
    let id = thread.id.clone();
    let open = id.clone();
    let restore = id.clone();
    let remove = id.clone();
    let chosen = id.clone();
    let title: SharedString = thread.title.clone().into();
    let said: SharedString = format!("Restored “{}”", thread.title).into();
    let project: SharedString = project.into();
    let child = thread.parent_thread_id.is_some();
    let caption = project.clone();
    v_flex()
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap(px(space(SpaceStep::Sm, cx)))
                .when(child, |line| line.pl(px(fixed::CHILD_INDENT)))
                .child(
                    h_flex()
                        .id(ElementId::Name(format!("thread-{id}").into()))
                        .key_context("ArchivedRow")
                        .role(Role::TreeItem)
                        .aria_label(title.clone())
                        .aria_selected(selected)
                        .flex_1()
                        .min_w_0()
                        .h(px(row_height(cx)))
                        .px(px(space(SpaceStep::Sm, cx)))
                        .gap(px(space(SpaceStep::Sm, cx)))
                        .items_center()
                        .rounded(cx.theme().radius)
                        .type_body(cx)
                        .when(selected, |row| {
                            row.font_medium().bg(cx.theme().sidebar_accent)
                        })
                        .when(!selected, |row| {
                            row.hover(|row| row.bg(cx.theme().list_hover))
                        })
                        .focus(|row| row.border_1().border_color(cx.theme().ring))
                        .ui_observe_as(Facts {
                            role: Role::TreeItem,
                            selected: Some(selected),
                            focus: Some(focus),
                            ..Facts::button(title.clone())
                        })
                        .on_action(cx.listener(move |this, _: &OpenArchivedRow, window, cx| {
                            this.select(open.clone(), window, cx);
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select(chosen.clone(), window, cx);
                        }))
                        .child(
                            div()
                                .id(ElementId::Name(format!("thread-{id}-title").into()))
                                .ui_container()
                                .flex_1()
                                .min_w_0()
                                .min_w(px(fixed::ROW_TITLE_FLOOR))
                                .text_ellipsis()
                                .child(title),
                        )
                        .child(
                            div()
                                .id(ElementId::Name(format!("thread-project-{id}").into()))
                                .ui_container()
                                .aria_label(caption.clone())
                                .min_w_0()
                                .type_caption(cx)
                                .text_color(cx.theme().muted_foreground)
                                .text_ellipsis()
                                .tooltip(move |window, cx| {
                                    Tooltip::new(caption.clone()).build(window, cx)
                                })
                                .child(project),
                        ),
                )
                .child(
                    crate::design::Button::quiet(format!("restore-{restore}"), "Restore")
                        .focus(&restore_focus)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let said = said.clone();
                            this.run_then(
                                Op::Thread(ThreadOp::Unarchive {
                                    id: restore.clone(),
                                }),
                                cx,
                                move |this, result, window, cx| {
                                    if result.is_ok() {
                                        this.show_toast(Toast::said(said.to_string()), cx);
                                    }
                                    this.finish(result, "restore the thread", window, cx);
                                },
                            );
                        })),
                )
                .child(
                    crate::design::Button::quiet(format!("delete-{id}"), "Delete")
                        .focus(&delete_focus)
                        .on_click(cx.listener(move |this, event, _, cx| {
                            if let Some(action) =
                                crate::kagan::person::PersonAction::from_click(event)
                            {
                                this.delete_thread(remove.clone(), action, cx);
                            }
                        })),
                ),
        )
        .when_some(
            removal.zip(retry),
            |row, ((environment, message), retry)| {
                row.child(removal_line(&environment, &id, message, &retry, cx))
            },
        )
}

fn removal_line(
    environment: &EnvironmentId,
    thread: &ThreadId,
    message: String,
    retry_focus: &FocusHandle,
    cx: &mut Context<Kagan>,
) -> AnyElement {
    let retry = environment.clone();
    let details = message;
    v_flex()
        .w_full()
        .gap(px(space(SpaceStep::Xs, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .items_start()
        .child(
            div()
                .id(ElementId::Name(format!("removal-{thread}").into()))
                .ui_container()
                .aria_label("Its folder could not be removed.")
                .w_full()
                .type_body(cx)
                .text_color(cx.theme().muted_foreground)
                .tooltip(move |window, cx| Tooltip::new(details.clone()).build(window, cx))
                .child("Its folder could not be removed."),
        )
        .child(
            crate::design::Button::secondary(format!("retry-removal-{environment}"), "Retry")
                .focus(retry_focus)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.run(
                        Op::Environment(EnvironmentOp::Remove { id: retry.clone() }),
                        "remove the worktree",
                        cx,
                    );
                })),
        )
        .into_any_element()
}
