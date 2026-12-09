use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use gpui_kit::AppContext as _;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable as _, KeyBinding,
    ScrollHandle, SharedString, Subscription, Window, actions,
};
use kg_core::Workspace;
use kg_domain::{PluginId, Project, ProjectId, ProjectKind, Thread, ThreadId};

mod menu;
mod options;
mod order;
mod shelf;

use super::shown::{ThreadPick, thread_menu};
use super::surface::OpenSurface;
use options::ListOptions;
use order::Place;

use crate::theme::{SpaceStep, Tone, control_height, row_height, space};

/// The right-hand foot door, which a closed tool's keyboard returns to.
pub(in crate::kagan) const PLUGINS_DOOR: &str = "plugins-door";
pub(in crate::kagan) const THREAD_ROW: &str = "thread-";
pub(in crate::kagan) const PROJECT_ROW: &str = "project-";

actions!(
    sidebar,
    [
        ActivateRow,
        EnterRow,
        FocusPreviousRow,
        FocusNextRow,
        Collapse,
        Expand,
        Threads,
        ManagePlugins
    ]
);

pub(super) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("enter", EnterRow, Some("SidebarRow")),
        KeyBinding::new("space", ActivateRow, Some("SidebarRow")),
        KeyBinding::new("up", FocusPreviousRow, Some("SidebarRow")),
        KeyBinding::new("down", FocusNextRow, Some("SidebarRow")),
        KeyBinding::new("left", Collapse, Some("SidebarRow")),
        KeyBinding::new("right", Expand, Some("SidebarRow")),
    ]
}

pub(super) enum Event {
    Thread(ThreadId),
    Project(ProjectId),
    Start(ProjectId),
    ThreadActions(ThreadId),
    MoveThread(ThreadId),
    RemoveProject(ProjectId),
    AgentRules(ProjectId),
    Reorder {
        id: ProjectId,
        before: Option<ProjectId>,
    },
    RowPick(ThreadId, ThreadPick),
    OpenSurface(OpenSurface),
    ClosePage,
    Threads,
    ManagePlugins,
    Settings,
    Archived,
    Automations,
}

/// The window's own pages, each drawn in the center.
#[derive(Default, Clone, Copy)]
pub(super) struct Pages {
    pub(super) archived: bool,
    pub(super) skills: bool,
    pub(super) automations: bool,
}

// What the window shows, read for each frame. A door opened between frames keeps the frame's
// copy, so its rows know what is already open.
#[derive(Clone)]
pub(super) struct Shows {
    pub(super) thread: Option<ThreadId>,
    pub(super) page: Option<(PluginId, String)>,
    pub(super) project: Option<ProjectId>,
    pub(super) tool: Option<PluginId>,
    pub(super) pages: Pages,
    pub(super) in_settings: bool,
}

pub(super) fn surface_event(page: bool, selected: bool, open: &OpenSurface) -> Event {
    match (selected, page) {
        (false, _) => Event::OpenSurface(open.clone()),
        (true, true) => Event::ClosePage,
        (true, false) => Event::Threads,
    }
}

pub(super) struct Sidebar {
    pub(super) listing: kg_domain::Sidebar,
    // Archived threads the list's tail offers, and where they are.
    archived: usize,
    // The frame's shown state, so a door opened between frames builds its rows from it.
    shown: Option<Shows>,
    // The door whose shelf is open, and the width the foot last measured.
    shelf: Option<(shelf::Which, Entity<shelf::Shelf>)>,
    room: Option<gpui_kit::Pixels>,
    chosen: Option<ProjectId>,
    // Projects whose threads are hidden. Kept on this window only, and not saved.
    closed: BTreeSet<ProjectId>,
    closed_threads: BTreeSet<ThreadId>,
    focus: FocusHandle,
    thread_scroll: ScrollHandle,
    scroll_thread: Option<String>,
    // The left tool row to focus after its body closes, when that row is still shown.
    return_tool: Option<String>,
    // Row ids in draw order. Arrow keys follow this list, so it matches the rows on screen.
    row_order: Vec<String>,
    row_focus: BTreeMap<String, FocusHandle>,
    row_menu: Option<(Entity<PopupMenu>, Subscription, ThreadId)>,
    options: ListOptions,
    pub(super) hidden_rail: BTreeSet<PluginId>,
    list_focus: FocusHandle,
    list_menu: Option<(Entity<PopupMenu>, Subscription)>,
    drag: Option<ProjectId>,
    drop: Option<(ProjectId, Place)>,
    drag_keys: Option<Subscription>,
    pub(super) usage: Entity<crate::kagan::usage::Usage>,
}

impl EventEmitter<Event> for Sidebar {}

impl Sidebar {
    pub(super) fn new(listing: kg_domain::Sidebar, cx: &mut Context<Self>) -> Self {
        Self {
            listing,
            archived: 0,
            shown: None,
            shelf: None,
            room: None,
            chosen: None,
            closed: BTreeSet::new(),
            closed_threads: BTreeSet::new(),
            focus: cx.focus_handle(),
            thread_scroll: ScrollHandle::default(),
            scroll_thread: None,
            return_tool: None,
            row_order: Vec::new(),
            row_focus: BTreeMap::new(),
            row_menu: None,
            options: ListOptions::default(),
            hidden_rail: BTreeSet::new(),
            list_focus: cx.focus_handle().tab_stop(true),
            list_menu: None,
            drag: None,
            drop: None,
            usage: cx.new(|_| crate::kagan::usage::Usage::default()),
            drag_keys: None,
        }
    }

    pub(super) fn project(&self, id: &ProjectId) -> Option<&Project> {
        self.listing
            .projects
            .iter()
            .find(|project| project.id == *id)
    }

    pub(super) fn replace(&mut self, listing: kg_domain::Sidebar, archived: usize) {
        self.listing = listing;
        self.archived = archived;
        if self
            .drag
            .as_ref()
            .is_some_and(|id| self.project(id).is_none())
        {
            self.drag = None;
            self.drop = None;
            self.drag_keys = None;
        } else if self
            .drop
            .as_ref()
            .is_some_and(|(id, _)| self.project(id).is_none())
        {
            self.drop = None;
        }
    }

    pub(super) fn chosen(&self) -> Option<&ProjectId> {
        self.chosen.as_ref()
    }

    pub(super) fn choose(&mut self, project: Option<ProjectId>) {
        self.chosen = project;
    }

    pub(super) fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    /// Whether the keyboard is anywhere in this list: its own focus, the rail, or one of its rows.
    pub(super) fn holds_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
            || self
                .row_focus
                .values()
                .any(|focus| focus.contains_focused(window, cx))
    }

    pub(super) fn row_focus(&self, id: &str) -> Option<&FocusHandle> {
        self.row_focus.get(id)
    }

    /// Whether a listed row is inside the list's viewport; `None` before its first paint.
    pub(super) fn row_in_view(&self, id: &str, cx: &App) -> Option<bool> {
        let index = self.row_order.iter().position(|row| row == id)?;
        let (top, height) = self.row_span(index, cx);
        let view = f32::from(self.thread_scroll.bounds().size.height);
        if view <= 0. {
            return None;
        }
        let scrolled = -f32::from(self.thread_scroll.offset().y);
        Some(top + height > scrolled && top < scrolled + view)
    }

    fn row_span(&self, index: usize, cx: &App) -> (f32, f32) {
        let mut top = 0.;
        let mut projects = 0;
        for row in &self.row_order[..index] {
            if row.starts_with(PROJECT_ROW) {
                if projects > 0 {
                    top += space(SpaceStep::Sm, cx);
                }
                top += control_height(cx);
                projects += 1;
            } else {
                top += row_height(cx);
            }
        }
        let height = if self.row_order[index].starts_with(PROJECT_ROW) {
            control_height(cx)
        } else {
            row_height(cx)
        };
        (top, height)
    }

    pub(super) fn row_for_focus(&self, focus: Option<&FocusHandle>) -> Option<String> {
        let focus = focus?;
        self.row_focus
            .iter()
            .find(|(_, handle)| *handle == focus)
            .map(|(id, _)| id.clone())
    }

    pub(super) fn set_return_tool(&mut self, row: Option<String>) {
        self.return_tool = row;
    }

    pub(super) fn take_return_tool(&mut self) -> Option<String> {
        self.return_tool.take()
    }

    fn add_row(&mut self, id: String, focus: FocusHandle) {
        self.row_order.push(id.clone());
        self.row_focus.insert(id, focus);
    }

    pub(super) fn apply_options(
        &mut self,
        order: Option<&str>,
        hide_empty_projects: bool,
        unread_first: bool,
        cx: &mut Context<Self>,
    ) {
        let next = ListOptions::from_saved(order, hide_empty_projects, unread_first);
        if self.options != next {
            self.options = next;
            cx.notify();
        }
    }

    pub(super) fn apply_hidden_rail(&mut self, hidden: Vec<PluginId>, cx: &mut Context<Self>) {
        let next: BTreeSet<PluginId> = hidden.into_iter().collect();
        if self.hidden_rail != next {
            self.hidden_rail = next;
            cx.notify();
        }
    }

    fn toggle_project(&mut self, project: ProjectId, cx: &mut Context<Self>) {
        if !self.closed.remove(&project) {
            self.closed.insert(project);
        }
        cx.notify();
    }

    fn toggle_thread(&mut self, thread: ThreadId, cx: &mut Context<Self>) {
        if !self.closed_threads.remove(&thread) {
            self.closed_threads.insert(thread);
        }
        cx.notify();
    }

    // Opens the project and every folded parent above the thread, so its row is on screen.
    // Reads the workspace, so a thread the sidebar has not listed yet still reveals.
    pub(super) fn reveal_thread(&mut self, id: &ThreadId, cx: &App) {
        let workspace = Workspace::global(cx);
        let workspace = workspace.read(cx);
        let record = |id: &ThreadId| {
            workspace
                .thread(id)
                .map(|thread| thread.read(cx).record().clone())
        };
        let Some(thread) = record(id) else {
            return;
        };
        let project = thread.project_id;
        let mut parents = Vec::new();
        let mut parent = thread.parent_thread_id;
        while let Some(next) = parent {
            if parents.contains(&next) {
                break;
            }
            parent = record(&next).and_then(|record| record.parent_thread_id);
            parents.push(next);
        }
        self.closed.remove(&project);
        for parent in &parents {
            self.closed_threads.remove(parent);
        }
    }

    fn set_fold(&mut self, fold: Fold, open: bool, cx: &mut Context<Self>) {
        match fold {
            Fold::Project(project) => {
                if open {
                    self.closed.remove(&project);
                } else {
                    self.closed.insert(project);
                }
            }
            Fold::Thread(thread) => {
                if open {
                    self.closed_threads.remove(&thread);
                } else {
                    self.closed_threads.insert(thread);
                }
            }
        }
        cx.notify();
    }

    fn focus_row(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.row_order.iter().position(|id| {
            self.row_focus
                .get(id)
                .is_some_and(|handle| handle.is_focused(window))
        }) else {
            return;
        };
        let target = if next {
            index + 1
        } else if index == 0 {
            return;
        } else {
            index - 1
        };
        let Some(id) = self.row_order.get(target).cloned() else {
            return;
        };
        if let Some(handle) = self.row_focus.get(&id).cloned() {
            window.focus(&handle, cx);
            cx.notify();
        }
        self.scroll_row(&id);
    }

    pub(super) fn row_or_first(&self, candidate: Option<String>) -> Option<String> {
        candidate
            .filter(|id| self.row_order.iter().any(|row| row == id))
            .or_else(|| self.row_order.first().cloned())
    }

    pub(super) fn reveal_row(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.row_focus.get(id).unwrap_or(&self.focus).clone();
        window.focus(&focus, cx);
        self.scroll_row(id);
        cx.notify();
    }

    pub(super) fn close_row_menu(&mut self) {
        self.row_menu = None;
    }

    fn menu_for(&self, thread: &ThreadId) -> Option<Entity<PopupMenu>> {
        self.row_menu
            .as_ref()
            .filter(|(_, _, open)| open == thread)
            .map(|(menu, _, _)| menu.clone())
    }

    pub(super) fn open_row_menu(
        &mut self,
        thread: &Thread,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.menu_for(&thread.id).is_some() {
            return;
        }
        let sidebar = cx.entity().downgrade();
        let id = thread.id.clone();
        let projects = self.listing.projects.clone();
        let row = format!("{THREAD_ROW}{}", thread.id);
        let focus = self.row_focus.get(&row).cloned();
        let menu = thread_menu(
            thread,
            &projects,
            move |pick, _, cx| {
                _ = sidebar.update(cx, |_, cx| cx.emit(Event::RowPick(id.clone(), pick)));
            },
            |menu| menu,
            window,
            cx,
        );
        let dismiss = cx.subscribe_in(
            &menu,
            window,
            move |this, menu, _: &DismissEvent, window, cx| {
                this.row_menu = None;
                let kept = menu.read(cx).focus_handle(cx).contains_focused(window, cx);
                if let Some(focus) = focus
                    .as_ref()
                    .filter(|_| kept || window.focused(cx).is_none())
                {
                    window.focus(focus, cx);
                }
                cx.notify();
            },
        );
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.row_menu = Some((menu, dismiss, thread.id.clone()));
        cx.notify();
    }

    pub(super) fn thread_ids(&self, shows: &Shows, cx: &App) -> Vec<ThreadId> {
        sidebar_rows(self, shows, cx)
            .into_iter()
            .filter_map(|row| match row.kind {
                Kind::Thread { id, .. } => Some(id),
                Kind::Project { .. } => None,
            })
            .collect()
    }

    fn scroll_row(&mut self, id: &str) {
        if let Some(index) = thread_scroll_index(&self.row_order, id) {
            self.thread_scroll.scroll_to_item(index);
        }
    }

    fn reveal_selected(&mut self, rows: &[Row]) {
        let Some(index) = rows
            .iter()
            .position(|row| row.selected && matches!(row.kind, Kind::Thread { .. }))
        else {
            return;
        };
        let Kind::Thread { id, .. } = &rows[index].kind else {
            return;
        };
        let id = format!("{THREAD_ROW}{id}");
        if self.scroll_thread.as_deref() == Some(id.as_str()) {
            return;
        }
        self.scroll_thread = Some(id);
        self.thread_scroll.scroll_to_item(index);
    }
}

#[derive(Clone)]
enum Kind {
    Project {
        id: ProjectId,
        name: SharedString,
        path: PathBuf,
        open: bool,
        kind: ProjectKind,
    },
    Thread {
        id: ThreadId,
        tone: Tone,
        pinned: bool,
        muted: bool,
        depth: u16,
        children: bool,
        expanded: bool,
        /// The agent's command name and mark path, when kagan bundles a mark for the provider.
        agent: Option<(&'static str, &'static str)>,
        /// What runs the thread when no mark names it: a terminal or a chat.
        link: kg_domain::Link,
    },
}

#[derive(Clone)]
struct Row {
    kind: Kind,
    label: SharedString,
    detail: Option<SharedString>,
    selected: bool,
    open: bool,
}

#[derive(Clone)]
enum Fold {
    Project(ProjectId),
    Thread(ThreadId),
}

mod list;
mod marks;
mod rail;
mod rows;

pub(in crate::kagan) use marks::{parent_suffixes, project_name};

use list::{sidebar_rows, thread_scroll_index};

pub(in crate::kagan) use list::Shell;
pub(super) use list::list;

// The threads the list's Archived row counts. Zero hides the row, so the list never opens an empty
// page.
pub(in crate::kagan) fn archived_count(records: &[Thread]) -> usize {
    records
        .iter()
        .filter(|thread| crate::kagan::archived::in_archived_list(thread))
        .count()
}
#[cfg(test)]
mod options_test;
#[cfg(test)]
mod tests;
