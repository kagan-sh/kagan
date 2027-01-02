use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, px,
};
use kg_domain::{Link, ProgramSource, chat_command, program_label};
use kg_kit::component::input::{Input, Textarea};
use kg_kit::component::{ActiveTheme as _, IconName, Sizable as _, h_flex, v_flex};
use kg_ui_shared::design::{Button, Segment, Segmented};
use kg_ui_shared::theme::TypeScale as _;
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::Facts;

use super::host::PhoneHost;
use super::widgets::{
    CTA, PhoneExt as _, TAP, empty_state, field_error, grouped, icon, section_label, stacked,
};

pub(super) fn render_new_thread<H: PhoneHost>(
    host: &H,
    window: &mut Window,
    cx: &mut Context<H>,
) -> AnyElement {
    let projects = host.model().sorted_projects();
    if projects.is_empty() {
        return empty_state(
            "phone-new-thread-no-projects",
            IconName::Folder,
            "No projects available",
            "Add a project on your Kagan host before starting a new thread.",
            cx,
        );
    }
    let draft = host.new_thread_draft();
    let selected_project = draft
        .project_id
        .as_ref()
        .or_else(|| projects.first().map(|project| &project.id));
    let project_section =
        render_project_picker(&projects, selected_project, draft.show_all_projects, cx);
    let program_section = render_program_picker(host, cx);
    let mode_section = render_mode_picker(draft.link, window, cx);
    let submit_disabled =
        draft.submitting || !host.model().connection.is_connected() || selected_project.is_none();

    v_flex()
        .id("phone-new-thread")
        .flex_1()
        .min_h_0()
        .child(
            v_flex()
                .id("phone-new-thread-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(host.new_thread_scroll())
                .child(
                    v_flex()
                        .p(px(16.0))
                        .pb(px(28.0))
                        .gap(px(20.0))
                        .child(project_section)
                        .child(program_section)
                        .child(mode_section)
                        .child(
                            v_flex()
                                .gap(px(8.0))
                                .child(section_label("Title (optional)", cx))
                                .child(
                                    Input::new(host.new_title_input())
                                        .large()
                                        .body_ink(cx)
                                        .aria_label("Thread title"),
                                ),
                        )
                        .when(draft.link == Link::Acp, |col| {
                            col.child(
                                v_flex()
                                    .gap(px(8.0))
                                    .child(section_label("Initial message (optional)", cx))
                                    .child(
                                        Textarea::new(host.new_prompt_input())
                                            .large()
                                            .body_ink(cx)
                                            .aria_label("Initial message"),
                                    ),
                            )
                        })
                        .when_some(draft.error.as_deref(), |col, error| {
                            col.child(field_error("phone-new-thread-error", error, cx))
                        })
                        .child(
                            Button::primary(
                                "phone-new-thread-start",
                                if draft.submitting {
                                    "Starting…"
                                } else {
                                    "Start thread"
                                },
                            )
                            .fill()
                            .h(px(CTA))
                            .when(draft.submitting, Button::loading)
                            .when(submit_disabled, |button| {
                                button.disabled("Select a project and connect to start")
                            })
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    this.start_new_thread(window, cx);
                                },
                            )),
                        ),
                ),
        )
        .into_any_element()
}

fn selectable_picker_row(
    id: String,
    glyph: IconName,
    title: String,
    subtitle: Option<String>,
    selected: bool,
    cx: &gpui::App,
) -> kg_ui_shared::ui_registry::Observed<gpui::Stateful<gpui::Div>> {
    h_flex()
        .id(ElementId::Name(id.into()))
        .w_full()
        .min_h(px(TAP))
        .px(px(16.0))
        .py(px(10.0))
        .gap(px(10.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts {
            selected: Some(selected),
            ..Facts::button(title.clone())
        })
        .child(icon(glyph, 16.0, cx.theme().muted_foreground))
        .child(
            v_flex()
                .grow()
                .gap(px(2.0))
                .child(div().body_ink(cx).ellipsis().child(title))
                .when_some(subtitle, |col, sub| {
                    col.child(div().cap_dim(cx).ellipsis().child(sub))
                }),
        )
        .when(selected, |row| {
            row.child(icon(IconName::Check, 17.0, cx.theme().action))
        })
}

fn render_project_picker<H: PhoneHost>(
    projects: &[&kg_domain::Project],
    selected_project: Option<&kg_domain::ProjectId>,
    show_all: bool,
    cx: &mut Context<H>,
) -> AnyElement {
    const COMPACT_LIMIT: usize = 5;
    let total = projects.len();
    let visible: Vec<&kg_domain::Project> = if show_all || total <= COMPACT_LIMIT {
        projects.to_vec()
    } else {
        let mut slice: Vec<&kg_domain::Project> =
            projects.iter().take(COMPACT_LIMIT).copied().collect();
        if let Some(sel) = selected_project
            && !slice.iter().any(|project| &project.id == sel)
            && let Some(found) = projects.iter().find(|project| &project.id == sel)
        {
            slice.pop();
            slice.push(found);
        }
        slice
    };
    let mut rows: Vec<AnyElement> = visible
        .into_iter()
        .map(|project| {
            let selected = selected_project == Some(&project.id);
            let target = project.id.clone();
            selectable_picker_row(
                format!("phone-new-project-{}", project.id.0),
                IconName::Folder,
                project.name.clone(),
                None,
                selected,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_new_thread_project(target.clone(), cx);
            }))
            .into_any_element()
        })
        .collect();
    if total > COMPACT_LIMIT {
        let label = if show_all {
            "Show fewer projects".to_owned()
        } else {
            format!("Show all {total} projects")
        };
        rows.push(
            h_flex()
                .id("phone-new-projects-toggle")
                .w_full()
                .min_h(px(TAP))
                .px(px(16.0))
                .items_center()
                .justify_center()
                .cursor_pointer()
                .ui_observe_as(Facts::button(label.clone()))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_new_thread_all_projects(cx)))
                .child(
                    div()
                        .type_caption(cx)
                        .strong()
                        .text_color(cx.theme().action)
                        .child(label),
                )
                .into_any_element(),
        );
    }
    v_flex()
        .gap(px(8.0))
        .child(section_label("Project", cx))
        .child(grouped("phone-new-projects", stacked(rows, cx), cx))
        .into_any_element()
}

fn render_program_picker<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let draft = host.new_thread_draft();
    let loading = draft.loading_programs;
    let selected_cmd = draft.program.clone();
    let rows: Vec<AnyElement> = program_candidates(host)
        .into_iter()
        .map(|(command, label, acp, subtitle)| {
            let selected = selected_cmd == command;
            let cmd_click = command.clone();
            let glyph = if acp {
                IconName::Bot
            } else {
                IconName::Terminal
            };
            selectable_picker_row(
                format!("phone-new-prog-{command}"),
                glyph,
                label,
                subtitle,
                selected,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_new_thread_program(cmd_click.clone(), acp, cx);
            }))
            .into_any_element()
        })
        .collect();
    v_flex()
        .gap(px(8.0))
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .child(section_label("Program", cx))
                .when(loading, |row| {
                    row.child(div().cap_dim(cx).child("Loading…"))
                }),
        )
        .child(grouped("phone-new-programs", stacked(rows, cx), cx))
        .into_any_element()
}

fn render_mode_picker<H: PhoneHost>(
    link: Link,
    window: &mut Window,
    cx: &mut Context<H>,
) -> AnyElement {
    let mode_segmented = Segmented::new("phone-new-link", "Mode")
        .full_width()
        .height(TAP)
        .segment(Segment::new(
            "phone-new-link-chat",
            "Chat",
            link == Link::Acp,
            cx.listener(|this, _, _, cx| this.select_new_thread_link(Link::Acp, cx)),
        ))
        .segment(Segment::new(
            "phone-new-link-terminal",
            "Terminal",
            link == Link::Terminal,
            cx.listener(|this, _, _, cx| this.select_new_thread_link(Link::Terminal, cx)),
        ));
    v_flex()
        .gap(px(8.0))
        .child(section_label("Mode", cx))
        .child(mode_segmented.render(window, cx))
        .into_any_element()
}

fn program_candidates<H: PhoneHost>(host: &H) -> Vec<(String, String, bool, Option<String>)> {
    let draft = host.new_thread_draft();
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for program in &draft.programs {
        if program.installed() && seen.insert(program.command.clone()) {
            let acp = program.acp || chat_command(&program.command).is_some();
            let sub = match program.source {
                ProgramSource::Saved => Some(program.command.clone()),
                ProgramSource::Shell => Some("Shell".to_owned()),
                ProgramSource::Known => program.version.clone(),
            };
            out.push((program.command.clone(), program.label.clone(), acp, sub));
        }
    }
    for saved in &host.model().snapshot.saved_programs {
        if seen.insert(saved.line.clone()) {
            let acp = saved.acp || chat_command(&saved.line).is_some();
            out.push((
                saved.line.clone(),
                saved.name.clone(),
                acp,
                Some(saved.line.clone()),
            ));
        }
    }
    if out.is_empty() {
        for command in ["claude", "codex", "agy", "opencode"] {
            if seen.insert(command.to_owned()) {
                out.push((
                    command.to_owned(),
                    program_label(command),
                    chat_command(command).is_some(),
                    None,
                ));
            }
        }
    }
    out
}
