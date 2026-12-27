use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use kg_domain::SkillSource;
use kg_kit::base::TextView;
use kg_kit::component::input::Textarea;
use kg_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};

use crate::design::geometry::pages::SKILL_BODY_MAX_HEIGHT;
use crate::kagan::controls::note;
use crate::kagan::skills::state::{Land, Page, Shown, source_label};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use kg_kit::component::scroll::ScrollableElement as _;

pub(super) fn render(page: &mut Page, window: &mut Window, cx: &mut Context<Page>) -> AnyElement {
    let land = page.land.take();
    let Some(shown) = page.selected.as_ref() else {
        return div().into_any_element();
    };
    let editable = matches!(shown.skill.source, SkillSource::User | SkillSource::Project);
    let busy = page.detail_busy();
    let back = crate::design::tab_stop(window, cx, "skills-back-focus");
    // A render cannot move the keyboard; the frame after a layer closes can, so the control the
    // layer hands it to is drawn by then.
    if let Some(target) = land.map(|land| match land {
        Land::Back => back.clone(),
        Land::ConfirmCancel => crate::design::tab_stop(window, cx, "skills-confirm-cancel-focus"),
        Land::Delete => crate::design::tab_stop(window, cx, "skills-delete-focus"),
    }) {
        window.defer(cx, move |window, cx| window.focus(&target, cx));
    }
    v_flex()
        .overflow_y_scrollbar()
        .id("skills-detail")
        .size_full()
        .min_h_0()
        .p(gpui::px(space(SpaceStep::Lg, cx)))
        .gap(gpui::px(space(SpaceStep::Md, cx)))
        .child(breadcrumb(&shown.skill.name, &back, cx))
        .child(title(page, shown, editable, window, cx))
        .when_some(page.notice.clone(), |this, notice| {
            this.child(note("skills-detail-notice", notice, cx.theme().danger, cx))
        })
        .when_some(page.editor.clone(), |this, editor| {
            this.child(editor_view(&editor, busy, window, cx))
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
        .gap(gpui::px(space(SpaceStep::Xs, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(
            div()
                .id("skills-back")
                .cursor_pointer()
                .ml(gpui::px(-space(SpaceStep::Xs, cx)))
                .h(gpui::px(crate::theme::control_height(cx)))
                .px(gpui::px(space(SpaceStep::Xs, cx)))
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
        .gap(gpui::px(space(SpaceStep::Md, cx)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(gpui::px(space(SpaceStep::Xs, cx)))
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
fn confirm_row(busy: bool, window: &mut Window, cx: &mut Context<Page>) -> AnyElement {
    let cancel = crate::design::tab_stop(window, cx, "skills-confirm-cancel-focus");
    let delete = crate::design::tab_stop(window, cx, "skills-confirm-delete-focus");
    let confirm = crate::design::Button::primary("skills-confirm-delete", "Delete skill")
        .focus(&delete)
        .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx)));
    let confirm = if busy {
        confirm.disabled("Deleting skill…")
    } else {
        confirm
    };
    h_flex()
        .flex_wrap()
        .gap(gpui::px(space(SpaceStep::Sm, cx)))
        .items_center()
        .child(note(
            "skills-confirm-text",
            "Delete this skill? Its folder and files are removed.",
            cx.theme().danger,
            cx,
        ))
        .child(
            crate::design::Button::secondary("skills-confirm-cancel", "Cancel")
                .focus(&cancel)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirming = false;
                    this.land = Some(Land::Delete);
                    cx.notify();
                })),
        )
        .child(confirm)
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
    let busy = page.detail_busy();
    if page.confirming {
        return confirm_row(busy, window, cx);
    }
    let mut row = h_flex()
        .flex_wrap()
        .gap(gpui::px(space(SpaceStep::Sm, cx)))
        .items_center();
    if editable {
        let edit = crate::design::tab_stop(window, cx, "skills-edit-focus");
        let delete = crate::design::tab_stop(window, cx, "skills-delete-focus");
        let delete_button = crate::design::Button::secondary("skills-delete", "Delete")
            .focus(&delete)
            .on_click(cx.listener(|this, _, _, cx| {
                this.confirming = true;
                this.land = Some(Land::ConfirmCancel);
                cx.notify();
            }));
        let delete_button = if busy {
            delete_button.disabled("Deleting skill…")
        } else {
            delete_button
        };
        let edit_button = crate::design::Button::secondary("skills-edit", "Edit")
            .focus(&edit)
            .on_click(cx.listener(|this, _, window, cx| this.start_edit(window, cx)));
        let edit_button = if busy {
            edit_button.disabled("Working…")
        } else {
            edit_button
        };
        row = row.child(edit_button).child(delete_button);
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
    let fork = crate::design::tab_stop(window, cx, "skills-fork-focus");
    row = row.child({
        let mut fork = crate::design::Button::secondary("skills-fork", "Fork")
            .focus(&fork)
            .on_click(cx.listener(|this, _, _, cx| this.fork(cx)));
        if !ready {
            fork = fork.disabled("Fork needs a project");
        }
        fork
    });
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
    editor: &gpui::Entity<kg_kit::component::input::TextareaState>,
    busy: bool,
    window: &mut Window,
    cx: &mut Context<Page>,
) -> impl IntoElement {
    let save = crate::design::tab_stop(window, cx, "skills-save-focus");
    let cancel = crate::design::tab_stop(window, cx, "skills-cancel-edit-focus");
    let save_button = crate::design::Button::primary("skills-save", "Save skill")
        .focus(&save)
        .on_click(cx.listener(|this, _, _, cx| this.save(cx)));
    let save_button = if busy {
        save_button.disabled("Saving skill…")
    } else {
        save_button
    };
    v_flex()
        .gap(gpui::px(space(SpaceStep::Sm, cx)))
        .child(
            Textarea::new(editor)
                .text_size(gpui::px(crate::theme::type_body(cx)))
                .small(),
        )
        .child(
            h_flex()
                .gap(gpui::px(space(SpaceStep::Sm, cx)))
                .child(save_button)
                .child(
                    crate::design::Button::secondary("skills-cancel-edit", "Cancel")
                        .accessible_name("Cancel edit")
                        .focus(&cancel)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.editor = None;
                            this.notice = None;
                            this.land = Some(Land::Back);
                            cx.notify();
                        })),
                ),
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
        .gap(gpui::px(space(SpaceStep::Xs, cx)))
        .child(div().type_caption(cx).child("SKILL.md"))
        .child(
            v_flex()
                .border_1()
                .border_color(cx.theme().border)
                .rounded(cx.theme().radius)
                .children(rows.into_iter().map(|(key, value)| {
                    h_flex()
                        .gap(gpui::px(space(SpaceStep::Md, cx)))
                        .px(gpui::px(space(SpaceStep::Md, cx)))
                        .py(gpui::px(space(SpaceStep::Xs, cx)))
                        .child(
                            div()
                                .w(gpui::px(space(SpaceStep::Xl, cx) * 6.))
                                .type_caption(cx)
                                .text_color(cx.theme().muted_foreground)
                                .child(key),
                        )
                        .child(
                            div()
                                .id(gpui::ElementId::Name(format!("skills-field-{key}").into()))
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

fn body(shown: &Shown, cx: &Context<Page>) -> impl IntoElement {
    div()
        .w_full()
        .p(gpui::px(space(SpaceStep::Md, cx)))
        .border_1()
        .border_color(cx.theme().border)
        .rounded(cx.theme().radius)
        .child(
            div()
                .overflow_y_scrollbar()
                .id("skills-body")
                .max_h(gpui::px(SKILL_BODY_MAX_HEIGHT))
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
        .gap(gpui::px(space(SpaceStep::Xs, cx)))
        .child(div().type_caption(cx).child("Files"))
        .children(names.into_iter().enumerate().map(|(index, name)| {
            div()
                .id(("skills-file", index))
                .flex()
                .items_center()
                .gap(gpui::px(space(SpaceStep::Xs, cx)))
                .type_caption(cx)
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(IconName::FileText).small())
                .child(name)
        }))
}
