//! The sentence: one automation in words, the brackets that change it, and what it still needs.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Window, div, px,
};
use kg_domain::{
    Automation, AutomationTime, Clock, Link, Project, ProjectKind, acp_command, program_label,
};

use super::Page;
use super::draft::Draft;
use super::runs::when;
use super::when::{kind_bracket, time_controls};
use super::words::Folder;

use crate::design::{Field, almanac, flush_input};
use crate::kagan::controls::{choice_item, reported};
use crate::theme::{SpaceStep, control_height, mono_font, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

/// The form's fields: the one line that says the automation, then the labelled rows it is made of.
pub(super) fn fields(
    edit: &Draft,
    project: Option<&Project>,
    programs: &[String],
    window: &Window,
    cx: &mut Context<Page>,
) -> AnyElement {
    let kind_of = project.map_or(ProjectKind::Standard, |project| project.kind);
    let name = project.map_or("the project folder", |project| project.name.as_str());
    let agent = acp_command(edit.program().read(cx).value().trim()).is_some();
    let when = Field::new("automation-when-field").label("When").render(
        h_flex()
            .w_full()
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(kind_bracket(edit, edit.kind(), cx))
            .child(time_controls(edit, edit.kind(), window, cx)),
        cx,
    );
    let agent_field = Field::new("automation-agent-field").label("Agent").render(
        h_flex()
            .w_full()
            .items_center()
            .gap(px(space(SpaceStep::Sm, cx)))
            .child(program_bracket(edit, programs, cx))
            .children(agent.then(|| link(edit, cx))),
        cx,
    );
    let folder = Field::new("automation-folder-field")
        .label("Folder")
        .render(
            h_flex()
                .w_full()
                .items_center()
                .child(folder_bracket(edit, kind_of, name, cx)),
            cx,
        );
    v_flex()
        .id("automation-fields")
        .w_full()
        .gap(px(space(SpaceStep::Lg, cx)))
        .child(when)
        .child(agent_field)
        .child(folder)
        .into_any_element()
}

/// The automation in one line, read from the draft: the time, the program and the folder.
pub(super) fn summary(edit: &Draft, project: &str, cx: &App) -> String {
    let value = edit.value().read(cx).value().trim().to_owned();
    let program = edit.program().read(cx).value().trim().to_owned();
    let agent = if program.is_empty() {
        "a program".to_owned()
    } else {
        program_label(&program)
    };
    let when = if value.is_empty() {
        "Pick a time".to_owned()
    } else {
        edit.kind().when(&value)
    };
    format!("{when} · {agent} · {}", edit.folder().words(project))
}

/// Run as: Chat or Terminal, for a program that can run as a chat.
fn link(edit: &Draft, cx: &mut Context<Page>) -> AnyElement {
    let link = edit.link();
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
    let focus = edit.link_focus();
    let trigger = super::sentence::quiet(label, &focus, cx)
        .h(px(control_height(cx)))
        .tooltip("Run as")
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

// The program: its label at rest, or its own line when the person types one.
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
pub(super) fn bracket<M>(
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

pub(super) fn word(text: &str, size: f32, cx: &App) -> AnyElement {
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
        AutomationTime::Cron { expression } => cron_schedule(expression),
        AutomationTime::Once { at } => ("Once", when(*at), ""),
    }
}

/// The words for a cron expression that is one clock every day or every weekday. Any other
/// expression stays `Cron <expression>`, so the reader never claims words it cannot read.
pub(super) fn cron_schedule(expression: &str) -> (&'static str, String, &'static str) {
    let fallback = ("Cron", expression.to_owned(), "");
    let fields: Vec<&str> = expression.split_whitespace().collect();
    let [minute, hour, day, month, weekday] = fields.as_slice() else {
        return fallback;
    };
    if *day != "*" || *month != "*" {
        return fallback;
    }
    let (Ok(minute), Ok(hour)) = (minute.parse::<u8>(), hour.parse::<u8>()) else {
        return fallback;
    };
    if hour >= 24 || minute >= 60 {
        return fallback;
    }
    let clock = Clock { hour, minute }.to_string();
    match *weekday {
        "*" => ("Every day at", clock, ""),
        "1-5" => ("Every weekday at", clock, ""),
        _ => fallback,
    }
}
