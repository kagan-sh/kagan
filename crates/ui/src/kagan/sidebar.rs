use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use gpui::AppContext as _;
use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable as _, KeyBinding,
    ScrollHandle, SharedString, Subscription, Window, actions, px,
};
use kg_core::Workspace;
use kg_domain::{PluginId, Project, ProjectId, ProjectKind, Thread, ThreadId, ThreadIndicator};
use kg_kit::component::menu::PopupMenu;

mod menu;
mod options;
mod order;
mod shelf;

use super::shown::{ThreadPick, thread_menu};
use super::surface::OpenSurface;
use options::ListOptions;
use order::Place;

pub(in crate::kagan) const PLUGINS_DOOR: &str = "plugins-door";
const THREAD_ROW: &str = "thread-";
pub(in crate::kagan) const PROJECT_ROW: &str = "project-";

pub(in crate::kagan) fn thread_row(id: &ThreadId) -> String {
    format!("{THREAD_ROW}{id}")
}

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
    // The open plugins shelf, and the width the foot last measured.
    shelf: Option<Entity<shelf::Shelf>>,
    room: Option<gpui::Pixels>,
    chosen: Option<ProjectId>,
    // Projects whose threads are hidden. Kept on this window only, and not saved.
    closed: BTreeSet<ProjectId>,
    closed_threads: BTreeSet<ThreadId>,
    focus: FocusHandle,
    thread_scroll: ScrollHandle,
    scroll_thread: Option<String>,
    // The left tool row to focus after its body closes, when that row is still shown.
    return_tool: Option<String>,
    // The rows of the last frame in draw order, with where each one sits. Arrow keys follow this
    // list, so it matches the rows on screen even when the frame drew only some of them.
    layout: Layout,
    cache: Option<cache::RowCache>,
    // The list's tail rows (Archived, Add project). They sit under the scrolling list, not in it,
    // so the arrow keys take them after the last row without moving the scroll.
    tail_order: Vec<String>,
    row_focus: BTreeMap<String, FocusHandle>,
    row_menu: Option<(Entity<PopupMenu>, Subscription, ThreadId)>,
    options: ListOptions,
    pub(super) hidden_rail: BTreeSet<PluginId>,
    list_focus: FocusHandle,
    // The strip's door back to the list. It outlives the list's drawing, so a hidden list can hand
    // the keyboard to it.
    show_list_focus: FocusHandle,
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
            layout: Layout::default(),
            cache: None,
            tail_order: Vec::new(),
            row_focus: BTreeMap::new(),
            row_menu: None,
            options: ListOptions::default(),
            hidden_rail: BTreeSet::new(),
            list_focus: cx.focus_handle().tab_stop(true),
            show_list_focus: cx.focus_handle().tab_stop(true),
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
        self.cache = None;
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
        if self.chosen != project {
            self.chosen = project;
            self.cache = None;
        }
    }
    pub(super) fn focus(&self) -> &FocusHandle {
        &self.focus
    }
    pub(super) fn show_list_focus(&self) -> FocusHandle {
        self.show_list_focus.clone()
    }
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
    pub(super) fn holds_row(&self, thread: &ThreadId, window: &Window, cx: &App) -> bool {
        let row = thread_row(thread);
        self.row_focus(&row)
            .is_some_and(|focus| focus.contains_focused(window, cx))
            || self
                .menu_for(thread)
                .is_some_and(|menu| menu.read(cx).focus_handle(cx).contains_focused(window, cx))
    }
    pub(super) fn row_in_view(&self, id: &str, _cx: &App) -> Option<bool> {
        let span = self.layout.span(self.layout.index(id)?)?;
        let view = f32::from(self.thread_scroll.bounds().size.height);
        if view <= 0. {
            return None;
        }
        let scrolled = self.scrolled();
        Some(span.end() > scrolled && span.top < scrolled + view)
    }

    // How tall the list's own window is. A frame before the first paint has not measured it, so
    // the window's height stands in: the list is never taller than that.
    fn view(&self, window: &Window) -> f32 {
        let measured = f32::from(self.thread_scroll.bounds().size.height);
        if measured > 0. {
            measured
        } else {
            f32::from(window.viewport_size().height)
        }
    }

    // How far the list is scrolled, in points from its first row.
    fn scrolled(&self) -> f32 {
        -f32::from(self.thread_scroll.offset().y)
    }

    // Puts row `index` in view, moving the list as little as it can. A row taller than the window
    // keeps its top.
    fn scroll_to_row(&mut self, index: usize, view: f32) {
        let Some(span) = self.layout.span(index) else {
            return;
        };
        let scrolled = self.scrolled();
        let y = if span.end() - span.top > view || span.top < scrolled {
            span.top
        } else if span.end() > scrolled + view {
            span.end() - view
        } else {
            return;
        };
        self.thread_scroll
            .set_offset(gpui::point(px(0.), px(-y.max(0.))));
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

    // The frame keeps a handle for every row it laid out; a drawn row hands its own back, so a
    // row the frame drew has the handle its keys and its focus ring already share.
    fn add_row(&mut self, id: String, focus: FocusHandle) {
        self.row_focus.insert(id, focus);
    }

    // A tail row joins the arrow order after every row of the list, and takes no room in the
    // scrolled window because the frame draws it under that window.
    fn add_tail_row(&mut self, id: String, focus: FocusHandle) {
        self.tail_order.push(id.clone());
        self.row_focus.insert(id, focus);
    }

    // The rows the arrow keys walk: the list's rows in draw order, then its tail rows.
    fn walk_ids(&self) -> impl Iterator<Item = &str> {
        self.layout
            .ids()
            .chain(self.tail_order.iter().map(String::as_str))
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
            self.cache = None;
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
        self.cache = None;
        cx.notify();
    }
    fn toggle_thread(&mut self, thread: ThreadId, cx: &mut Context<Self>) {
        if !self.closed_threads.remove(&thread) {
            self.closed_threads.insert(thread);
        }
        self.cache = None;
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
        if self.closed.remove(&project)
            | parents
                .iter()
                .fold(false, |any, p| any | self.closed_threads.remove(p))
        {
            self.cache = None;
        }
    }
    fn set_fold(&mut self, fold: Fold, open: bool, cx: &mut Context<Self>) {
        match (fold, open) {
            (Fold::Project(p), true) => {
                self.closed.remove(&p);
            }
            (Fold::Project(p), false) => {
                self.closed.insert(p);
            }
            (Fold::Thread(t), true) => {
                self.closed_threads.remove(&t);
            }
            (Fold::Thread(t), false) => {
                self.closed_threads.insert(t);
            }
        }
        self.cache = None;
        cx.notify();
    }

    fn focus_row(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.walk_ids().position(|id| {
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
        let Some(id) = self.walk_ids().nth(target).map(str::to_owned) else {
            return;
        };
        if let Some(handle) = self.row_focus.get(&id).cloned() {
            window.focus(&handle, cx);
            cx.notify();
        }
        let view = self.view(window);
        self.scroll_row(&id, view);
    }

    pub(super) fn row_or_first(&self, candidate: Option<String>) -> Option<String> {
        candidate
            .filter(|id| self.walk_ids().any(|row| row == id))
            .or_else(|| self.walk_ids().next().map(str::to_owned))
    }

    pub(super) fn reveal_row(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.row_focus.get(id).unwrap_or(&self.focus).clone();
        window.focus(&focus, cx);
        let view = self.view(window);
        self.scroll_row(id, view);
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
        let row = thread_row(&thread.id);
        let focus = self.row_focus.get(&row).cloned();
        let parent_id = thread.parent_thread_id.clone();
        let parent_title = parent_id.as_ref().and_then(|parent| {
            self.listing
                .threads
                .iter()
                .find(|thread| thread.id == *parent)
        });
        let parent_title = parent_title.map(|parent| parent.title.clone());
        let pick = move |pick, _: &mut Window, cx: &mut App| {
            _ = sidebar.update(cx, |_, cx| cx.emit(Event::RowPick(id.clone(), pick)));
        };
        let height = crate::theme::row_height(cx);
        let menu = thread_menu(
            thread,
            pick.clone(),
            move |menu| {
                super::parent::section(
                    menu,
                    parent_id.clone(),
                    parent_title.clone(),
                    height,
                    pick.clone(),
                )
            },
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

    fn scroll_row(&mut self, id: &str, view: f32) {
        if let Some(index) = self.layout.index(id) {
            self.scroll_to_row(index, view);
        }
    }

    fn reveal_selected(&mut self, rows: &[Row], view: f32) {
        let Some(index) = rows
            .iter()
            .position(|row| row.selected && matches!(row.kind, Kind::Thread { .. }))
        else {
            return;
        };
        let Kind::Thread { id, .. } = &rows[index].kind else {
            return;
        };
        let id = thread_row(id);
        if self.scroll_thread.as_deref() == Some(id.as_str()) {
            return;
        }
        self.scroll_thread = Some(id);
        self.scroll_to_row(index, view);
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
        indicator: ThreadIndicator,
        pinned: bool,
        muted: bool,
        depth: u16,
        children: bool,
        expanded: bool,
        agent: Option<(&'static str, &'static str)>,
        link: kg_domain::Link,
        provider: String,
        custom_icon: Option<std::sync::Arc<[u8]>>,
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

mod cache;
mod list;
mod marks;
mod rail;
mod rows;

pub(in crate::kagan) use marks::{parent_suffixes, project_name};

use list::{Layout, sidebar_rows};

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
