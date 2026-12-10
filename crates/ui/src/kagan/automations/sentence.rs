//! The sentence: one automation in words, the brackets that change it, and what it still needs.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{FocusableExt as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Focusable as _, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use kg_domain::{
    Automation, AutomationTime, Clock, Project, ProjectKind, acp_command, program_label,
};

use super::Page;
use super::draft::Draft;
use super::runs::when;
use super::words::{Folder, Kind};
use crate::design::{almanac, flush_input};
use crate::kagan::controls::{choice_item, reported};
use crate::theme::{SpaceStep, TypeScale as _, control_height, mono_font, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

/// The sentence at the top of one automation, editable where it stands.
pub(super) fn page(
    edit: &Draft,
    project: Option<&Project>,
    programs: &[String],
    window: &Window,
    cx: &mut Context<Page>,
) -> AnyElement {
    let kind_of = project.map_or(ProjectKind::Standard, |project| project.kind);
    let name = project.map_or("the project folder", |project| project.name.as_str());
    let size = crate::theme::type_title(cx);
    let kind = edit.kind();
    let (_, after) = kind.words();
    let words = h_flex()
        .w_full()
        .flex_wrap()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(kind_bracket(edit, kind, cx))
        .child(value_control(edit, kind, window, cx))
        .children((!after.is_empty()).then(|| word(after, size, cx)))
        .child(word("run", size, cx))
        .child(program_bracket(edit, programs, cx))
        .child(word("in", size, cx))
        .child(folder_bracket(edit, kind_of, name, cx))
        .child(word("and send:", size, cx));
    let missing = edit.missing(cx).map(|missing| {
        div()
            .id("automation-missing")
            .ui_observe_as(Facts::label("The sentence is missing", missing.words()))
            .type_caption(cx)
            .text_color(cx.theme().muted_foreground)
            .child(missing.words())
    });
    v_flex()
        .id("automation-sentence")
        .w_full()
        .min_w_0()
        .gap(px(space(SpaceStep::Sm, cx)))
        .child(words)
        .children(missing)
        .into_any_element()
}

/// What the schedule's bracket calls itself: the words its kind puts before the value.
fn kind_bracket(edit: &Draft, kind: Kind, cx: &mut Context<Page>) -> AnyElement {
    let page = cx.entity().downgrade();
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        Kind::ALL.into_iter().fold(menu, |menu, choice| {
            let page = page.clone();
            menu.item(
                choice_item(
                    format!("automation-when-{}", choice.menu()),
                    choice.menu().to_owned(),
                    choice == kind,
                )
                .on_click(move |_, window, cx| {
                    _ = page.update(cx, |page, cx| {
                        if let Some(open) = &mut page.open {
                            open.edit.set_kind(choice, window, cx);
                        }
                        cx.notify();
                    });
                }),
            )
        })
    };
    bracket(
        "automation-when-kind",
        kind.words().0,
        "When it runs",
        kind.menu().to_owned(),
        &edit.kind_focus(),
        menu,
        cx,
    )
}

/// The value itself: a clock, an interval or an expression, typed where the sentence reads it.
fn value_control(edit: &Draft, kind: Kind, window: &Window, cx: &mut Context<Page>) -> AnyElement {
    let width = match kind {
        Kind::Every | Kind::Once => almanac::MINUTES,
        Kind::Daily | Kind::Weekdays => almanac::CLOCK,
        Kind::Cron => almanac::CRON,
    };
    let state = edit.value();
    let focused = state.focus_handle(cx).is_focused(window);
    let muted = cx.theme().muted_foreground;
    let ring = cx.theme().ring;
    let input = Input::new(state)
        .id(ElementId::Name("automation-when-input".into()))
        .bordered(false)
        .focus_ring(false)
        .bg(cx.theme().background)
        .text_size(px(crate::theme::type_title(cx)))
        .font(mono_font(cx))
        .w(px(width))
        .h(px(control_height(cx)));
    // The value closes the words before it, so the comma follows the bracket rather than them.
    let comma = kind.words().1.is_empty();
    h_flex()
        .gap_0()
        .items_center()
        .child(
            div()
                .id("automation-when")
                .ui_observe_as(Facts::input("When it runs", state, cx))
                .w(px(width))
                .h(px(control_height(cx)))
                .flex_shrink_0()
                .overflow_hidden()
                .when(focused, gpui_kit::Styled::border_b_2)
                .when(!focused, gpui_kit::Styled::border_b_1)
                .border_color(if focused { ring } else { muted })
                .child(input.h_full()),
        )
        .when(comma, |line| {
            line.child(word(",", crate::theme::type_title(cx), cx))
        })
        .into_any_element()
}

/// The program: its label at rest, or its own line when the person types one.
fn program_bracket(edit: &Draft, programs: &[String], cx: &mut Context<Page>) -> AnyElement {
    let state = edit.program();
    let line = state.read(cx).value().trim().to_owned();
    if edit.custom() {
        return program_line(edit, programs, cx);
    }
    let label = if line.is_empty() {
        "Pick a program".to_owned()
    } else {
        program_label(&line)
    };
    let page = cx.entity().downgrade();
    let current = line.clone();
    let choices = programs.to_vec();
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        // A scrolled menu opens on its checked row, so the program in force leads and Custom
        // command… comes right under it, above the fold, instead of after a list too long to show.
        let mut rest = choices.clone();
        let lead = rest
            .iter()
            .position(|program| program_label(program) == program_label(&current))
            .map(|index| rest.remove(index));
        let item = |program: String| {
            let page = page.clone();
            let chosen = program.clone();
            let selected = program_label(&program) == program_label(&current);
            choice_item(
                format!("automation-program-{program}"),
                program_label(&program),
                selected,
            )
            .on_click(move |_, window, cx| {
                _ = page.update(cx, |page, cx| {
                    if let Some(open) = &mut page.open {
                        let state = open.edit.program().clone();
                        state.update(cx, |state, cx| {
                            state.set_value(chosen.clone(), window, cx);
                        });
                        let run_as = if acp_command(&chosen).is_some() {
                            open.edit.link()
                        } else {
                            kg_domain::Link::Terminal
                        };
                        open.edit.set_link(run_as);
                    }
                    cx.notify();
                });
            })
        };
        let mut menu = menu.scrollable(true);
        if let Some(lead) = lead {
            menu = menu.item(item(lead));
        }
        let page = page.clone();
        let menu = menu.item(
            action_item("automation-program-custom", "Custom command…").on_click(
                move |_, window, cx| {
                    _ = page.update(cx, |page, cx| {
                        let Some(open) = &mut page.open else {
                            return;
                        };
                        open.edit.set_custom(true);
                        let focus = open.edit.program_line_focus(cx);
                        window.focus(&focus, cx);
                        cx.notify();
                    });
                },
            ),
        );
        if rest.is_empty() {
            return menu;
        }
        rest.into_iter()
            .fold(menu.separator(), |menu, program| menu.item(item(program)))
    };
    bracket(
        "automation-program",
        label,
        "Run",
        line,
        &edit.program_focus(),
        menu,
        cx,
    )
}

// The program line itself, for a command no installed program has. Its `…` goes back to the
// installed list, so a line of its own is never a one-way door.
fn program_line(edit: &Draft, programs: &[String], cx: &mut Context<Page>) -> AnyElement {
    let state = edit.program();
    let width = almanac::PROGRAM;
    let muted = cx.theme().muted_foreground;
    let input = flush_input(state)
        .id(ElementId::Name("automation-program-input".into()))
        .bg(cx.theme().background)
        .text_size(px(crate::theme::type_body(cx)))
        .font(mono_font(cx));
    let mut line = h_flex().gap_0().items_center().child(
        div()
            .id("automation-program")
            .ui_observe_as(Facts::input("Run", state, cx))
            .w(px(width))
            .border_b_1()
            .border_dashed()
            .border_color(muted)
            .child(input),
    );
    if !programs.is_empty() {
        let page = cx.entity().downgrade();
        let choices = programs.to_vec();
        let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
            choices.iter().fold(menu.scrollable(true), |menu, program| {
                let page = page.clone();
                let chosen = program.clone();
                menu.item(
                    choice_item(
                        format!("automation-program-{program}"),
                        program_label(program),
                        false,
                    )
                    .on_click(move |_, window, cx| {
                        _ = page.update(cx, |page, cx| {
                            if let Some(open) = &mut page.open {
                                let state = open.edit.program().clone();
                                state.update(cx, |state, cx| {
                                    state.set_value(chosen.clone(), window, cx);
                                });
                                let run_as = if acp_command(&chosen).is_some() {
                                    open.edit.link()
                                } else {
                                    kg_domain::Link::Terminal
                                };
                                open.edit.set_link(run_as);
                                open.edit.set_custom(false);
                            }
                            cx.notify();
                        });
                    }),
                )
            })
        };
        line = line.child(reported(
            "automation-program-pick",
            Facts {
                focus: Some(edit.program_pick_focus()),
                ..Facts::button("Pick an installed program")
            },
            Button::new("button-automation-program-pick")
                .small()
                .ghost()
                .icon(gpui_kit::assets::IconName::Ellipsis)
                .track_focus(&edit.program_pick_focus())
                .tab_stop(true)
                .tooltip("Pick an installed program")
                .dropdown_menu(menu),
        ));
    }
    line.into_any_element()
}

fn folder_bracket(
    edit: &Draft,
    kind: ProjectKind,
    project: &str,
    cx: &mut Context<Page>,
) -> AnyElement {
    let folder = edit.folder().clone();
    let shown = folder.clone();
    let thread = edit.thread();
    let page = cx.entity().downgrade();
    let mut choices = if kind == ProjectKind::Personal {
        vec![Folder::Personal]
    } else {
        vec![Folder::Project, Folder::Worktree]
    };
    if let Some(id) = thread {
        choices.push(Folder::Thread(id));
    }
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        choices.iter().fold(menu, |menu, choice| {
            let page = page.clone();
            let value = choice.clone();
            let selected = choice == &folder;
            menu.item(
                choice_item(
                    format!("automation-folder-{}", choice.menu()),
                    choice.menu().to_owned(),
                    selected,
                )
                .on_click(move |_, _, cx| {
                    _ = page.update(cx, |page, cx| {
                        if let Some(open) = &mut page.open {
                            open.edit.set_folder(value.clone());
                        }
                        cx.notify();
                    });
                }),
            )
        })
    };
    let words = shown.words(project);
    bracket(
        "automation-folder",
        words.clone(),
        "Folder",
        words,
        &edit.folder_focus(),
        menu,
        cx,
    )
}

/// The sentence's one quiet control: its words in ink over a dashed hairline, with its own Tab
/// stop. The brackets, the link and `All runs` wear it, so a door reads as a door.
pub(super) fn quiet(
    label: impl Into<SharedString>,
    focus: &gpui_kit::FocusHandle,
    cx: &App,
) -> Button {
    let label: SharedString = label.into();
    quiet_as(
        ElementId::Name(format!("button-quiet-{label}").into()),
        label,
        focus,
        cx,
    )
}

// The same door under an id of its own, for a label a person can set.
pub(super) fn quiet_as(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    focus: &gpui_kit::FocusHandle,
    cx: &App,
) -> Button {
    Button::new(id)
        .text()
        .label(label)
        .border_b_1()
        .border_dashed()
        .border_color(cx.theme().muted_foreground)
        .track_focus(focus)
        .tab_stop(true)
}

/// One quiet bracket: a word of the sentence that opens its own small menu.
fn bracket<M>(
    id: &'static str,
    label: impl Into<SharedString>,
    name: &'static str,
    spoken: String,
    focus: &gpui_kit::FocusHandle,
    menu: M,
    cx: &mut Context<Page>,
) -> AnyElement
where
    M: Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
{
    let trigger = quiet(label, focus, cx)
        .h(px(control_height(cx)))
        .tooltip(name)
        .dropdown_menu(menu);
    div()
        .id(id)
        .ui_report_as(Facts {
            value: Some(spoken.into()),
            focus: Some(focus.clone()),
            ..Facts::button(name)
        })
        .child(trigger)
        .into_any_element()
}

// A menu row with one action, named the way every other menu row is named.
fn action_item(id: &'static str, label: &'static str) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        div()
            .id(id)
            .ui_observe_as(Facts {
                role: gpui_kit::Role::MenuItem,
                ..Facts::button(label)
            })
            .child(label)
    })
    .accessibility_label(label)
}

fn word(text: &str, size: f32, cx: &App) -> AnyElement {
    div()
        .text_size(px(size))
        .text_color(cx.theme().muted_foreground)
        .child(text.to_owned())
        .into_any_element()
}

fn mono(text: &str, size: f32, color: Hsla, cx: &App) -> AnyElement {
    div()
        .text_size(px(size))
        .font(mono_font(cx))
        .text_color(color)
        .child(SharedString::from(text.to_owned()))
        .into_any_element()
}

/// The list's sentence: the same automation said in one line.
pub(super) fn row(automation: &Automation, project: &str, cx: &App) -> AnyElement {
    let size = crate::theme::type_caption(cx);
    let muted = cx.theme().muted_foreground;
    let (before, value, after) = schedule(automation);
    let mut head = vec![word(before, size, cx), mono(&value, size, muted, cx)];
    if !after.is_empty() {
        head.push(word(after, size, cx));
    }
    head.push(word("·", size, cx));
    // What runs it and where keeps one line: it is the tail that gives way when the row is
    // narrow, so the time always stays whole and the whole sentence is the row's tooltip.
    let tail = format!(
        "{} in {}",
        program_label(&automation.program),
        Folder::from_spec(&automation.environment).words(project)
    );
    h_flex()
        .min_w_0()
        .items_center()
        .gap(px(space(SpaceStep::Xs, cx)))
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(space(SpaceStep::Xs, cx)))
                .children(head),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .overflow_hidden()
                .text_ellipsis()
                .text_size(px(size))
                .text_color(muted)
                .child(tail),
        )
        .into_any_element()
}

/// A schedule as the words around its value, so the list and the page say one sentence.
pub(super) fn schedule(automation: &Automation) -> (&'static str, String, &'static str) {
    let clock = |hour: u8, minute: u8| Clock { hour, minute }.to_string();
    match &automation.time {
        AutomationTime::Every { minutes } => ("Every", minutes.to_string(), "minutes"),
        AutomationTime::Daily { hour, minute } => ("Every day at", clock(*hour, *minute), ""),
        AutomationTime::Weekdays { hour, minute } => {
            ("Every weekday at", clock(*hour, *minute), "")
        }
        AutomationTime::Cron { expression } => ("Cron", expression.clone(), ""),
        AutomationTime::Once { at } => ("Once", when(*at), ""),
    }
}
