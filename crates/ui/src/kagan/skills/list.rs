use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{FocusableExt as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Focusable as _, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use kg_domain::{Skill, SkillSource, SkillTemplate};

use super::{LeaveSkills, New, Page, Save, Sort};
use crate::design;
use crate::design::{Empty, PageClose, PageHeader};
use crate::kagan::controls::{hint, note, reported};
use crate::theme::{SpaceScale as _, SpaceStep, TypeScale as _, fixed, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::scroll::ScrollableElement as _;

pub(super) fn render(page: &Page, window: &mut Window, cx: &mut Context<Page>) -> AnyElement {
    let skills = page.visible(cx);
    let muted = cx.theme().muted_foreground;
    let body = if page.listing.is_none() {
        note("skills-loading", "Loading skills…", muted, cx)
    } else if page.listing.as_ref().is_some_and(Vec::is_empty) {
        Empty::new(
            "skills-empty",
            "No skills yet.",
            "Make one with New skill.",
            gpui_kit::assets::IconName::BookOpen,
        )
        .page()
        .into_any_element()
    } else if skills.is_empty() && page.query_is_empty(cx) && page.yours_is_empty() {
        let line = if page.new.is_some() {
            "Describe the first one above."
        } else {
            "Make one with New skill."
        };
        Empty::new(
            "skills-empty",
            "No skills of your own yet.",
            line,
            gpui_kit::assets::IconName::BookOpen,
        )
        .page()
        .into_any_element()
    } else if skills.is_empty() {
        Empty::new(
            "skills-empty",
            "No skills match.",
            "Clear the search or the filter.",
            gpui_kit::assets::IconName::BookOpen,
        )
        .page()
        .into_any_element()
    } else {
        v_flex()
            .id("skills-list")
            .w_full()
            .border_1()
            .border_color(cx.theme().border)
            .rounded(cx.theme().radius)
            .children(
                skills
                    .iter()
                    .map(|skill| row(skill, window, cx).into_any_element()),
            )
            .into_any_element()
    };
    v_flex()
        .overflow_y_scrollbar()
        .id("skills-page")
        .size_full()
        .min_h_0()
        .p_xl(cx)
        .gap(gpui_kit::px(space(SpaceStep::Md, cx)))
        .child(header(window, cx))
        .child(toolbar(page, window, cx))
        .when_some(page.new.clone(), |this, new| match new {
            New::Ask(input) => this
                .child(ask_form(page, &input, window, cx))
                .child(hint(
                    "skills-build-hint",
                    "Starts a Personal thread with your agent, which writes the skill and checks it. Press Enter in the thread to send it.",
                    cx.theme().muted_foreground,
                    cx,
                )),
            New::Blank(input) => this.child(create_form(page, &input, window, cx)),
        })
        .when_some(page.notice.clone(), |this, notice| {
            this.child(note("skills-notice", notice, cx.theme().danger, cx))
        })
        .children(page.errors.iter().enumerate().map(|(index, error)| {
            div()
                .id(("skills-error", index))
                .type_caption(cx)
                .text_color(cx.theme().danger)
                .child(format!("Skipped: {error}"))
        }))
        .child(body)
        .into_any_element()
}

fn header(window: &mut Window, cx: &mut Context<Page>) -> impl IntoElement {
    let close = crate::kagan::tab_stop(window, cx, "skills-close-focus");
    let page = cx.entity().downgrade();
    PageHeader::new("skills-title", "Skills")
        .subtitle(
            "The skills kagan gives every agent: built into kagan, from plugins, and the ones you \
             wrote. A thread gets this same list.",
        )
        .close(PageClose::run("skills-close", close, move |_, cx| {
            _ = page.update(cx, |_, cx| cx.emit(LeaveSkills));
        }))
}

const FILTERS: [Option<SkillSource>; 5] = [
    None,
    Some(SkillSource::Bundled),
    Some(SkillSource::Plugin),
    Some(SkillSource::User),
    Some(SkillSource::Project),
];

const SORTS: [(Sort, bool); 4] = [
    (Sort::Name, false),
    (Sort::Name, true),
    (Sort::Source, false),
    (Sort::Source, true),
];

const TEMPLATES: [SkillTemplate; 4] = [
    SkillTemplate::Blank,
    SkillTemplate::ReviewPr,
    SkillTemplate::ReleaseNotes,
    SkillTemplate::DebugTest,
];

fn toolbar(page: &Page, window: &mut Window, cx: &mut Context<Page>) -> impl IntoElement {
    // While a row is open, its own action is the filled one; this button only reopens it.
    let focus = crate::kagan::tab_stop(window, cx, "skills-new-focus");
    let new = Button::new("skills-new-button")
        .small()
        .label("New skill")
        .track_focus(&focus)
        .on_click(cx.listener(|this, _, window, cx| this.start_ask(window, cx)));
    let new = if page.new.is_some() {
        new.ghost()
    } else {
        new.primary()
    };
    h_flex()
        .gap(gpui_kit::px(space(SpaceStep::Sm, cx)))
        .child(
            div().flex_1().min_w_0().child(
                div()
                    .id("skills-search")
                    .ui_observe_as(Facts::input("Search skills", &page.query, cx))
                    .child(Input::new(&page.query).small()),
            ),
        )
        .child(filter_menu(page, window, cx))
        .child(sort_menu(page, window, cx))
        .child(reported(
            "skills-new",
            Facts {
                focus: Some(focus),
                ..Facts::button("New skill")
            },
            new,
        ))
}

// The main path: one question, then a Personal thread whose agent writes and checks the skill.
fn ask_form(
    page: &Page,
    input: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
    window: &mut Window,
    cx: &mut Context<Page>,
) -> AnyElement {
    let blank_focus = crate::kagan::tab_stop(window, cx, "skills-blank-focus");
    let build_focus = crate::kagan::tab_stop(window, cx, "skills-build-focus");
    let actions = vec![
        reported(
            "skills-blank",
            Facts {
                focus: Some(blank_focus.clone()),
                ..Facts::button("Create blank")
            },
            Button::new("skills-blank-button")
                .small()
                .ghost()
                .label("Create blank")
                .track_focus(&blank_focus)
                .on_click(cx.listener(|this, _, window, cx| this.start_blank(window, cx))),
        )
        .into_any_element(),
        reported(
            "skills-build",
            Facts {
                focus: Some(build_focus.clone()),
                ..Facts::button("Build skill")
            },
            Button::new("skills-build-button")
                .small()
                .primary()
                .label("Build skill")
                .track_focus(&build_focus)
                .on_click(cx.listener(|this, _, _, cx| this.build(cx))),
        )
        .into_any_element(),
    ];
    design::inline_form(
        "skills-ask-form",
        vec![
            (
                "Describe",
                field("skills-ask", "What should the skill do?", input, window, cx),
            ),
            ("Save in", scope_row(page, window, cx)),
        ],
        actions,
        cx,
    )
}

// The reason the Project row is off, under both new-skill rows.
fn scope_reason(cx: &App) -> AnyElement {
    hint(
        "skills-scope-reason",
        "Save in Project needs a project. Pick one in the project list.",
        cx.theme().muted_foreground,
        cx,
    )
}

fn filter_menu(page: &Page, window: &mut Window, cx: &mut Context<Page>) -> impl IntoElement {
    let label = format!("Filter: {}", filter_label(page.filter));
    let current = page.filter;
    let counts = FILTERS.map(|filter| page.count(filter));
    let weak = cx.entity().downgrade();
    let focus = crate::kagan::tab_stop(window, cx, "skills-filter-focus");
    reported(
        "skills-filter",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button(label.clone())
        },
        Button::new("skills-filter-button")
            .small()
            .outline()
            .label(label)
            .track_focus(&focus)
            .dropdown_menu(move |menu, _, _| {
                FILTERS.iter().zip(counts).enumerate().fold(
                    menu,
                    |menu, (index, (&filter, count))| {
                        let weak = weak.clone();
                        menu.item(menu_item(
                            format!("skills-filter-{index}"),
                            format!("{} ({count})", filter_label(filter)),
                            current == filter,
                            false,
                            move |cx| _ = weak.update(cx, |page, cx| page.set_filter(filter, cx)),
                        ))
                    },
                )
            }),
    )
}

fn sort_menu(page: &Page, window: &mut Window, cx: &mut Context<Page>) -> impl IntoElement {
    let label = format!("Sort: {}", sort_label(page.sort, page.descending));
    let (current, descending) = (page.sort, page.descending);
    let weak = cx.entity().downgrade();
    let focus = crate::kagan::tab_stop(window, cx, "skills-sort-focus");
    reported(
        "skills-sort",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button(label.clone())
        },
        Button::new("skills-sort-button")
            .small()
            .outline()
            .label(label)
            .track_focus(&focus)
            .dropdown_menu(move |menu, _, _| {
                SORTS
                    .iter()
                    .enumerate()
                    .fold(menu, |menu, (index, &(sort, desc))| {
                        let weak = weak.clone();
                        menu.item(menu_item(
                            format!("skills-sort-{index}"),
                            sort_label(sort, desc).to_owned(),
                            current == sort && descending == desc,
                            false,
                            move |cx| _ = weak.update(cx, |page, cx| page.set_sort(sort, desc, cx)),
                        ))
                    })
            }),
    )
}

fn menu_item(
    id: String,
    text: String,
    selected: bool,
    disabled: bool,
    pick: impl Fn(&mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        div()
            .id(ElementId::Name(id.clone().into()))
            .ui_observe_as(Facts {
                role: Role::MenuItem,
                selected: Some(selected),
                disabled,
                ..Facts::button(text.clone())
            })
            .child(text.clone())
    })
    .checked(selected)
    .disabled(disabled)
    .on_click(move |_, _, cx| pick(cx))
}

fn sort_label(sort: Sort, descending: bool) -> &'static str {
    match (sort, descending) {
        (Sort::Name, false) => "Name A–Z",
        (Sort::Name, true) => "Name Z–A",
        (Sort::Source, false) => "Source, built in first",
        (Sort::Source, true) => "Source, project first",
    }
}

fn template_label(template: SkillTemplate) -> &'static str {
    match template {
        SkillTemplate::Blank => "Blank",
        SkillTemplate::ReviewPr => "Review a pull request",
        SkillTemplate::ReleaseNotes => "Write release notes",
        SkillTemplate::DebugTest => "Debug a failing test",
    }
}

fn filter_label(filter: Option<SkillSource>) -> &'static str {
    match filter {
        None => "All",
        Some(source) => source_label(source),
    }
}

pub(super) fn source_label(source: SkillSource) -> &'static str {
    match source {
        SkillSource::Bundled => "Built in",
        SkillSource::Plugin => "Plugin",
        SkillSource::User => "Yours",
        SkillSource::Project => "Project",
    }
}

fn source_icon(source: SkillSource) -> IconName {
    match source {
        SkillSource::Bundled => IconName::Cpu,
        SkillSource::Plugin => IconName::Frame,
        SkillSource::User => IconName::FileText,
        SkillSource::Project => IconName::FolderOpen,
    }
}

fn create_form(
    page: &Page,
    input: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
    window: &mut Window,
    cx: &mut Context<Page>,
) -> AnyElement {
    let create_focus = crate::kagan::tab_stop(window, cx, "skills-create-focus");
    let actions = vec![
        reported(
            "skills-create",
            Facts {
                focus: Some(create_focus.clone()),
                ..Facts::button("Create skill")
            },
            Button::new("skills-create-button")
                .small()
                .primary()
                .label("Create skill")
                .track_focus(&create_focus)
                .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
        )
        .into_any_element(),
    ];
    design::inline_form(
        "skills-create-form",
        vec![
            (
                "Name",
                field("skills-name", "Skill name", input, window, cx),
            ),
            (
                "Template",
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .child(template_menu(page, window, cx))
                    .into_any_element(),
            ),
            ("Save in", scope_row(page, window, cx)),
        ],
        actions,
        cx,
    )
}

// One labelled field of the new-skill form, at the form's control height.
fn field(
    id: &str,
    name: &str,
    input: &gpui_kit::Entity<gpui_kit::component::input::InputState>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    design::Field::new(id)
        .facts(Facts::input(name, input, cx))
        .focused(input.focus_handle(cx).is_focused(window))
        .render(
            Input::new(input)
                .bordered(false)
                .focus_ring(false)
                .text_size(gpui_kit::px(crate::theme::type_body(cx)))
                .min_h(gpui_kit::px(fixed::FORM_CONTROL_HEIGHT)),
            cx,
        )
}

// What the new skill is saved in, and why Project is off when it is.
fn scope_row(page: &Page, window: &mut Window, cx: &mut Context<Page>) -> AnyElement {
    v_flex()
        .items_start()
        .gap(gpui_kit::px(space(SpaceStep::Xs, cx)))
        .child(scope_menu(page, window, cx))
        .when(page.project.is_none(), |column| {
            column.child(scope_reason(cx))
        })
        .into_any_element()
}

fn template_menu(page: &Page, window: &mut Window, cx: &mut Context<Page>) -> impl IntoElement {
    let label = template_label(page.template);
    let name = format!("Template: {label}");
    let current = page.template;
    let weak = cx.entity().downgrade();
    let focus = crate::kagan::tab_stop(window, cx, "skills-template-focus");
    reported(
        "skills-template",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button(name)
        },
        Button::new("skills-template-button")
            .small()
            .outline()
            .h(gpui_kit::px(fixed::FORM_CONTROL_HEIGHT))
            .label(label)
            .track_focus(&focus)
            .dropdown_menu(move |menu, _, _| {
                TEMPLATES.iter().fold(menu, |menu, &template| {
                    let weak = weak.clone();
                    menu.item(menu_item(
                        format!("skills-template-{template:?}"),
                        template_label(template).to_owned(),
                        current == template,
                        false,
                        move |cx| _ = weak.update(cx, |page, cx| page.set_template(template, cx)),
                    ))
                })
            }),
    )
}

fn scope_menu(page: &Page, window: &mut Window, cx: &mut Context<Page>) -> impl IntoElement {
    let current = if page.project.is_some() {
        page.save
    } else {
        Save::Yours
    };
    let label = match current {
        Save::Yours => "Yours",
        Save::Project => "Project",
    };
    let name = format!("Save in: {label}");
    let has_project = page.project.is_some();
    let weak = cx.entity().downgrade();
    let focus = crate::kagan::tab_stop(window, cx, "skills-scope-focus");
    reported(
        "skills-scope",
        Facts {
            focus: Some(focus.clone()),
            ..Facts::button(name)
        },
        Button::new("skills-scope-button")
            .small()
            .outline()
            .h(gpui_kit::px(fixed::FORM_CONTROL_HEIGHT))
            .label(label)
            .track_focus(&focus)
            .dropdown_menu(move |menu, _, _| {
                [(Save::Yours, "Yours"), (Save::Project, "Project")]
                    .into_iter()
                    .fold(menu, |menu, (save, name)| {
                        let weak = weak.clone();
                        menu.item(menu_item(
                            format!("skills-scope-{name}"),
                            name.to_owned(),
                            current == save,
                            save == Save::Project && !has_project,
                            move |cx| _ = weak.update(cx, |page, cx| page.set_save(save, cx)),
                        ))
                    })
            }),
    )
}

fn row(skill: &Skill, window: &mut Window, cx: &mut Context<Page>) -> impl IntoElement {
    let name = skill.name.clone();
    let opened = name.clone();
    let focus = crate::kagan::tab_stop(
        window,
        cx,
        gpui_kit::ElementId::Name(format!("skill-focus-{}", skill.name).into()),
    );
    h_flex()
        .id(gpui_kit::ElementId::Name(
            format!("skill-row-{}", skill.name).into(),
        ))
        .key_context(super::ROW_CONTEXT)
        .track_focus(&focus)
        .focus_visible(|line| line.border_1().border_color(cx.theme().ring))
        .w_full()
        .px(gpui_kit::px(space(SpaceStep::Md, cx)))
        .py(gpui_kit::px(space(SpaceStep::Sm, cx)))
        .gap(gpui_kit::px(space(SpaceStep::Md, cx)))
        .items_center()
        .cursor_pointer()
        .border_b_1()
        .border_color(cx.theme().border)
        .hover(|row| row.bg(cx.theme().list_hover))
        .tooltip({
            let description = skill.description.clone();
            move |window, cx| Tooltip::new(description.clone()).build(window, cx)
        })
        .ui_observe_as(Facts {
            role: Role::Button,
            focus: Some(focus.clone()),
            hint: Some(skill.description.clone().into()),
            ..Facts::button(skill.name.clone())
        })
        .on_action(cx.listener(move |this, _: &super::OpenRow, _, cx| {
            this.open(opened.clone(), cx);
        }))
        .on_click(cx.listener(move |this, _, _, cx| this.open(name.clone(), cx)))
        .child(Icon::new(source_icon(skill.source)).small())
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(gpui_kit::px(space(SpaceStep::Xs, cx)))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .type_body(cx)
                        .child(skill.name.clone()),
                )
                .child(
                    div()
                        .type_caption(cx)
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_color(cx.theme().muted_foreground)
                        .child(skill.description.clone()),
                ),
        )
        .child(Icon::new(IconName::ChevronRight).small())
}
