use super::screen::{Activation, Center, Side};
use super::sidebar::{Event, Shows};
use super::surface::ClosePage;
use super::{FocusSidebar, FocusWalk, Kagan, OpenSettings};
use kg_domain::ProjectOp;

use gpui_kit::{App, Context, Focusable as _, Window};
use kg_domain::{Op, ProjectId, SurfaceOp};

impl Kagan {
    pub(super) fn sidebar_event(
        &mut self,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            Event::Thread(id) => self.select(id.clone(), window, cx),
            Event::Project(id) => self.show_start(id.clone(), window, cx),
            // Enter on a project starts the picked program there, as the README says. The program list
            // may still be loading, so the start then waits for the picker to have a program.
            Event::Start(id) => {
                self.show_start(id.clone(), window, cx);
                // The plugin ask only moves to the picked project; it never starts its thread on Enter.
                if self.start.has_ask() {
                    return;
                }
                if self.picker.read(cx).command(cx).is_ok() {
                    self.start(window, cx);
                } else {
                    self.start_on_load = Some(id.clone());
                }
            }
            Event::ThreadActions(id) => {
                let Some(thread) = self
                    .record(id, cx)
                    .filter(|thread| thread.archived_at.is_none())
                    .cloned()
                else {
                    return;
                };
                self.title.menu = None;
                self.sidebar
                    .update(cx, |sidebar, cx| sidebar.open_row_menu(&thread, window, cx));
            }
            Event::RemoveProject(id) => self.remove_project(id.clone(), cx),
            Event::AgentRules(id) => super::rules::open_project(id.clone(), window, cx),
            Event::Reorder { id, before } => {
                self.reorder_project(id.clone(), before.clone(), cx);
            }
            Event::OpenSurface(open) => {
                let op = SurfaceOp::Open {
                    plugin: open.plugin.clone(),
                    id: open.id.clone(),
                };
                self.run_surface(op, window, cx);
            }
            Event::ClosePage => self.close_page(&ClosePage, window, cx),
            Event::Threads => self.run_surface(SurfaceOp::Threads, window, cx),
            Event::ManagePlugins => self.manage_plugins(window, cx),
            Event::Settings => self.toggle_settings(&OpenSettings, window, cx),
            Event::RowPick(id, pick) => self.thread_pick(id, pick.clone(), window, cx),
            Event::MoveThread(id) => {
                let thread = self
                    .record(id, cx)
                    .filter(|thread| thread.archived_at.is_none())
                    .cloned();
                if let Some(thread) = thread {
                    self.open_move_menu_for(&thread, window, cx);
                }
            }
            Event::Archived => self.show_archived(window, cx),
            Event::Automations => self.show_automations(None, window, cx),
        }
    }

    fn remove_project(&mut self, project: ProjectId, cx: &mut Context<Self>) {
        self.run_then(
            Op::Project(ProjectOp::Remove { id: project }),
            cx,
            |this, result, window, cx| match result {
                Ok(kg_domain::OpResult::Warnings(warnings)) => {
                    this.refresh(window, cx);
                    this.note = Some(format!("Project removed. {}", warnings.join("; ")).into());
                    cx.notify();
                }
                result => this.finish(result, "remove project", window, cx),
            },
        );
    }

    fn reorder_project(
        &mut self,
        id: ProjectId,
        before: Option<ProjectId>,
        cx: &mut Context<Self>,
    ) {
        self.run(
            Op::Project(ProjectOp::Reorder { id, before }),
            "move project",
            cx,
        );
    }

    pub(super) fn shows(&self, cx: &App) -> Shows {
        Shows {
            thread: self.shown_thread(cx),
            page: self
                .screen
                .page()
                .map(|slot| (slot.plugin.clone(), slot.contribution.clone())),
            project: match self.screen.current() {
                Center::Project(page) => Some(page.read(cx).project().clone()),
                _ => None,
            },
            tool: self.slots.tool.as_ref().map(|slot| slot.plugin.clone()),
            pages: super::sidebar::Pages {
                archived: self.shows_archived(),
                skills: self.shows_skills(),
                automations: matches!(self.screen.current(), Center::Automations(_)),
            },
            in_settings: self.in_settings(),
            waiting: self
                .slots
                .replaced
                .chosen(kg_domain::Slot::Threads)
                .map(|_| self.waiting_count(cx))
                .filter(|count| *count > 0),
        }
    }

    pub(crate) fn focus_sidebar(
        &mut self,
        _: &FocusSidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.slots.tool.is_some() || self.in_settings() {
            self.run_surface(SurfaceOp::Threads, window, cx);
            if self.slots.tool.is_some() {
                return;
            }
            let kagan = cx.entity();
            window.defer(cx, move |window, cx| {
                kagan.update(cx, |this, cx| this.focus_sidebar(&FocusSidebar, window, cx));
            });
            return;
        }
        // The key walks the sidebar, the terminal and the panels in turn, so the right panel is
        // reachable; from anywhere else it starts on the sidebar, as it always did.
        let next = match (self.focus_walk, self.focused_section(window, cx)) {
            (Some(walk), Some(here)) if walk == here => walk.next(),
            _ => FocusWalk::Sidebar,
        };
        self.focus_walk = Some(next);
        match next {
            FocusWalk::Sidebar => self.focus_sidebar_row(window, cx),
            FocusWalk::Terminal => self.focus_work(window, cx),
            FocusWalk::Panels => {
                if !self.focus_right(window, cx) {
                    self.focus_right_panel(window, cx);
                }
            }
        }
    }

    fn focused_section(&self, window: &Window, cx: &App) -> Option<FocusWalk> {
        if self.sidebar.read(cx).holds_focus(window, cx) {
            Some(FocusWalk::Sidebar)
        } else if self.right_holds_focus(window, cx) {
            Some(FocusWalk::Panels)
        } else if self.center_holds_focus(window, cx) {
            Some(FocusWalk::Terminal)
        } else {
            None
        }
    }

    fn center_holds_focus(&self, window: &Window, cx: &App) -> bool {
        if super::ask_form::global(cx)
            .read(cx)
            .card
            .as_ref()
            .is_some_and(|card| card.contains_focused(window, cx))
        {
            return true;
        }
        match self.screen.shown() {
            super::Shown::Thread(view) => view.focus_handle(cx).contains_focused(window, cx),
            super::Shown::Chat(view) => view.read(cx).focus_handle(cx).contains_focused(window, cx),
            super::Shown::Nothing | super::Shown::Start(_) => {
                self.focus.contains_focused(window, cx)
            }
        }
    }

    fn focus_sidebar_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.panes.left {
            self.open_overlay(Side::Left, Activation::SidebarRow, window, cx);
            return;
        }
        self.focus_shown_row(window, cx);
    }

    pub(super) fn sidebar_target(&self, cx: &App) -> Option<String> {
        let sidebar = self.sidebar.read(cx);
        let candidate = if self.shows_archived() {
            Some("archived".to_owned())
        } else {
            self.shown_thread(cx)
                .map(|id| format!("{}{id}", super::sidebar::THREAD_ROW))
                .or_else(|| {
                    sidebar
                        .chosen()
                        .map(|project| format!("{}{project}", super::sidebar::PROJECT_ROW))
                })
        };
        sidebar.row_or_first(candidate)
    }
}
