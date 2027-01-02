use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, StatefulInteractiveElement as _, Styled, Window, div, px,
};
use kg_domain::{Link, ProgramSource, chat_command, program_label};
use kg_kit::component::input::{Input, Textarea};
use kg_kit::component::{ActiveTheme as _, IconName, Sizable as _, h_flex, v_flex};
use kg_ui_shared::design::{Button, Segment, Segmented};
use kg_ui_shared::theme::TypeScale as _;
use kg_ui_shared::ui_observe::UiObserveExt as _;
use kg_ui_shared::ui_registry::Facts;

use super::host::{NewThreadPickerSheet, PhoneHost};
use super::widgets::{
    CTA, PhoneExt as _, TAP, empty_state, field_error, grouped, icon, section_label, stacked,
};

pub(super) fn render_new_thread<H: PhoneHost>(
    host: &H,
    dock_bottom: Pixels,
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
        .and_then(|id| projects.iter().find(|project| &project.id == id).copied())
        .or_else(|| projects.first().copied());
    let selectors = render_new_thread_selectors(host, selected_project, cx);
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
                        .pb(px(20.0))
                        .gap(px(16.0))
                        .child(selectors)
                        .child(mode_section)
                        .child(
                            v_flex()
                                .gap(px(6.0))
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
                                    .gap(px(6.0))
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
                        }),
                ),
        )
        .child(render_new_thread_cta(
            draft.submitting,
            submit_disabled,
            dock_bottom,
            cx,
        ))
        .into_any_element()
}

fn render_new_thread_selectors<H: PhoneHost>(
    host: &H,
    selected_project: Option<&kg_domain::Project>,
    cx: &mut Context<H>,
) -> AnyElement {
    let draft = host.new_thread_draft();
    let project_name =
        selected_project.map_or_else(|| "Select project".to_owned(), |p| p.name.clone());
    let candidates = program_candidates(host);
    let selected_program = candidates
        .iter()
        .find(|(cmd, _, _, _)| cmd == &draft.program);
    let program_name = selected_program.map_or_else(
        || program_label(&draft.program),
        |(_, label, _, _)| label.clone(),
    );
    let program_glyph = if draft.link == Link::Acp {
        IconName::Bot
    } else {
        IconName::Terminal
    };
    let project_row = compact_selector_row(
        "phone-new-project-trigger",
        IconName::Folder,
        "Project",
        project_name,
        false,
        cx,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.open_new_thread_picker(NewThreadPickerSheet::Project, cx);
    }))
    .into_any_element();
    let program_row = compact_selector_row(
        "phone-new-program-trigger",
        program_glyph,
        "Program",
        program_name,
        draft.loading_programs,
        cx,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.open_new_thread_picker(NewThreadPickerSheet::Program, cx);
    }))
    .into_any_element();
    grouped(
        "phone-new-selectors",
        stacked(vec![project_row, program_row], cx),
        cx,
    )
}

fn render_new_thread_cta<H: PhoneHost>(
    submitting: bool,
    submit_disabled: bool,
    dock_bottom: Pixels,
    cx: &mut Context<H>,
) -> AnyElement {
    v_flex()
        .id("phone-new-thread-sticky-cta")
        .flex_none()
        .w_full()
        .px(px(16.0))
        .pt(px(10.0))
        .pb(dock_bottom)
        .hair_t(cx)
        .bg(cx.theme().background)
        .child(
            Button::primary(
                "phone-new-thread-start",
                if submitting {
                    "Starting…"
                } else {
                    "Start thread"
                },
            )
            .fill()
            .h(px(CTA))
            .when(submitting, Button::loading)
            .when(submit_disabled, |button| {
                button.disabled("Select a project and connect to start")
            })
            .on_click(cx.listener(|this, _, window, cx| {
                this.start_new_thread(window, cx);
            })),
        )
        .into_any_element()
}

pub(super) fn render_new_thread_picker_sheet<H: PhoneHost>(
    host: &H,
    picker: NewThreadPickerSheet,
    cx: &mut Context<H>,
) -> AnyElement {
    match picker {
        NewThreadPickerSheet::Project => render_project_sheet(host, cx),
        NewThreadPickerSheet::Program => render_program_sheet(host, cx),
    }
}

fn compact_selector_row(
    id: &'static str,
    glyph: IconName,
    label: &'static str,
    value: String,
    loading: bool,
    cx: &App,
) -> kg_ui_shared::ui_registry::Observed<gpui::Stateful<gpui::Div>> {
    let accessible = format!("{label}: {value}");
    h_flex()
        .id(id)
        .w_full()
        .min_h(px(52.0))
        .px(px(14.0))
        .py(px(10.0))
        .gap(px(10.0))
        .items_center()
        .cursor_pointer()
        .ui_observe_as(Facts::button(accessible))
        .child(icon(glyph, 16.0, cx.theme().muted_foreground))
        .child(div().type_body(cx).dim(cx).child(label))
        .child(
            div()
                .grow()
                .text_right()
                .body_ink(cx)
                .strong()
                .ellipsis()
                .child(if loading {
                    format!("{value} · …")
                } else {
                    value
                }),
        )
        .child(icon(
            IconName::ChevronRight,
            15.0,
            cx.theme().muted_foreground,
        ))
}

fn selectable_picker_row(
    id: String,
    glyph: IconName,
    title: String,
    subtitle: Option<String>,
    selected: bool,
    cx: &App,
) -> kg_ui_shared::ui_registry::Observed<gpui::Stateful<gpui::Div>> {
    h_flex()
        .id(ElementId::Name(id.into()))
        .flex_none()
        .w_full()
        .min_h(px(TAP))
        .px(px(14.0))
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

fn render_project_sheet<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let projects = host.model().sorted_projects();
    let selected_project = host
        .new_thread_draft()
        .project_id
        .as_ref()
        .or_else(|| projects.first().map(|project| &project.id));
    let rows: Vec<AnyElement> = projects
        .into_iter()
        .map(|project| {
            let selected = selected_project == Some(&project.id);
            let target = project.id.clone();
            selectable_picker_row(
                format!("phone-new-project-{}", project.id.0),
                IconName::Folder,
                project.name.clone(),
                Some(project.path.to_string_lossy().into_owned()),
                selected,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_new_thread_project(target.clone(), cx);
            }))
            .into_any_element()
        })
        .collect();
    v_flex()
        .gap(px(12.0))
        .child(div().title_ink(cx).child("Select project"))
        .child(
            v_flex()
                .id("phone-new-project-sheet-list")
                .max_h(px(340.0))
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .child(grouped("phone-new-projects", stacked(rows, cx), cx)),
        )
        .into_any_element()
}

fn render_program_sheet<H: PhoneHost>(host: &H, cx: &mut Context<H>) -> AnyElement {
    let draft = host.new_thread_draft();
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
        .gap(px(12.0))
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .child(div().title_ink(cx).child("Select program"))
                .when(draft.loading_programs, |row| {
                    row.child(div().cap_dim(cx).child("Loading…"))
                }),
        )
        .child(
            v_flex()
                .id("phone-new-program-sheet-list")
                .max_h(px(340.0))
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .child(grouped("phone-new-programs", stacked(rows, cx), cx)),
        )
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
        .gap(px(6.0))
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
