use crate::kagan::sidebar::state::{
    ActivateRow, Collapse, EnterRow, Event, Expand, FocusNextRow, FocusPreviousRow, Fold, Kind,
    Layout, Row, Shows, Sidebar, thread_row,
};
use crate::kagan::usage::state::Usage;
use std::collections::{BTreeMap, BTreeSet};

use gpui::AppContext as _;
use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable as _, KeyBinding,
    ScrollHandle, Window, px,
};
use kg_domain::{PluginId, Project, ProjectId, Thread, ThreadId};
use kg_kit::component::menu::PopupMenu;

mod menu;
mod options;
mod order;
mod shelf;

use super::shown::thread_menu;
use options::ListOptions;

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
            indicators_dirty: true,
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
            usage: cx.new(|_| Usage::default()),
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
        if self.listing != listing || self.archived != archived {
            self.listing = listing;
            self.archived = archived;
            self.cache = None;
        }
        self.indicators_dirty = true;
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

    pub(in crate::kagan) fn invalidate_indicators(&mut self) {
        self.indicators_dirty = true;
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
        let client = crate::HostClient::global(cx);
        let record = |id: &ThreadId| client.thread(id, cx);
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

    pub(super) fn focus_row(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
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

pub(in crate::kagan) mod archived_list;
mod cache;
mod list;
mod marks;
mod rail;
mod rows;

pub(in crate::kagan) use crate::kagan::sidebar::names::{parent_suffixes, project_name};

use crate::kagan::sidebar::tree::sidebar_rows;

pub(in crate::kagan) use list::Shell;
pub(super) use list::list;

// The threads the list's Archived row counts. Zero hides the row, so the list never opens an empty
// page.
pub(in crate::kagan) fn archived_count(records: &[Thread]) -> usize {
    records
        .iter()
        .filter(|thread| crate::kagan::archived::state::in_archived_list(thread))
        .count()
}
mod names;
#[cfg(test)]
mod options_test;
pub(super) mod state;
#[cfg(test)]
mod tests;
mod tree;
