use crate::kagan::automations::state::{Page, ROW_CONTEXT};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px, svg,
};
use kg_domain::{Automation, Project, ProjectId, agent_mark, program_label};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::menu::{PopupMenu, PopupMenuItem};
use kg_kit::component::tooltip::Tooltip;
use kg_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use kg_kit::icons::IconName;

use super::sentence;
use crate::design::{Empty, almanac, popover};
use crate::kagan::automations::draft::state::Folder;
use crate::kagan::controls::control;
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use std::collections::HashMap;

pub(super) fn body(page: &Page, window: &Window, cx: &mut Context<Page>) -> Vec<AnyElement> {
    if page.rows.is_empty() {
        return vec![empty(&page.empty_focus, cx)];
    }
    let sidebar_threads = crate::HostClient::global(cx).sidebar(cx).threads;
    let threads: super::runs::ThreadIndex = sidebar_threads
        .iter()
        .map(|thread| (&thread.id, thread))
        .collect();
    let project_names = project_names(&page.projects);
    page.rows
        .iter()
        .enumerate()
        .map(|(index, automation)| {
            let project = project_names
                .get(&automation.project_id)
                .cloned()
                .unwrap_or_else(|| automation.project_id.0.clone());
            row(page, automation, index > 0, &threads, &project, window, cx)
        })
        .collect()
}

fn project_names(projects: &[Project]) -> HashMap<&ProjectId, String> {
    let suffixes = crate::kagan::sidebar::parent_suffixes(projects);
    projects
        .iter()
        .map(|project| {
            let name = match suffixes.get(&project.id) {
                Some(suffix) => format!("{} · {suffix}", project.name),
                None => project.name.clone(),
            };
            (&project.id, name)
        })
        .collect()
}

fn empty(focus: &gpui::FocusHandle, cx: &mut Context<Page>) -> AnyElement {
    Empty::new(
        "automations-empty",
        "No automations yet.",
        "New automation starts one at a time you choose.",
        IconName::Clock,
    )
    .action(
        crate::design::Button::secondary("automations-empty-new", "New automation")
            .focus(focus)
            .on_click(cx.listener(|this, _, window, cx| this.new_one(window, cx))),
    )
    .into_any_element()
}

fn row(
    page: &Page,
    automation: &Automation,
    after_another: bool,
    threads: &super::runs::ThreadIndex,
    project: &str,
    window: &Window,
    cx: &mut Context<Page>,
) -> AnyElement {
    let id = automation.id.clone();
    let name = automation.name.clone();
    let focus = page.row_focus(&automation.id);
    // The row is one Tab stop; its switch and menu join the ring only while the keyboard is in it.
    let ring = if focus.is_some_and(|focus| {
        [&focus.row, &focus.switch, &focus.menu]
            .into_iter()
            .any(|handle| handle.is_focused(window))
    }) {
        Ring::Inside
    } else {
        Ring::Outside
    };
    let fallback = cx.focus_handle();
    let said = sentence_text(automation, project);
    let mut face = h_flex()
        .id(ElementId::Name(format!("automation-{id}").into()))
        .key_context(ROW_CONTEXT)
        .group("automation-row")
        .w_full()
        .h(px(almanac::ROW))
        .min_h(px(almanac::ROW))
        .max_h(px(almanac::ROW))
        .flex_shrink_0()
        .items_center()
        .gap(px(space(SpaceStep::Md, cx)))
        .px(px(space(SpaceStep::Sm, cx)))
        .rounded(cx.theme().radius)
        .when(after_another, |line| {
            line.border_t_1().border_color(cx.theme().border)
        })
        .hover(|line| line.bg(cx.theme().list_hover))
        .child(seal(&automation.program, &id, cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .id(ElementId::Name(format!("automation-name-{id}").into()))
                        .type_body(cx)
                        .font_weight(FontWeight::MEDIUM)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(name.clone()),
                )
                .child(
                    div()
                        .id(ElementId::Name(format!("automation-sentence-{id}").into()))
                        .ui_observe_as(Facts::label("Runs", said.clone()))
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .type_caption(cx)
                        .text_color(cx.theme().muted_foreground)
                        .tooltip({
                            let said = said.clone();
                            move |window, cx| Tooltip::new(said.clone()).build(window, cx)
                        })
                        .child(sentence::row(automation, project, cx)),
                ),
        )
        .child(super::runs::constellation(automation, threads, cx))
        .child(switch(
            automation,
            ring,
            focus.map_or(&fallback, |focus| &focus.switch),
            cx,
        ))
        .child(menu(
            automation,
            Pick::Open,
            ring,
            focus.map(|focus| &focus.menu),
            cx,
        ));
    let facts = Facts {
        name: name.into(),
        value: Some(said.into()),
        focus: focus.map(|focus| focus.row.clone()),
        ..Facts::button("Open automation")
    };
    if let Some(focus) = focus {
        face = face.track_focus(&focus.row);
    }
    face.on_click(cx.listener(move |this, _, window, cx| {
        let picked = this.rows.iter().find(|row| row.id == id).cloned();
        if let Some(automation) = picked {
            this.open_one(automation, false, window, cx);
        }
    }))
    .ui_observe_as(facts)
    .into_any_element()
}

// The row's leading mark: the agent's own glyph in a plain circle until the Seal lane draws the
// rim that tells the state.
fn seal(program: &str, id: &kg_domain::AutomationId, cx: &App) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let mark: AnyElement = if let Some((_, path)) = agent_mark(program) {
        svg()
            .path(path)
            .size(px(almanac::SEAL_MARK))
            .text_color(muted)
            .into_any_element()
    } else if let Some(bytes) =
        crate::HostClient::try_global(cx).and_then(|client| client.saved_icon_for_line(program, cx))
    {
        Icon::default()
            .data(bytes.as_ref())
            .with_size(px(almanac::SEAL_MARK))
            .text_color(muted)
            .into_any_element()
    } else if crate::kagan::picker::mark::is_acp_program(program, cx) {
        Icon::new(IconName::MessagesSquare)
            .with_size(px(almanac::SEAL_MARK))
            .text_color(muted)
            .into_any_element()
    } else {
        Icon::new(IconName::SquareTerminal)
            .with_size(px(almanac::SEAL_MARK))
            .text_color(muted)
            .into_any_element()
    };
    let name = SharedString::from(program_label(program));
    let tip = name.clone();
    div()
        .id(ElementId::Name(format!("automation-seal-{id}").into()))
        .flex_shrink_0()
        .size(px(almanac::SEAL))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(cx.theme().border)
        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
        .child(mark)
        .ui_report_as(Facts::label(name.clone(), name))
        .into_any_element()
}

// The switch rests drawn on its row, and joins the Tab order only while the keyboard is in the row.
// It is our own focusable control around the design's switch, because the kit's switch keeps a handle the
// page cannot track: Tab reaches it, Space toggles it, and its click never opens the row.
pub(super) fn switch(
    automation: &Automation,
    ring: Ring,
    focus: &gpui::FocusHandle,
    cx: &mut Context<Page>,
) -> AnyElement {
    let paused = automation.paused;
    let id = automation.id.clone();
    let clicked = automation.clone();
    let keyed = automation.clone();
    let name = if paused {
        format!("Resume {}", automation.name)
    } else {
        format!("Pause {}", automation.name)
    };
    div()
        .id(ElementId::Name(format!("automation-switch-{id}").into()))
        .flex_shrink_0()
        .ui_container()
        .child(
            div()
                .id(ElementId::Name(format!("automation-pause-{id}").into()))
                .track_focus(focus)
                .tab_index(0)
                .tab_stop(ring == Ring::Inside)
                .focus_visible(|line| line.border_1().border_color(cx.theme().ring))
                .cursor_pointer()
                .ui_report_as(Facts {
                    role: Role::Switch,
                    selected: Some(!paused),
                    focus: Some(focus.clone()),
                    ..Facts::button(name)
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.toggle(&clicked, window, cx);
                }))
                .on_key_down(
                    cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key != "space" && event.keystroke.key != "enter" {
                            return;
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                        this.toggle(&keyed, window, cx);
                    }),
                )
                .child(popover::switch(
                    if paused {
                        popover::Switch::Off
                    } else {
                        popover::Switch::On
                    },
                    cx,
                )),
        )
        .into_any_element()
}

#[derive(Clone, Copy)]
pub(super) enum Pick {
    Open,
    Here,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ring {
    Inside,
    Outside,
}

pub(super) fn menu(
    automation: &Automation,
    pick: Pick,
    ring: Ring,
    focus: Option<&gpui::FocusHandle>,
    cx: &mut Context<Page>,
) -> AnyElement {
    let id = automation.id.clone();
    let page = cx.entity().downgrade();
    let run = automation.clone();
    let history = automation.clone();
    let edit = automation.clone();
    let delete = automation.clone();
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        let target = page.clone();
        let picked = run.clone();
        let menu = menu
            .item(
                action_item("automation-run", "Run now").on_click(move |_, window, cx| {
                    _ = target.update(cx, |page, cx| {
                        page.run_now(picked.id.clone(), window, cx);
                    });
                }),
            )
            .item(action_item("automation-history", "History").on_click({
                let page = page.clone();
                let automation = history.clone();
                move |_, window, cx| {
                    _ = page.update(cx, |page, cx| match pick {
                        Pick::Open => page.open_one(automation.clone(), true, window, cx),
                        Pick::Here => page.show_runs(true, cx),
                    });
                }
            }));
        let menu = match pick {
            Pick::Open => menu.item(action_item("automation-edit", "Edit").on_click({
                let page = page.clone();
                let automation = edit.clone();
                move |_, window, cx| {
                    _ = page.update(cx, |page, cx| {
                        page.open_one(automation.clone(), false, window, cx);
                    });
                }
            })),
            Pick::Here => menu,
        };
        menu.separator().item(
            action_item("automation-delete", "Delete")
                .danger()
                .on_click({
                    let page = page.clone();
                    let automation = delete.clone();
                    move |_, window, cx| {
                        _ = page.update(cx, |_, cx| {
                            Page::delete(automation.id.clone(), &automation.name, window, cx);
                        });
                    }
                }),
        )
    };
    let name = format!("Actions for {}", automation.name);
    let mut trigger = crate::design::IconButton::new(
        format!("button-automation-menu-{id}"),
        IconName::Ellipsis,
        name.clone(),
    )
    .tooltip("Automation actions")
    .menu(menu);
    if ring != Ring::Inside {
        trigger = trigger.skip_tab();
    }
    if let Some(focus) = focus {
        trigger = trigger.focus(focus);
    }
    div()
        .id(ElementId::Name(format!("automation-menu-{id}").into()))
        .flex_shrink_0()
        .on_click(|_, _, cx| cx.stop_propagation())
        .ui_report_as(Facts {
            focus: focus.cloned(),
            ..Facts::button(name)
        })
        .child(trigger)
        .into_any_element()
}

// A menu row with one action, named the way every other menu row is named.
fn action_item(id: &'static str, label: &'static str) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        control(
            id,
            Facts {
                role: Role::MenuItem,
                ..Facts::button(label)
            },
            div().child(label),
        )
    })
    .accessibility_label(label)
}

// The sentence as one string, for the row's reported value.
fn sentence_text(automation: &Automation, project: &str) -> String {
    let (before, value, after) = sentence::schedule(automation);
    let program = program_label(&automation.program);
    let folder = Folder::from_spec(&automation.environment).words(project);
    [before, &value, after, "·", &program, "in", &folder]
        .into_iter()
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
