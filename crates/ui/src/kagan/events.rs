use super::{FocusWalk, Kagan};
use crate::kagan::actions::{FocusSidebar, OpenSettings};
use crate::kagan::screen::state::Center;
use crate::kagan::sidebar::state::{Event, PROJECT_ROW, Pages, Shows};
use crate::kagan::surface::state::ClosePage;
use kg_domain::ProjectOp;

use gpui::{App, Context, Focusable as _, Window};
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
            // Enter on a project opens its New thread form, as Space and the row's + do. It starts
            // nothing: the form is where a program is picked, and the default is a real agent.
            Event::Project(id) | Event::Start(id) => self.show_start(id.clone(), window, cx),
            Event::ThreadActions(id) => {
                let Some(thread) = self
                    .record(id, cx)
                    .filter(|thread| thread.archived_at.is_none())
                else {
                    return;
                };
                self.title.menu = None;
                self.sidebar
                    .update(cx, |sidebar, cx| sidebar.open_row_menu(&thread, window, cx));
            }
            Event::RemoveProject(id, action) => {
                if let Some(action) = action.borrow_mut().take() {
                    self.remove_project(id.clone(), action, cx);
                }
            }
            Event::AgentRules(id) => super::rules::open_project(id.clone(), window, cx),
            Event::Reorder { id, before } => {
                self.reorder_project(id.clone(), before.clone(), cx);
            }
            Event::OpenSurface(open) => {
                let op = SurfaceOp::Open {
                    plugin: open.plugin.clone(),
                    id: open.id.clone(),
                };
                crate::kagan::surface::ops::run_surface(self, op, window, cx);
            }
            #[cfg(feature = "desktop")]
            Event::CloseSurface(close) => {
                let op = SurfaceOp::Close {
                    plugin: close.plugin.clone(),
                    id: close.id.clone(),
                };
                crate::kagan::surface::ops::run_surface(self, op, window, cx);
            }
            Event::ClosePage => {
                crate::kagan::surface::ops::close_page(self, &ClosePage, window, cx);
            }
            Event::Threads => {
                crate::kagan::surface::ops::run_surface(self, SurfaceOp::Threads, window, cx);
            }
            Event::ManagePlugins => self.manage_plugins(window, cx),
            Event::Settings => self.toggle_settings(&OpenSettings, window, cx),
            Event::RowPick(id, pick) => self.thread_pick(id, pick.clone(), window, cx),
            Event::MoveThread(id) => {
                let thread = self
                    .record(id, cx)
                    .filter(|thread| thread.archived_at.is_none());
                if let Some(thread) = thread {
                    self.open_move_menu_for(&thread, window, cx);
                }
            }
            Event::Archived => self.show_archived(window, cx),
            Event::Automations => {
                crate::kagan::automations::show_automations(self, None, window, cx);
            }
        }
    }

    fn remove_project(
        &mut self,
        project: ProjectId,
        action: crate::kagan::PersonAction,
        cx: &mut Context<Self>,
    ) {
        // The banner names the last refusal; the next attempt and its question replace it.
        self.note = None;
        cx.notify();
        self.run_then_person_only(
            Op::Project(ProjectOp::Remove { id: project }),
            action,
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
                Center::Project { page, .. } => Some(page.read(cx).project().clone()),
                _ => None,
            },
            tool: self.slots.tool.as_ref().map(|slot| slot.plugin.clone()),
            #[cfg(feature = "desktop")]
            footer: self
                .slots
                .footer
                .as_ref()
                .map(|slot| (slot.plugin.clone(), slot.contribution.clone())),
            pages: Pages {
                archived: self.shows_archived(),
                skills: self.shows_skills(),
                automations: matches!(self.screen.current(), Center::Automations { .. }),
            },
            in_settings: self.in_settings(),
        }
    }

    pub(crate) fn focus_sidebar(
        &mut self,
        _: &FocusSidebar,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.slots.tool.is_some() || self.in_settings() {
            crate::kagan::surface::ops::run_surface(self, SurfaceOp::Threads, window, cx);
            if self.slots.tool.is_some() {
                return;
            }
            let kagan = cx.entity();
            window.defer(cx, move |window, cx| {
                kagan.update(cx, |this, cx| this.focus_sidebar(&FocusSidebar, window, cx));
            });
            return;
        }
        // A hidden list has one obvious door: show it and land on its row.
        if !self.panes.left {
            self.focus_left(window, cx);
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
            FocusWalk::Sidebar => self.focus_left(window, cx),
            FocusWalk::Terminal => self.focus_work(window, cx),
            FocusWalk::Panels => {
                if !self.focus_right(window, cx) {
                    crate::kagan::right::tab::focus_right_panel(self, window, cx);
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
            crate::kagan::screen::state::Shown::Thread(view) => {
                view.focus_handle(cx).contains_focused(window, cx)
            }
            crate::kagan::screen::state::Shown::Chat(view) => {
                view.read(cx).focus_handle(cx).contains_focused(window, cx)
            }
            crate::kagan::screen::state::Shown::Nothing
            | crate::kagan::screen::state::Shown::Start(_) => {
                self.focus.contains_focused(window, cx)
            }
        }
    }

    pub(super) fn sidebar_target(&self, cx: &App) -> Option<String> {
        let sidebar = self.sidebar.read(cx);
        let candidate = if self.shows_archived() {
            Some("archived".to_owned())
        } else {
            self.shown_thread(cx)
                .map(|id| crate::kagan::sidebar::state::thread_row(&id))
                .or_else(|| {
                    sidebar
                        .chosen()
                        .map(|project| format!("{PROJECT_ROW}{project}"))
                })
        };
        sidebar.row_or_first(candidate)
    }
}
