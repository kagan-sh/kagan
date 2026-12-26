use std::collections::BTreeMap;

use gpui::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use kg_kit::component::ActiveTheme as _;
use kg_kit::component::input::InputEvent;
use kg_kit::component::{Icon, Sizable as _, h_flex};
use kg_kit::icons::IconName;

use super::sidebar::{parent_suffixes, project_name};
use crate::design;
use crate::kagan::controls::control;
use crate::theme::TypeScale as _;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use kg_domain::{Project, ProjectId};

pub(crate) struct ProjectPicker {
    pub(crate) current: ProjectId,
    pub(crate) projects: Vec<Project>,
    pub(crate) suffixes: BTreeMap<ProjectId, String>,
    pub(crate) card: crate::kagan::search::SearchCard<Project>,
}

pub(crate) fn project_match(
    project: &Project,
    suffixes: &BTreeMap<ProjectId, String>,
    needle: &str,
) -> bool {
    if project.name.to_lowercase().contains(needle) {
        return true;
    }
    suffixes
        .get(&project.id)
        .is_some_and(|suffix| suffix.to_lowercase().contains(needle))
}

impl ProjectPicker {
    pub(crate) fn new<V: 'static>(
        projects: Vec<Project>,
        current: ProjectId,
        window: &mut Window,
        cx: &mut Context<V>,
        on_event: impl Fn(&mut V, &InputEvent, &mut Window, &mut Context<V>) + 'static,
    ) -> Self {
        let suffixes = parent_suffixes(&projects);
        let mut card =
            crate::kagan::search::SearchCard::new("Search projects", window, cx, on_event);
        let matches = suffixes.clone();
        card.search.set_all(projects.clone(), |project, needle| {
            project_match(project, &matches, needle)
        });
        if let Some(index) = card.search.matches.iter().position(|p| p.id == current) {
            card.search.cursor = index;
            card.scroll.scroll_to_item(index);
        }
        Self {
            current,
            projects,
            suffixes,
            card,
        }
    }

    pub(crate) fn apply_query(&mut self, cx: &App) {
        let suffixes = self.suffixes.clone();
        self.card.apply_query(
            |project, needle| project_match(project, &suffixes, needle),
            cx,
        );
    }

    pub(crate) fn selected(&self) -> Option<ProjectId> {
        self.card.search.selected().map(|p| p.id.clone())
    }

    pub(crate) fn footer_index(&self) -> usize {
        self.card.search.matches.len()
    }

    pub(crate) fn is_footer(&self) -> bool {
        self.card.search.cursor == self.footer_index()
    }

    pub(crate) fn step_wrap(&mut self, delta: isize) {
        let footer = self.footer_index();
        let next = (self.card.search.cursor.cast_signed() + delta)
            .clamp(0, footer.cast_signed())
            .cast_unsigned();
        self.card.search.cursor = next;
        self.card.scroll.scroll_to_item(next);
    }
}

pub(crate) fn empty_text(query: &str) -> String {
    if query.is_empty() {
        "No other project matches.".to_owned()
    } else {
        format!("No project matches “{query}”. Clear the search to see them all.")
    }
}

pub(crate) fn search_field(
    input: &Entity<kg_kit::component::input::InputState>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    design::search_field("project-pick-search", "Search projects", input, window, cx)
}

pub(crate) fn project_row(
    prefix: &str,
    index: usize,
    picker: &ProjectPicker,
    selected: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let Some(project) = picker.card.search.matches.get(index) else {
        return div().into_any_element();
    };
    let name = project_name(&picker.projects, &picker.suffixes, &project.id);
    let shown = SharedString::from(name.clone());
    let title = div()
        .id(ElementId::Name(
            format!("{prefix}-{}-label", project.id.0).into(),
        ))
        .ui_container()
        .max_w(px(crate::design::fixed::MOVE_NAME))
        .min_w_0()
        .text_ellipsis()
        .child(name);
    let current = project.id == picker.current;
    let mark = current.then(|| {
        div()
            .ui_container()
            .child(
                Icon::new(IconName::Check)
                    .xsmall()
                    .text_color(cx.theme().foreground),
            )
            .into_any_element()
    });
    let title = h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .child(title.flex_1())
        .child(design::choice::slot(mark));
    let row = design::Row::new(format!("{prefix}-{}-row", project.id.0), title)
        .selected(selected)
        .on_card()
        .build(cx)
        .on_click(on_click);
    control(
        ElementId::Name(format!("{prefix}-{}", project.id.0).into()),
        Facts {
            selected: Some(selected),
            ..Facts::button(shown.to_string())
        },
        row,
    )
    .into_any_element()
}

pub(crate) fn add_footer(
    prefix: &str,
    selected: bool,
    cx: &App,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let row = design::Row::new(format!("{prefix}-add-row"), {
        h_flex()
            .gap(px(crate::theme::space(crate::theme::SpaceStep::Sm, cx)))
            .child(
                Icon::new(IconName::Plus)
                    .xsmall()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(div().type_body(cx).child("Add project").ui_container())
            .into_any_element()
    })
    .selected(selected)
    .on_card()
    .build(cx)
    .on_click(on_click);
    let row = control(
        ElementId::Name(format!("{prefix}-add").into()),
        Facts {
            role: Role::MenuItem,
            selected: Some(selected),
            ..Facts::button("Add project")
        },
        row,
    )
    .into_any_element();
    div()
        .w_full()
        .border_t_1()
        .border_color(cx.theme().border)
        .ui_container()
        .child(row)
        .into_any_element()
}

pub(crate) fn scrolled_list(
    prefix: &'static str,
    picker: &ProjectPicker,
    rows: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    design::popover::scrolled_list(
        prefix,
        &picker.card.scroll,
        px(design::ROW_ONE_LINE * 8.),
        rows,
        cx.theme().popover,
        cx,
    )
    .into_any_element()
}
