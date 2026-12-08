//! The automations page: every automation as one sentence, and one automation as its almanac.

mod almanac;
mod draft;
mod list;
mod runs;
mod sentence;
mod store;
mod words;

use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, actions, div, px,
};
use kg_core::{Workspace, WorkspaceEvent};
use kg_domain::{
    Automation, AutomationId, AutomationOp, EnvironmentId, Link, Op, OpResult, Project, ProjectId,
};

use super::Kagan;
use super::screen::{Center, FocusReturn};
use crate::design::{PageClose, PageHeader, almanac as geometry};
use crate::kagan::controls::control;
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::{Facts, bounds};
use draft::Draft;

actions!(
    automations,
    [Close, Back, NextField, PreviousField, OpenRow]
);

const CONTEXT: &str = "AutomationsPage";

pub(in crate::kagan) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("escape", Back, Some(CONTEXT)),
        KeyBinding::new("enter", OpenRow, Some(CONTEXT)),
        KeyBinding::new("tab", NextField, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousField, Some(CONTEXT)),
    ]
}

/// What the page opens with: a new automation for a project, optionally from a thread's setup.
pub(in crate::kagan) struct Seed {
    pub project: Option<ProjectId>,
    pub name: String,
    pub program: Option<String>,
    pub link: Link,
    pub environment: Option<EnvironmentId>,
}

/// The one automation the page has open, and whether its runs are listed under it.
struct Open {
    automation: Option<Automation>,
    edit: Draft,
    runs: bool,
}

pub(in crate::kagan) struct Page {
    rows: Vec<Automation>,
    projects: Vec<Project>,
    programs: Vec<String>,
    open: Option<Open>,
    /// One focus handle per row, so Tab reaches a row and its controls show when it does.
    focuses: Vec<(AutomationId, FocusHandle)>,
    note: Option<SharedString>,
    focus: FocusHandle,
    close_focus: FocusHandle,
    scroll: gpui_kit::ScrollHandle,
    load: Option<Task<()>>,
    change: Option<Task<()>>,
    kagan: gpui_kit::WeakEntity<Kagan>,
    _watch: Subscription,
}

impl Page {
    pub(in crate::kagan) fn new(
        seed: Option<Seed>,
        kagan: gpui_kit::WeakEntity<Kagan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let projects = projects(cx);
        let mut page = Self {
            rows: Vec::new(),
            projects,
            programs: Vec::new(),
            open: None,
            focuses: Vec::new(),
            note: None,
            focus: cx.focus_handle(),
            close_focus: cx.focus_handle().tab_stop(true),
            scroll: gpui_kit::ScrollHandle::new(),
            load: None,
            change: None,
            kagan,
            _watch: cx.subscribe(&Workspace::global(cx), |this, _, event, cx| {
                if matches!(event, WorkspaceEvent::Changed) {
                    this.reload(cx);
                }
            }),
        };
        if let Some(seed) = seed {
            page.open_seed(seed, window, cx);
        }
        page.reload(cx);
        page
    }

    pub(in crate::kagan) fn focus(&self, cx: &gpui_kit::App) -> FocusHandle {
        if let Some(open) = &self.open {
            return match open.automation {
                Some(_) => open.edit.name_focus(cx),
                None => open.edit.kind_focus(),
            };
        }
        self.rows
            .first()
            .and_then(|row| self.row_focus(&row.id))
            .unwrap_or_else(|| self.close_focus.clone())
    }

    pub(super) fn close_focus(&self) -> FocusHandle {
        self.close_focus.clone()
    }

    pub(super) fn row_focus(&self, id: &AutomationId) -> Option<FocusHandle> {
        self.focuses
            .iter()
            .find(|(row, _)| row == id)
            .map(|(_, focus)| focus.clone())
    }

    // A new automation from a thread's own setup, or a project's empty sentence.
    fn open_seed(&mut self, seed: Seed, window: &mut Window, cx: &mut Context<Self>) {
        let project = seed
            .project
            .as_ref()
            .and_then(|id| self.projects.iter().find(|project| &project.id == id))
            .or_else(|| self.projects.first())
            .cloned();
        let Some(project) = project else {
            return;
        };
        let program = seed
            .program
            .clone()
            .or_else(|| project.program.clone())
            .or_else(|| self.programs.first().cloned())
            .unwrap_or_default();
        let link = if kg_domain::acp_command(&program).is_some() {
            seed.link
        } else {
            Link::Terminal
        };
        let edit = Draft::seeded(
            &project,
            program,
            link,
            seed.environment,
            &seed.name,
            window,
            cx,
        );
        self.open = Some(Open {
            automation: None,
            edit,
            runs: false,
        });
        self.note = None;
        self.scroll_to_top();
        self.focus_first_bracket(window, cx);
        cx.notify();
    }

    pub(super) fn new_one(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self
            .projects
            .iter()
            .find(|project| project.kind == kg_domain::ProjectKind::Personal)
            .or_else(|| self.projects.first())
            .cloned()
        else {
            return;
        };
        let edit = Draft::new(&project, &self.programs, window, cx);
        self.open = Some(Open {
            automation: None,
            edit,
            runs: false,
        });
        self.note = None;
        self.scroll_to_top();
        self.focus_first_bracket(window, cx);
        cx.notify();
    }

    pub(super) fn open_one(
        &mut self,
        automation: Automation,
        runs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self
            .projects
            .iter()
            .find(|project| project.id == automation.project_id)
            .cloned()
        else {
            return;
        };
        let focus = automation.id.clone();
        let edit = Draft::from(&project, &automation, window, cx);
        self.open = Some(Open {
            automation: Some(automation),
            edit,
            runs,
        });
        self.note = None;
        self.scroll_to_top();
        self.focus_row(&focus, window, cx);
        cx.notify();
    }

    // A saved automation opens on its name; a new one on its first bracket.
    fn focus_first_bracket(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = &self.open {
            let focus = open.edit.kind_focus();
            window.focus(&focus, cx);
        }
    }

    fn focus_row(&self, id: &AutomationId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.row_focus(id) {
            window.focus(&focus, cx);
        } else if let Some(open) = &self.open {
            let focus = open.edit.name_focus(cx);
            window.focus(&focus, cx);
        }
    }

    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(automation) = self.open.as_ref().and_then(|open| open.automation.clone()) else {
            self.back(window, cx);
            return;
        };
        let Some(project) = self
            .projects
            .iter()
            .find(|project| project.id == automation.project_id)
            .cloned()
        else {
            return;
        };
        let focus = automation.id.clone();
        let edit = Draft::from(&project, &automation, window, cx);
        if let Some(open) = &mut self.open {
            open.edit = edit;
        }
        self.note = None;
        self.focus_row(&focus, window, cx);
        cx.notify();
    }

    pub(super) fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.take().is_none() {
            self.close(window, cx);
            return;
        }
        self.note = None;
        self.scroll_to_top();
        window.focus(&self.close_focus, cx);
        cx.notify();
    }

    pub(super) fn show_runs(&mut self, runs: bool, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            open.runs = runs;
        }
        cx.notify();
    }

    // Enter on a focused row opens it, so the list is a keyboard away from one automation.
    fn open_focused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self
            .focuses
            .iter()
            .find(|(_, focus)| focus.is_focused(window))
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        let Some(automation) = self.rows.iter().find(|row| row.id == id).cloned() else {
            return;
        };
        self.open_one(automation, false, window, cx);
    }

    fn next_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Tab from the page's Close enters the list it heads, so the rows are a keyboard away.
        if self.open.is_none() && self.close_focus.is_focused(window) {
            let first = self.rows.first().map(|row| row.id.clone());
            if let Some(focus) = first.as_ref().and_then(|id| self.row_focus(id)) {
                window.focus(&focus, cx);
                return;
            }
        }
        window.focus_next(cx);
        self.reveal_focused(window, cx);
    }

    fn previous_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus_prev(cx);
        self.reveal_focused(window, cx);
    }

    // The page scrolls the control the keyboard just reached into view.
    fn reveal_focused(&self, window: &Window, cx: &gpui_kit::App) {
        let Some(id) = self.focused_id(window, cx) else {
            return;
        };
        let Some(field) = bounds(window, id) else {
            return;
        };
        let viewport = self.scroll.bounds();
        if viewport.size.height <= px(0.) {
            return;
        }
        let margin = px(space(SpaceStep::Xl, cx));
        let current = self.scroll.offset();
        let y = if field.bottom() + margin > viewport.bottom() {
            current.y - (field.bottom() + margin - viewport.bottom())
        } else if field.top() - margin < viewport.top() {
            current.y + (viewport.top() - (field.top() - margin))
        } else {
            return;
        };
        self.scroll.set_offset(gpui_kit::point(current.x, y));
    }

    // The id the page draws the focused control under, so Tab can scroll it into view.
    fn focused_id(&self, window: &Window, cx: &gpui_kit::App) -> Option<&'static str> {
        let focus = window.focused(cx)?;
        if self.close_focus.contains(&focus, window) {
            return Some("automations-close");
        }
        let open = self.open.as_ref()?;
        let fields = [
            ("automation-name", open.edit.name_focus(cx)),
            ("automation-when-kind", open.edit.kind_focus()),
            ("automation-when", open.edit.value_focus(cx)),
            ("automation-program", open.edit.program_line_focus(cx)),
            ("automation-folder", open.edit.folder_focus()),
            ("automation-link", open.edit.link_focus()),
            (
                "automation-text",
                open.edit.text().read(cx).focus_handle(cx),
            ),
        ];
        fields
            .into_iter()
            .find(|(_, handle)| *handle == focus || handle.contains(&focus, window))
            .map(|(id, _)| id)
    }

    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let Ok(op) = open.edit.op(cx) else {
            return;
        };
        let task = Workspace::dispatch(op, cx);
        self.change = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |this, _, cx| {
                match result {
                    Ok(OpResult::Automation(saved)) => this.saved(saved, cx),
                    Ok(_) => this.reload(cx),
                    Err(error) => this.note = Some(error.to_string().into()),
                }
                this.reload(cx);
                cx.notify();
            });
        }));
    }

    // A save keeps the page where it is: the sentence now reads what is stored.
    fn saved(&mut self, automation: Automation, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.open {
            open.edit.keep(&automation, cx);
            open.automation = Some(automation);
        }
        self.note = None;
    }

    pub(super) fn toggle(
        &mut self,
        automation: &Automation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let op = if automation.paused {
            AutomationOp::Resume {
                id: automation.id.clone(),
            }
        } else {
            AutomationOp::Pause {
                id: automation.id.clone(),
            }
        };
        self.send(Op::Automation(op), window, cx);
    }

    pub(super) fn run_now(
        &mut self,
        id: AutomationId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.send(Op::Automation(AutomationOp::Run { id }), window, cx);
    }

    pub(super) fn delete(&mut self, id: AutomationId, window: &mut Window, cx: &mut Context<Self>) {
        self.send(Op::Automation(AutomationOp::Delete { id }), window, cx);
    }

    fn send(&mut self, op: Op, window: &mut Window, cx: &mut Context<Self>) {
        let task = Workspace::dispatch(op, cx);
        self.change = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |this, _, cx| {
                if let Err(error) = result {
                    this.note = Some(error.to_string().into());
                }
                this.reload(cx);
                cx.notify();
            });
        }));
    }

    fn scroll_to_top(&self) {
        self.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(kagan) = self.kagan.upgrade() {
            kagan.update(cx, |kagan, cx| kagan.leave_automations(window, cx));
        }
    }

    pub(super) fn project_name(&self, id: &ProjectId) -> String {
        crate::kagan::sidebar::project_name(
            &self.projects,
            &crate::kagan::sidebar::parent_suffixes(&self.projects),
            id,
        )
    }
}

fn projects(cx: &gpui_kit::App) -> Vec<Project> {
    Workspace::global(cx).read(cx).sidebar(cx).projects
}

impl Page {
    // The page's one title line and the two things a person does from it.
    fn header(&self, cx: &mut Context<Page>) -> AnyElement {
        PageHeader::new("automations-title", "Automations")
            .subtitle(
                "A named text, a program, and a time. A due one starts a thread while kagan is open.",
            )
            .actions(control(
                "automation-new",
                Facts::button("New automation"),
                Button::new("button-automation-new")
                    .small()
                    .outline()
                    .label("New automation")
                    .on_click(cx.listener(|this, _, window, cx| this.new_one(window, cx))),
            ))
            .close(PageClose::action(
                "automations-close",
                self.close_focus.clone(),
                Close,
            ))
            .into_any_element()
    }

    // The scrolling column: the list or the one automation, with the cue that more is below.
    fn body(&self, window: &Window, cx: &mut Context<Page>) -> AnyElement {
        let content = match &self.open {
            Some(open) => {
                let project = self
                    .projects
                    .iter()
                    .find(|project| project.id == *open.edit.project());
                almanac::body(self, open, project, window, cx)
            }
            None => v_flex()
                .w_full()
                .max_w(px(geometry::COLUMN))
                .gap(px(space(SpaceStep::Sm, cx)))
                .children(list::body(self, window, cx))
                .into_any_element(),
        };
        div()
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .id("automations-scroll")
                    .size_full()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .ui_container()
                    .child(
                        v_flex()
                            .w_full()
                            .gap(px(space(SpaceStep::Xl, cx)))
                            .child(content),
                    ),
            )
            .child(
                div()
                    .id("automations-scrollbar")
                    .ui_container()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(-Scrollbar::width())
                    .w(Scrollbar::width())
                    .child(
                        Scrollbar::vertical(&self.scroll)
                            .id("automations-scrollbar-bar")
                            .mode(ScrollbarMode::Always)
                            .viewport_from_layout(),
                    ),
            )
            .into_any_element()
    }
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let note = self.note.clone();
        let head = match &self.open {
            Some(open) => {
                let project = self
                    .projects
                    .iter()
                    .find(|project| project.id == *open.edit.project());
                almanac::header(self, open, project, window, cx)
            }
            None => self.header(cx),
        };
        let body = self.body(window, cx);
        v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Close, window, cx| this.close(window, cx)))
            .on_action(cx.listener(|this, _: &Back, window, cx| this.back(window, cx)))
            .on_action(cx.listener(|this, _: &OpenRow, window, cx| {
                this.open_focused(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextField, window, cx| {
                this.next_field(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousField, window, cx| {
                this.previous_field(window, cx);
            }))
            .size_full()
            .min_h_0()
            .p(px(space(SpaceStep::Xl, cx)))
            .gap(px(space(SpaceStep::Xl, cx)))
            .child(head)
            .children(note.map(|note| {
                div()
                    .id("automation-note")
                    .type_caption(cx)
                    .text_color(cx.theme().danger)
                    .ui_observe_as(Facts::label("Automation note", note.clone()))
                    .child(note)
            }))
            .child(body)
    }
}

impl Kagan {
    pub(in crate::kagan) fn open_automations(
        &mut self,
        seed: Option<Seed>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.screen.current(), Center::Automations(_)) {
            self.screen.remember_center(window, cx);
        }
        self.cancel_build_start();
        self.dismiss_thread_menus(cx);
        self.close_rename();
        let kagan = cx.entity().downgrade();
        let page = cx.new(|cx| Page::new(seed, kagan, window, cx));
        let focus = page.read(cx).focus(cx);
        self.open_center(Center::Automations(page), window, cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn new_automation_from_thread(
        &mut self,
        id: &kg_domain::ThreadId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = self.record(id, cx).cloned() else {
            return;
        };
        self.open_automations(
            Some(Seed {
                project: Some(thread.project_id.clone()),
                name: thread.title.clone(),
                program: Some(thread.provider.clone()),
                link: thread.link,
                environment: thread.environment_id.clone(),
            }),
            window,
            cx,
        );
    }

    pub(super) fn show_automations(
        &mut self,
        project: Option<ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_automations(
            project.map(|project| Seed {
                project: Some(project),
                name: String::new(),
                program: None,
                link: Link::Acp,
                environment: None,
            }),
            window,
            cx,
        );
    }

    pub(in crate::kagan) fn leave_automations(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.screen.close();
        self.return_focus(FocusReturn::Center, window, cx);
        cx.notify();
    }
}
