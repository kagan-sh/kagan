use std::collections::BTreeMap;

use gpui_kit::component::input::InputEvent;
use gpui_kit::{AnyElement, App, Context, Entity, Window};

use super::sidebar::{parent_suffixes, project_name};
use crate::design;
use kg_domain::{Project, ProjectId};

pub(crate) struct ProjectPicker {
    pub(crate) current: ProjectId,
    pub(crate) projects: Vec<Project>,
    pub(crate) suffixes: BTreeMap<ProjectId, String>,
    pub(crate) card: crate::kagan::search::SearchCard<Project>,
}

pub(crate) fn project_match(project: &Project, needle: &str) -> bool {
    project.name.to_lowercase().contains(needle)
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
        card.search.set_all(projects.clone(), project_match);
        Self {
            current,
            projects,
            suffixes,
            card,
        }
    }

    pub(crate) fn apply_query(&mut self, cx: &App) {
        self.card.apply_query(project_match, cx);
    }

    pub(crate) fn selected(&self) -> Option<ProjectId> {
        self.card.search.selected().map(|p| p.id.clone())
    }
}

pub(crate) fn label(
    projects: &[Project],
    suffixes: &BTreeMap<ProjectId, String>,
    id: &ProjectId,
) -> String {
    project_name(projects, suffixes, id)
}

pub(crate) fn empty_text(query: &str) -> String {
    if query.is_empty() {
        "No other project matches.".to_owned()
    } else {
        format!("No project matches “{query}”. Clear the search to see them all.")
    }
}

pub(crate) fn search_field(
    input: &Entity<gpui_kit::component::input::InputState>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    design::search_field("project-pick-search", "Search projects", input, window, cx)
}
