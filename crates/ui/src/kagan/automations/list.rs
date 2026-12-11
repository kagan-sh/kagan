//! The list: every automation as one sentence row, its last runs, and the switch that pauses it.

use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px, svg,
};
use kg_domain::{Automation, Thread, acp_command, agent_mark, program_label};

use super::Page;
use super::sentence;
use super::words::Folder;
use crate::design::{Empty, almanac, popover};
use crate::kagan::controls::{control, reported};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

/// Every row, or the one empty state when there is nothing to list.
pub(super) fn body(page: &Page, window: &Window, cx: &mut Context<Page>) -> Vec<AnyElement> {
    if page.rows.is_empty() {
        return vec![empty(&page.empty_focus, cx)];
    }
    page.rows
        .iter()
        .enumerate()
        .map(|(index, automation)| row(page, automation, index > 0, window, cx))
        .collect()
}

fn empty(focus: &gpui_kit::FocusHandle, cx: &mut Context<Page>) -> AnyElement {
    Empty::new(
        "automations-empty",
        "No automations yet.",
        "New automation starts one at a time you choose.",
        IconName::Clock,
    )
    .action(reported(
        "automations-empty-new",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button("New automation")
        },
        Button::new("button-automations-empty-new")
            .small()
            .outline()
            .label("New automation")
            .track_focus(focus)
            .on_click(cx.listener(|this, _, window, cx| this.new_one(window, cx))),
    ))
    .into_any_element()
}

fn row(
    page: &Page,
    automation: &Automation,
    after_another: bool,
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
    let threads = threads(cx);
    let project = page.project_name(&automation.project_id);
    let said = sentence_text(automation, &project);
    let mut face = h_flex()
        .id(ElementId::Name(format!("automation-{id}").into()))
        .key_context(super::ROW_CONTEXT)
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
                        .child(sentence::row(automation, &project, cx)),
                ),
        )
        .child(super::runs::constellation(automation, &threads, cx))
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
        name: name.clone().into(),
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
    } else if acp_command(program).is_some() {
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
    focus: &gpui_kit::FocusHandle,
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
                .on_key_down(cx.listener(
                    move |this, event: &gpui_kit::KeyDownEvent, window, cx| {
                        if event.keystroke.key != "space" && event.keystroke.key != "enter" {
                            return;
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                        this.toggle(&keyed, window, cx);
                    },
                ))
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

/// Which page a menu is drawn on: the list, or the automation's own page.
#[derive(Clone, Copy)]
pub(super) enum Pick {
    /// The list: History and Edit open the automation's page.
    Open,
    /// The automation's page: History lists its runs here.
    Here,
}

/// Whether a row's switch and menu are in the Tab order: only while the keyboard is in that row.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ring {
    Inside,
    Outside,
}

/// The one menu an automation keeps: everything a person does to it but open it.
pub(super) fn menu(
    automation: &Automation,
    pick: Pick,
    ring: Ring,
    focus: Option<&gpui_kit::FocusHandle>,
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
                        _ = page.update(cx, |page, cx| {
                            page.delete(automation.id.clone(), window, cx);
                        });
                    }
                }),
        )
    };
    let name = format!("Actions for {}", automation.name);
    let mut trigger = Button::new(ElementId::Name(
        format!("button-automation-menu-{id}").into(),
    ))
    .small()
    .ghost()
    .icon(IconName::Ellipsis)
    .accessibility_label(name.clone())
    .tooltip("Automation actions")
    .tab_stop(ring == Ring::Inside);
    if let Some(focus) = focus {
        trigger = trigger.track_focus(focus);
    }
    let trigger = trigger.dropdown_menu(menu);
    div()
        .id(ElementId::Name(format!("automation-menu-{id}").into()))
        .flex_shrink_0()
        .child(
            div()
                .id(ElementId::Name(format!("automation-menu-{id}").into()))
                .on_click(|_, _, cx| cx.stop_propagation())
                .ui_report_as(Facts {
                    focus: focus.cloned(),
                    ..Facts::button(name)
                })
                .child(trigger),
        )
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

fn threads(cx: &App) -> Vec<Thread> {
    kg_core::Workspace::global(cx).read(cx).sidebar(cx).threads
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
