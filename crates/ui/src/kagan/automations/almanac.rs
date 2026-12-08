//! One automation: its sentence, the text it sends, and the night of its runs.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::component::{FocusableExt as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use kg_domain::{Link, Project, acp_command};

use super::Page;
use super::list::Pick;
use super::{Open, sentence};
use crate::design::{PageClose, PageHeader, almanac as geometry};
use crate::kagan::controls::{choice_item, control};
use crate::theme::{SpaceStep, TypeScale as _, mono_font, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

/// One automation's page header: the crumb back to the list, its name, and its own controls.
pub(super) fn header(
    view: &Page,
    open: &Open,
    project: Option<&Project>,
    window: &Window,
    cx: &mut Context<Page>,
) -> AnyElement {
    PageHeader::new("automation-heading", "Automation")
        .crumb(crumb(view, open, project, cx))
        .title_element(name(open, window, cx))
        .actions(controls(open, cx))
        .close(PageClose::action(
            "automations-close",
            view.close_focus(),
            super::Close,
        ))
        .into_any_element()
}

/// One automation's body: the sentence, the engraved block, and the night of its runs.
pub(super) fn body(
    view: &Page,
    open: &Open,
    project: Option<&Project>,
    window: &Window,
    cx: &mut Context<Page>,
) -> AnyElement {
    let mut body = v_flex()
        .w_full()
        .max_w(px(geometry::COLUMN))
        .gap(px(space(SpaceStep::Xl, cx)))
        .child(sentence::page(
            &open.edit,
            project,
            &view.programs,
            window,
            cx,
        ))
        .child(block(open, window, cx));
    if let Some(automation) = &open.automation {
        body = body
            .child(super::runs::timeline(automation, &threads(cx), cx))
            .child(all_runs_toggle(open, cx))
            .children(
                open.runs
                    .then(|| super::runs::all_runs(automation, &threads(cx), cx)),
            );
    }
    v_flex()
        .id("automation-page")
        .w_full()
        .gap(px(space(SpaceStep::Xl, cx)))
        .child(body)
        .into_any_element()
}

fn threads(cx: &gpui_kit::App) -> Vec<kg_domain::Thread> {
    kg_core::Workspace::global(cx).read(cx).sidebar(cx).threads
}

// `Automations /` and the project: a door back to the list, and the project a draft runs in.
fn crumb(
    view: &Page,
    open: &Open,
    project: Option<&Project>,
    cx: &mut Context<Page>,
) -> AnyElement {
    let back = Button::new("button-automation-back")
        .text()
        .label("Automations")
        .tooltip("All automations")
        .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)));
    let mut line = h_flex()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(control(
            "automation-back",
            Facts::button("Automations"),
            back,
        ))
        .child(div().text_color(cx.theme().muted_foreground).child("/"));
    match (open.edit.editing().is_none(), project) {
        (true, Some(project)) => line = line.child(project_picker(view, open, project, cx)),
        (_, Some(project)) => {
            let name = crate::kagan::sidebar::project_name(
                &view.projects,
                &crate::kagan::sidebar::parent_suffixes(&view.projects),
                &project.id,
            );
            line = line.child(div().text_color(cx.theme().muted_foreground).child(name));
        }
        (_, None) => {}
    }
    line.into_any_element()
}

fn project_picker(
    view: &Page,
    open: &Open,
    project: &Project,
    cx: &mut Context<Page>,
) -> AnyElement {
    let current = project.id.clone();
    let projects = view.projects.clone();
    let shown = crate::kagan::sidebar::project_name(
        &projects,
        &crate::kagan::sidebar::parent_suffixes(&projects),
        &project.id,
    );
    let page = cx.entity().downgrade();
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        let suffixes = crate::kagan::sidebar::parent_suffixes(&projects);
        projects
            .iter()
            .fold(menu.scrollable(true), |menu, project| {
                let id = project.id.clone();
                let chosen = id.clone();
                let selected = id == current;
                let page = page.clone();
                menu.item(
                    choice_item(
                        format!("automation-project-{id}"),
                        crate::kagan::sidebar::project_name(&projects, &suffixes, &id),
                        selected,
                    )
                    .on_click(move |_, _, cx| {
                        _ = page.update(cx, |page, cx| {
                            if let Some(open) = &mut page.open {
                                open.edit.set_project(chosen.clone());
                            }
                            cx.notify();
                        });
                    }),
                )
            })
    };
    let focus = open.edit.project_focus();
    let trigger = Button::new(ElementId::Name("button-automation-project".into()))
        .text()
        .label(shown.clone())
        .tooltip("Project")
        .track_focus(&focus)
        .tab_stop(true)
        .dropdown_menu(menu);
    div()
        .id("automation-project")
        .ui_report_as(Facts {
            value: Some(SharedString::from(shown)),
            focus: Some(focus),
            ..Facts::button("Project")
        })
        .child(trigger)
        .into_any_element()
}

// The name is the page's title: an input with no frame, so it reads as a title and edits in place.
fn name(open: &Open, window: &Window, cx: &mut Context<Page>) -> AnyElement {
    let state = open.edit.name();
    let focused = state.focus_handle(cx).is_focused(window);
    let ring = cx.theme().ring;
    let input = Input::new(state)
        .id(ElementId::Name("automation-name-input".into()))
        .bordered(false)
        .focus_ring(false)
        .bg(cx.theme().background)
        .text_size(px(crate::theme::type_title(cx)))
        .font_weight(FontWeight::SEMIBOLD);
    div()
        .id("automation-name")
        .ui_observe_as(Facts::input("Name", state, cx))
        .w_full()
        .rounded(cx.theme().radius)
        .border_b_1()
        .when(focused, gpui_kit::Styled::border_2)
        .border_color(if focused { ring } else { cx.theme().background })
        .child(input)
        .into_any_element()
}

// The page's own controls: the switch and its menu for a saved automation, Save and Cancel while
// the sentence differs from what is stored, and Close.
fn controls(open: &Open, cx: &mut Context<Page>) -> AnyElement {
    let missing = open.edit.missing(cx);
    let changed = open.edit.changed();
    let mut row = h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)));
    if let Some(automation) = &open.automation {
        row = row
            .child(super::list::switch(automation, true, cx))
            .child(super::list::menu(automation, Pick::Here, true, cx));
    }
    if changed {
        row = row.child(control(
            "automation-cancel",
            Facts::button("Cancel"),
            Button::new("button-automation-cancel")
                .small()
                .ghost()
                .label("Cancel")
                .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx))),
        ));
    }
    if changed && missing.is_none() {
        row = row.child(control(
            "automation-save",
            Facts::button("Save"),
            Button::new("button-automation-save")
                .small()
                .primary()
                .label("Save")
                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
        ));
    }
    row.into_any_element()
}

// The text the automation sends, engraved on the page: a hairline above and below, the label in
// the mono face, and the body edited where it reads.
fn block(open: &Open, window: &Window, cx: &mut Context<Page>) -> AnyElement {
    let state = open.edit.text();
    let focused = state.focus_handle(cx).is_focused(window);
    let ring = cx.theme().ring;
    let agent = acp_command(open.edit.program().read(cx).value().trim()).is_some();
    let label = if agent { "PROMPT" } else { "SCRIPT" };
    let mut editor = Textarea::new(state)
        .small()
        .min_h(px(geometry::BODY_MIN))
        .bordered(false)
        .bg(cx.theme().background)
        .text_size(px(crate::theme::type_body(cx)));
    if !agent {
        editor = editor.font(mono_font(cx));
    }
    v_flex()
        .id("automation-block")
        .w_full()
        .gap(px(space(SpaceStep::Sm, cx)))
        .py(px(space(SpaceStep::Md, cx)))
        .border_t_1()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .type_caption(cx)
                .font(mono_font(cx))
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(
            div()
                .id("automation-text")
                .ui_observe_as(Facts {
                    role: gpui_kit::Role::TextInput,
                    focus: Some(state.focus_handle(cx)),
                    value: Some(SharedString::from(state.read(cx).value().to_string())),
                    ..Facts::button("The text it sends")
                })
                .w_full()
                .rounded(cx.theme().radius)
                .when(focused, gpui_kit::Styled::border_2)
                .when(!focused, gpui_kit::Styled::border_1)
                .border_color(if focused {
                    ring
                } else {
                    cx.theme().transparent
                })
                .p(px(space(SpaceStep::Sm, cx)))
                .child(editor),
        )
        .child(meta(open, cx))
        .into_any_element()
}

// What runs it: the link, and the agent's own options when it has any.
fn meta(open: &Open, cx: &mut Context<Page>) -> AnyElement {
    let program = open.edit.program().read(cx).value().trim().to_owned();
    let agent = acp_command(&program).is_some();
    let mut line = h_flex()
        .items_center()
        .gap(px(space(SpaceStep::Sm, cx)))
        .type_caption(cx)
        .text_color(cx.theme().muted_foreground)
        .child(link(open, agent, cx));
    if agent && open.edit.link() == Link::Acp {
        let state = open.edit.options();
        let input = Input::new(state)
            .id(ElementId::Name("automation-options-input".into()))
            .bordered(false)
            .focus_ring(false)
            .text_size(px(crate::theme::type_caption(cx)))
            .font(mono_font(cx))
            .bg(cx.theme().background)
            .w(px(geometry::OPTIONS));
        line = line.child(
            div()
                .id("automation-options")
                .ui_observe_as(Facts::input("Agent options", state, cx))
                .w(px(geometry::OPTIONS))
                .border_b_1()
                .border_dashed()
                .border_color(cx.theme().muted_foreground)
                .child(input),
        );
    }
    line.into_any_element()
}

fn link(open: &Open, agent: bool, cx: &mut Context<Page>) -> AnyElement {
    if !agent {
        return div().child("Terminal").into_any_element();
    }
    let link = open.edit.link();
    let label = match link {
        Link::Acp => "Chat",
        Link::Terminal => "Terminal",
    };
    let page = cx.entity().downgrade();
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        [("Chat", Link::Acp), ("Terminal", Link::Terminal)]
            .into_iter()
            .fold(menu, |menu, (word, value)| {
                let page = page.clone();
                menu.item(
                    choice_item(
                        format!("automation-link-{word}"),
                        word.to_owned(),
                        value == link,
                    )
                    .on_click(move |_, _, cx| {
                        _ = page.update(cx, |page, cx| {
                            if let Some(open) = &mut page.open {
                                open.edit.set_link(value);
                            }
                            cx.notify();
                        });
                    }),
                )
            })
    };
    let focus = open.edit.link_focus();
    let trigger = Button::new("button-automation-link")
        .text()
        .label(label)
        .tooltip("Run as")
        .border_b_1()
        .border_dashed()
        .border_color(cx.theme().muted_foreground)
        .track_focus(&focus)
        .tab_stop(true)
        .dropdown_menu(menu);
    div()
        .id("automation-link")
        .ui_report_as(Facts {
            value: Some(label.into()),
            focus: Some(focus),
            ..Facts::button("Run as")
        })
        .child(trigger)
        .into_any_element()
}

fn all_runs_toggle(open: &Open, cx: &mut Context<Page>) -> AnyElement {
    let runs = open.runs;
    let label = if runs { "Hide runs" } else { "All runs" };
    h_flex()
        .child(control(
            "automation-all-runs",
            Facts {
                selected: Some(runs),
                ..Facts::button(label)
            },
            Button::new("button-automation-all-runs")
                .text()
                .label(label)
                .tooltip("Every run, newest first")
                .on_click(cx.listener(move |this, _, _, cx| this.show_runs(!runs, cx))),
        ))
        .into_any_element()
}
