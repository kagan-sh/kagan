//! The automations page: every automation, its time, its runs, and the form that makes one.

mod form;
mod row;

use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, actions, div, px,
};
use kg_core::{Workspace, WorkspaceEvent};
use kg_domain::{
    Automation, AutomationId, AutomationOp, EnvironmentId, EnvironmentSpec, Link, Op, OpResult,
    Program, ProgramOp, Project, ProjectId, ProjectOp,
};

use super::Kagan;
use super::screen::{Center, FocusReturn};
use crate::kagan::controls::{control, reported};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::{Facts, bounds};
use form::Form;

actions!(automations, [Close, NextField, PreviousField]);

const CONTEXT: &str = "AutomationsPage";

pub(in crate::kagan) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("escape", Close, Some(CONTEXT)),
        KeyBinding::new("tab", NextField, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousField, Some(CONTEXT)),
    ]
}

/// What the page opens with: a new automation for a project, optionally from a thread's setup.
pub(in crate::kagan) struct Draft {
    pub project: Option<ProjectId>,
    pub name: String,
    pub program: Option<String>,
    pub link: Link,
    pub environment: Option<EnvironmentId>,
}

pub(in crate::kagan) struct Page {
    rows: Vec<Automation>,
    projects: Vec<Project>,
    programs: Vec<String>,
    form: Option<Form>,
    expanded: Option<AutomationId>,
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
        draft: Option<Draft>,
        kagan: gpui_kit::WeakEntity<Kagan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let projects = projects(cx);
        let mut page = Self {
            rows: Vec::new(),
            projects,
            programs: Vec::new(),
            form: None,
            expanded: None,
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
        if let Some(draft) = draft {
            page.open_draft(draft, window, cx);
        }
        page.reload(cx);
        page
    }

    pub(in crate::kagan) fn focus(&self) -> FocusHandle {
        self.close_focus.clone()
    }

    // The first field when the form is open, so typing reaches it; Close otherwise.
    fn focus_here(&self, cx: &gpui_kit::App) -> FocusHandle {
        self.form
            .as_ref()
            .map_or_else(|| self.close_focus.clone(), |form| form.focus(cx))
    }

    fn open_draft(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        let project = draft
            .project
            .as_ref()
            .and_then(|id| self.projects.iter().find(|project| &project.id == id))
            .or_else(|| self.projects.first())
            .cloned();
        let Some(project) = project else {
            return;
        };
        let programs = self.programs.clone();
        let program = draft
            .program
            .clone()
            .or_else(|| project.program.clone())
            .or_else(|| programs.first().cloned())
            .unwrap_or_default();
        let form = Form::draft(
            &project,
            form::Seed {
                name: &draft.name,
                text: "",
                program,
                link: draft.link,
                thread: draft.environment,
            },
            window,
            cx,
        );
        self.form = Some(form);
        self.note = None;
        if let Some(form) = &self.form {
            window.focus(&form.focus(cx), cx);
        }
    }

    pub(super) fn new_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self
            .projects
            .iter()
            .find(|project| project.kind == kg_domain::ProjectKind::Personal)
            .or_else(|| self.projects.first())
            .cloned()
        else {
            return;
        };
        let form = Form::new(&project, &self.programs, window, cx);
        window.focus(&form.focus(cx), cx);
        self.form = Some(form);
        self.note = None;
        self.scroll_to_top();
        cx.notify();
    }

    pub(super) fn edit(
        &mut self,
        automation: &Automation,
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
        let form = Form::editing(&project, automation, None, window, cx);
        window.focus(&form.focus(cx), cx);
        self.form = Some(form);
        self.note = None;
        self.scroll_to_top();
        cx.notify();
    }

    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        self.note = None;
        window.focus(&self.close_focus, cx);
        cx.notify();
    }

    fn focus_and_reveal(
        &mut self,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(focus, cx);
        self.reveal_focused(window, cx);
    }

    fn next_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus_next(cx);
        self.reveal_focused(window, cx);
    }

    fn previous_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus_prev(cx);
        self.reveal_focused(window, cx);
    }

    // The form's fields scroll under the pinned bar, so a Tab stop below the fold moves the
    // column just enough to show the field and its label.
    fn reveal_focused(&self, window: &Window, cx: &gpui_kit::App) {
        let Some(id) = self
            .form
            .as_ref()
            .and_then(|form| form.focused_id(window, cx))
        else {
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

    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_ref() else {
            return;
        };
        let op = match form.op(cx) {
            Ok(op) => op,
            Err(invalid) => {
                let focus = form.field_focus(invalid.field, cx);
                let note = invalid.note;
                self.note = Some(note.into());
                self.focus_and_reveal(&focus, window, cx);
                cx.notify();
                return;
            }
        };
        let task = Workspace::dispatch(op, cx);
        self.change = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(_) => {
                        this.form = None;
                        this.note = None;
                        window.focus(&this.close_focus, cx);
                        this.reload(cx);
                    }
                    Err(error) => this.note = Some(error.to_string().into()),
                }
                cx.notify();
            });
        }));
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

    pub(super) fn expand(&mut self, id: AutomationId, cx: &mut Context<Self>) {
        self.expanded = (self.expanded.as_ref() != Some(&id)).then_some(id);
        cx.notify();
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

    fn reload(&mut self, cx: &mut Context<Self>) {
        let listed =
            Workspace::dispatch(Op::Automation(AutomationOp::List { project_id: None }), cx);
        let projects = Workspace::dispatch(Op::Project(ProjectOp::List), cx);
        let programs =
            Workspace::dispatch(Op::Program(ProgramOp::Discover { project_id: None }), cx);
        self.load = Some(cx.spawn(async move |this, cx| {
            let listed = listed.await;
            let projects = projects.await;
            let programs = programs.await;
            _ = this.update(cx, |this, cx| {
                if let Ok(OpResult::Automations(rows)) = listed {
                    this.rows = rows;
                }
                if let Ok(OpResult::Projects(list)) = projects {
                    this.projects = list;
                }
                if let Ok(OpResult::Programs(list)) = programs {
                    this.programs = list
                        .programs
                        .into_iter()
                        .filter(Program::installed)
                        .map(|program| program.command)
                        .collect();
                }
                cx.notify();
            });
        }));
    }

    fn scroll_to_top(&self) {
        self.scroll.set_offset(gpui_kit::point(px(0.), px(0.)));
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.form.take().is_some() {
            self.note = None;
            window.focus(&self.close_focus, cx);
            cx.notify();
            return;
        }
        if let Some(kagan) = self.kagan.upgrade() {
            kagan.update(cx, |kagan, cx| kagan.leave_automations(window, cx));
        }
    }

    pub(super) fn project_name(&self, id: &ProjectId) -> String {
        form::project_name(&self.projects, id)
    }
}

fn projects(cx: &gpui_kit::App) -> Vec<Project> {
    Workspace::global(cx).read(cx).sidebar(cx).projects
}

fn environment_label(environment: &EnvironmentSpec) -> &'static str {
    match environment {
        EnvironmentSpec::ProjectDefault => "Project folder",
        EnvironmentSpec::Personal => "Personal folder",
        EnvironmentSpec::Reuse { .. } => "An existing folder",
        EnvironmentSpec::Worktree { .. } => "New worktree",
        EnvironmentSpec::ProjectOn { .. } => "Project folder on a branch",
    }
}

impl Page {
    // The page's one title line and the two things a person does from it.
    fn header(&self, cx: &mut Context<Page>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().type_title(cx).child("Automations"))
                    .child(
                        div()
                            .type_small(cx)
                            .text_color(muted)
                            .child("A named text, a program, and a time. A due one starts a thread while kagan is open."),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap(px(space(SpaceStep::Sm, cx)))
                    .child(control(
                        "automation-new",
                        Facts::button("New automation"),
                        Button::new("button-automation-new")
                            .small()
                            .outline()
                            .label("New automation")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_form(window, cx);
                            })),
                    ))
                    .child(reported(
                        "automations-close",
                        Facts {
                            focus: Some(self.close_focus.clone()),
                            ..Facts::button("Close")
                        },
                        div()
                            .id("automations-close-control")
                            .tab_stop(true)
                            .track_focus(&self.close_focus)
                            .px(px(space(SpaceStep::Sm, cx)))
                            .py(px(space(SpaceStep::Xs, cx)))
                            .rounded(cx.theme().radius)
                            .type_body(cx)
                            .focus(|close| close.border_1().border_color(cx.theme().ring))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close(window, cx);
                            }))
                            .child("Close"),
                    )),
            )
            .into_any_element()
    }
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let form = self
            .form
            .as_ref()
            .map(|form| form.render(&self.projects, &self.programs, cx));
        let rows: Vec<gpui_kit::AnyElement> = self
            .rows
            .iter()
            .map(|automation| {
                let expanded = self.expanded.as_ref() == Some(&automation.id);
                row::automation_row(self, automation, expanded, cx)
            })
            .collect();
        let note = self.note.clone();
        v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Close, window, cx| this.close(window, cx)))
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
            .child(self.header(cx))
            .children(note.map(|note| {
                div()
                    .id("automation-note")
                    .type_small(cx)
                    .text_color(cx.theme().danger)
                    .ui_observe_as(Facts::label("Automation note", note.clone()))
                    .child(note)
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("automations-scroll")
                            .ui_container()
                            .size_full()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(
                                v_flex()
                                    .w_full()
                                    .gap(px(space(SpaceStep::Xl, cx)))
                                    .children(form)
                                    .child(if self.rows.is_empty() {
                                        div()
                                            .id("automations-empty")
                                            .ui_observe_as(Facts::label(
                                                "Automations empty",
                                                "No automations yet.",
                                            ))
                                            .type_small(cx)
                                            .text_color(muted)
                                            .child("No automations yet. New automation starts one on a time you choose.")
                                            .into_any_element()
                                    } else {
                                        v_flex()
                                            .w_full()
                                            .gap(px(space(SpaceStep::Sm, cx)))
                                            .children(rows)
                                            .into_any_element()
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .id("automations-scrollbar")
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
                    ),
            )
            .children(self.form.as_ref().map(|_| {
                h_flex()
                    .id("automation-actions")
                    .ui_container()
                    .flex_shrink_0()
                    .w_full()
                    .pt(px(space(SpaceStep::Sm, cx)))
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(Form::actions(cx))
            }))
    }
}

impl Kagan {
    pub(in crate::kagan) fn open_automations(
        &mut self,
        draft: Option<Draft>,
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
        let page = cx.new(|cx| Page::new(draft, kagan, window, cx));
        let focus = page.read(cx).focus_here(cx);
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
            Some(Draft {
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
            project.map(|project| Draft {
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
