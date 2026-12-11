use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use kg_domain::SkillSource;

use super::list::source_label;
use super::{Land, Page, Shown};
use crate::kagan::controls::{note, reported};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui_kit::component::scroll::ScrollableElement as _;

pub(super) fn render(page: &mut Page, window: &mut Window, cx: &mut Context<Page>) -> AnyElement {
    let land = page.land.take();
    let Some(shown) = page.selected.as_ref() else {
        return div().into_any_element();
    };
    let editable = matches!(shown.skill.source, SkillSource::User | SkillSource::Project);
    let back = crate::kagan::tab_stop(window, cx, "skills-back-focus");
    // A render cannot move the keyboard; the frame after a layer closes can, so the control the
    // layer hands it to is drawn by then.
    if let Some(target) = land.map(|land| match land {
        Land::Back => back.clone(),
        Land::ConfirmCancel => crate::kagan::tab_stop(window, cx, "skills-confirm-cancel-focus"),
        Land::Delete => crate::kagan::tab_stop(window, cx, "skills-delete-focus"),
    }) {
        window.defer(cx, move |window, cx| window.focus(&target, cx));
    }
    v_flex()
        .overflow_y_scrollbar()
        .id("skills-detail")
        .size_full()
        .min_h_0()
        .p(gpui_kit::px(space(SpaceStep::Lg, cx)))
        .gap(gpui_kit::px(space(SpaceStep::Md, cx)))
        .child(breadcrumb(&shown.skill.name, &back, cx))
        .child(title(page, shown, editable, window, cx))
        .when_some(page.notice.clone(), |this, notice| {
            this.child(note("skills-detail-notice", notice, cx.theme().danger, cx))
        })
        .when_some(page.editor.clone(), |this, editor| {
            this.child(editor_view(&editor, window, cx))
        })
        .when(page.editor.is_none(), |this| {
            this.child(frontmatter(shown, cx))
                .child(body(shown, cx))
                .child(files(shown, cx))
        })
        .into_any_element()
}

fn breadcrumb(name: &str, back: &FocusHandle, cx: &Context<Page>) -> impl IntoElement {
    h_flex()
        .min_w_0()
        .items_center()
        .gap(gpui_kit::px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(
            div()
                .id("skills-back")
                .cursor_pointer()
                .ml(gpui_kit::px(-space(SpaceStep::Xs, cx)))
                .h(gpui_kit::px(crate::theme::control_height(cx)))
                .px(gpui_kit::px(space(SpaceStep::Xs, cx)))
                .flex()
                .items_center()
                .track_focus(back)
                .tab_stop(true)
                .rounded(cx.theme().radius)
                .hover(|link| link.text_color(cx.theme().foreground))
                .focus_visible(|link| link.border_1().border_color(cx.theme().ring))
                .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))
                .ui_observe_as(Facts {
                    focus: Some(back.clone()),
                    ..Facts::button("Skills")
                })
                .child(div().id("skills-back-word").ui_container().child("Skills")),
        )
        .child("/")
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_color(cx.theme().foreground)
                .child(name.to_owned()),
        )
}

fn title(
    page: &Page,
    shown: &Shown,
    editable: bool,
    window: &mut Window,
    cx: &mut Context<Page>,
) -> impl IntoElement {
    let source_line = match shown.skill.path.as_ref() {
        Some(path) => format!("{} · {}", source_label(shown.skill.source), path.display()),
        None => source_label(shown.skill.source).to_owned(),
    };
    h_flex()
        .justify_between()
        .items_start()
        .gap(gpui_kit::px(space(SpaceStep::Md, cx)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(gpui_kit::px(space(SpaceStep::Xs, cx)))
                .child(
                    div()
                        .id("skills-detail-title")
                        .ui_container()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .type_title(cx)
                        .child(shown.skill.name.clone()),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(source_line),
                ),
        )
        .child(actions(page, shown, editable, window, cx))
}

// The delete question stands in for the page's actions while the person answers it.
fn confirm_row(window: &mut Window, cx: &mut Context<Page>) -> AnyElement {
    let cancel = crate::kagan::tab_stop(window, cx, "skills-confirm-cancel-focus");
    let delete = crate::kagan::tab_stop(window, cx, "skills-confirm-delete-focus");
    h_flex()
        .flex_wrap()
        .gap(gpui_kit::px(space(SpaceStep::Sm, cx)))
        .items_center()
        .child(note(
            "skills-confirm-text",
            "Delete this skill? Its folder and files are removed.",
            cx.theme().danger,
            cx,
        ))
        .child(reported(
            "skills-confirm-cancel",
            Facts {
                focus: Some(cancel.clone()),
                ..Facts::button("Cancel")
            },
            Button::new("skills-confirm-cancel-button")
                .small()
                .outline()
                .label("Cancel")
                .track_focus(&cancel)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirming = false;
                    this.land = Some(Land::Delete);
                    cx.notify();
                })),
        ))
        .child(reported(
            "skills-confirm-delete",
            Facts {
                focus: Some(delete.clone()),
                ..Facts::button("Delete skill")
            },
            Button::new("skills-confirm-delete-button")
                .small()
                .danger()
                .label("Delete skill")
                .track_focus(&delete)
                .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
        ))
        .into_any_element()
}

// Edit and Delete are for skills kagan owns. Other skills say why they are read-only, where
// they live, and what to do instead.
fn actions(
    page: &Page,
    shown: &Shown,
    editable: bool,
    window: &mut Window,
    cx: &mut Context<Page>,
) -> AnyElement {
    if page.confirming {
        return confirm_row(window, cx);
    }
    let mut row = h_flex()
        .flex_wrap()
        .gap(gpui_kit::px(space(SpaceStep::Sm, cx)))
        .items_center();
    if editable {
        let edit = crate::kagan::tab_stop(window, cx, "skills-edit-focus");
        let delete = crate::kagan::tab_stop(window, cx, "skills-delete-focus");
        row = row
            .child(reported(
                "skills-edit",
                Facts {
                    focus: Some(edit.clone()),
                    ..Facts::button("Edit")
                },
                Button::new("skills-edit-button")
                    .small()
                    .outline()
                    .label("Edit")
                    .track_focus(&edit)
                    .on_click(cx.listener(|this, _, window, cx| this.start_edit(window, cx))),
            ))
            .child(reported(
                "skills-delete",
                Facts {
                    focus: Some(delete.clone()),
                    ..Facts::button("Delete")
                },
                Button::new("skills-delete-button")
                    .small()
                    .danger()
                    .label("Delete")
                    .track_focus(&delete)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.confirming = true;
                        this.land = Some(Land::ConfirmCancel);
                        cx.notify();
                    })),
            ));
    } else {
        let text = match shown.skill.source {
            SkillSource::Bundled => "Built into kagan, so it is read-only here.",
            _ => "Comes from a plugin, so it is read-only here.",
        };
        row = row.child(note(
            "skills-read-only",
            text,
            cx.theme().muted_foreground,
            cx,
        ));
    }
    let ready = page.project.is_some();
    let fork = crate::kagan::tab_stop(window, cx, "skills-fork-focus");
    row = row.child(reported(
        "skills-fork",
        Facts {
            focus: Some(fork.clone()),
            ..Facts::button("Fork")
        },
        Button::new("skills-fork-button")
            .small()
            .outline()
            .label("Fork")
            .disabled(!ready)
            .track_focus(&fork)
            .on_click(cx.listener(|this, _, _, cx| this.fork(cx))),
    ));
    if !ready {
        row = row.child(note(
            "skills-fork-reason",
            "Fork needs a project. Pick one in the project list, then Fork opens a new thread in it.",
            cx.theme().muted_foreground,
            cx,
        ));
    }
    row.into_any_element()
}

fn editor_view(
    editor: &gpui_kit::Entity<gpui_kit::component::input::TextareaState>,
    window: &mut Window,
    cx: &mut Context<Page>,
) -> impl IntoElement {
    let save = crate::kagan::tab_stop(window, cx, "skills-save-focus");
    let cancel = crate::kagan::tab_stop(window, cx, "skills-cancel-edit-focus");
    v_flex()
        .gap(gpui_kit::px(space(SpaceStep::Sm, cx)))
        .child(
            Textarea::new(editor)
                .text_size(gpui_kit::px(crate::theme::type_body(cx)))
                .small(),
        )
        .child(
            h_flex()
                .gap(gpui_kit::px(space(SpaceStep::Sm, cx)))
                .child(reported(
                    "skills-save",
                    Facts {
                        focus: Some(save.clone()),
                        ..Facts::button("Save skill")
                    },
                    Button::new("skills-save-button")
                        .small()
                        .primary()
                        .label("Save skill")
                        .track_focus(&save)
                        .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                ))
                .child(reported(
                    "skills-cancel-edit",
                    Facts {
                        focus: Some(cancel.clone()),
                        ..Facts::button("Cancel edit")
                    },
                    Button::new("skills-cancel-edit-button")
                        .small()
                        .outline()
                        .label("Cancel")
                        .track_focus(&cancel)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.editor = None;
                            this.notice = None;
                            this.land = Some(Land::Back);
                            cx.notify();
                        })),
                )),
        )
}

fn frontmatter(shown: &Shown, cx: &Context<Page>) -> impl IntoElement {
    let mut rows = vec![
        ("name", shown.skill.name.clone()),
        ("description", shown.skill.description.clone()),
    ];
    if let Some(hint) = shown.skill.hint.clone() {
        rows.push(("argument-hint", hint));
    }
    v_flex()
        .gap(gpui_kit::px(space(SpaceStep::Xs, cx)))
        .child(div().type_caption(cx).child("SKILL.md"))
        .child(
            v_flex()
                .border_1()
                .border_color(cx.theme().border)
                .rounded(cx.theme().radius)
                .children(rows.into_iter().map(|(key, value)| {
                    h_flex()
                        .gap(gpui_kit::px(space(SpaceStep::Md, cx)))
                        .px(gpui_kit::px(space(SpaceStep::Md, cx)))
                        .py(gpui_kit::px(space(SpaceStep::Xs, cx)))
                        .child(
                            div()
                                .w(gpui_kit::px(space(SpaceStep::Xl, cx) * 6.))
                                .type_caption(cx)
                                .text_color(cx.theme().muted_foreground)
                                .child(key),
                        )
                        .child(
                            div()
                                .id(gpui_kit::ElementId::Name(
                                    format!("skills-field-{key}").into(),
                                ))
                                .flex_1()
                                .min_w_0()
                                .type_caption(cx)
                                .ui_observe_as(Facts {
                                    role: Role::Status,
                                    ..Facts::button(value.clone())
                                })
                                .child(value),
                        )
                })),
        )
}

const BODY_MAX_HEIGHT: f32 = 420.;
fn body(shown: &Shown, cx: &Context<Page>) -> impl IntoElement {
    div()
        .w_full()
        .p(gpui_kit::px(space(SpaceStep::Md, cx)))
        .border_1()
        .border_color(cx.theme().border)
        .rounded(cx.theme().radius)
        .child(
            div()
                .overflow_y_scrollbar()
                .id("skills-body")
                .max_h(gpui_kit::px(BODY_MAX_HEIGHT))
                .child(TextView::markdown("skills-body-text", shown.body.clone())),
        )
}

fn files(shown: &Shown, cx: &Context<Page>) -> impl IntoElement {
    let root = shown.skill.path.as_ref().and_then(|path| path.parent());
    let names: Vec<String> = shown
        .files
        .iter()
        .map(|file| match root {
            Some(root) => file
                .strip_prefix(root)
                .unwrap_or(file)
                .display()
                .to_string(),
            None => file.display().to_string(),
        })
        .collect();
    v_flex()
        .gap(gpui_kit::px(space(SpaceStep::Xs, cx)))
        .child(div().type_caption(cx).child("Files"))
        .children(names.into_iter().enumerate().map(|(index, name)| {
            div()
                .id(("skills-file", index))
                .flex()
                .items_center()
                .gap(gpui_kit::px(space(SpaceStep::Xs, cx)))
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(IconName::FileText).small())
                .child(name)
        }))
}
