mod almanac;
mod doors;
mod draft;
mod keys;
mod list;
mod op;
mod runs;
mod sentence;
mod store;
mod when;
mod words;

use gpui::{
    AnyElement, AppContext as _, Context, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, actions, div, px,
};
use kg_core::{Workspace, WorkspaceEvent};
use kg_domain::{
    Automation, AutomationId, AutomationOp, EnvironmentId, Link, Op, OpResult, Project, ProjectId,
};
use kg_kit::component::scroll::{Scrollbar, ScrollbarMode};
use kg_kit::component::{ActiveTheme as _, WindowExt as _, v_flex};

use super::Kagan;
use super::screen::{Center, FocusReturn};
use crate::HostClient;
use crate::design::{PageClose, PageHeader, almanac as geometry};
use crate::theme::{SpaceStep, TypeScale as _, space};
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;
use draft::Draft;
use words::Kind;

actions!(
    automations,
    [Close, Back, NextField, PreviousField, OpenRow]
);

const CONTEXT: &str = "AutomationsPage";
pub(super) const ROW_CONTEXT: &str = "AutomationRow";

pub(in crate::kagan) fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("escape", Back, Some(CONTEXT)),
        KeyBinding::new("enter", OpenRow, Some(ROW_CONTEXT)),
        KeyBinding::new("tab", NextField, Some(CONTEXT)),
        KeyBinding::new("shift-tab", PreviousField, Some(CONTEXT)),
    ]
}

pub(in crate::kagan) struct Seed {
    pub project: Option<ProjectId>,
    pub name: String,
    pub program: Option<String>,
    pub link: Link,
    pub environment: Option<EnvironmentId>,
}

pub(super) struct RowFocus {
    pub id: AutomationId,
    pub row: FocusHandle,
    pub switch: FocusHandle,
    pub menu: FocusHandle,
}

pub(super) struct Open {
    automation: Option<Automation>,
    edit: Draft,
    runs: bool,
}

impl Open {
    fn tab_order(
        &self,
        programs: &[String],
        runs_opens: &[FocusHandle],
        cx: &gpui::App,
    ) -> Vec<FocusHandle> {
        let edit = &self.edit;
        let program = edit.program.read(cx).value().trim().to_owned();
        let agent = crate::kagan::picker::mark::is_acp_program(&program, cx);
        let mut order = vec![edit.back_focus.clone()];
        if self.automation.is_some() {
            // The header's switch and menu, drawn on this page's title line.
            order.push(edit.switch_focus.clone());
            order.push(edit.menu_focus.clone());
        }
        if edit.editing.is_none() {
            order.push(edit.project_focus.clone());
        }
        order.push(edit.name.read(cx).focus_handle(cx));
        // When: the repeat, then the controls that kind draws.
        order.push(edit.kind_focus.clone());
        match edit.kind {
            Kind::Daily | Kind::Weekdays => {
                order.push(edit.hour_focus.clone());
                order.push(edit.minute_focus.clone());
            }
            Kind::Every | Kind::Once => order.push(edit.minutes_focus.clone()),
            Kind::Cron => order.push(edit.value.read(cx).focus_handle(cx)),
        }
        // Agent, then Run as when the program is an agent.
        if edit.custom {
            order.push(edit.program.read(cx).focus_handle(cx));
            if !programs.is_empty() {
                order.push(edit.program_pick_focus.clone());
            }
        } else {
            order.push(edit.program_focus.clone());
        }
        if agent {
            order.push(edit.link_focus.clone());
        }
        order.push(edit.folder_focus.clone());
        if agent && edit.link == Link::Acp {
            order.push(edit.options.read(cx).focus_handle(cx));
        }
        order.push(edit.text.read(cx).focus_handle(cx));
        if self.automation.is_some() {
            order.push(edit.runs_focus.clone());
            if self.runs {
                order.extend(runs_opens.iter().cloned());
            }
        }
        if edit.changed(cx) || edit.editing.is_none() {
            order.push(edit.cancel_focus.clone());
        }
        if edit.changed(cx) && edit.saveable(cx) {
            order.push(edit.save_focus.clone());
        }
        order
    }
}

pub(in crate::kagan) struct Page {
    pub(super) rows: Vec<Automation>,
    projects: Vec<Project>,
    programs: Vec<String>,
    pub(super) open: Option<Open>,
    pub(super) focuses: Vec<RowFocus>,
    note: Option<SharedString>,
    focus: FocusHandle,
    pub(super) close_focus: FocusHandle,
    // The header's New automation, so the page's keyboard ring holds it too.
    pub(super) new_focus: FocusHandle,
    // The empty state's one action, so an empty page's keyboard ring holds both of its controls.
    pub(super) empty_focus: FocusHandle,
    // The `Open` button of each run listed under `All runs`, so the page's ring holds them.
    pub(super) runs_opens: Vec<FocusHandle>,
    pub(super) scroll: gpui::ScrollHandle,
    load: Option<Task<()>>,
    change: Option<Task<()>>,
    kagan: gpui::WeakEntity<Kagan>,
    _watch: Subscription,
}

impl Page {
    pub(in crate::kagan) fn new(
        seed: Option<Seed>,
        kagan: gpui::WeakEntity<Kagan>,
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
            new_focus: cx.focus_handle().tab_stop(true),
            empty_focus: cx.focus_handle().tab_stop(true),
            runs_opens: Vec::new(),
            scroll: gpui::ScrollHandle::new(),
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

    pub(in crate::kagan) fn focus(&self, cx: &gpui::App) -> FocusHandle {
        if let Some(open) = &self.open {
            return match open.automation {
                Some(_) => open.edit.name.read(cx).focus_handle(cx),
                None => open.edit.kind_focus.clone(),
            };
        }
        self.rows
            .first()
            .and_then(|row| self.row_focus(&row.id).map(|focus| focus.row.clone()))
            .unwrap_or_else(|| self.close_focus.clone())
    }

    pub(super) fn close_focus(&self) -> FocusHandle {
        self.close_focus.clone()
    }

    pub(super) fn row_focus(&self, id: &AutomationId) -> Option<&RowFocus> {
        self.focuses.iter().find(|row| &row.id == id)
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
        let link = if crate::kagan::picker::mark::is_acp_program(&program, cx) {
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
        self.start_new(edit, window, cx);
    }

    fn start_new(&mut self, edit: Draft, window: &mut Window, cx: &mut Context<Self>) {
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
        self.start_new(edit, window, cx);
    }

    fn rebuild(
        &self,
        automation: &Automation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Draft, FocusHandle)> {
        let project = self
            .projects
            .iter()
            .find(|project| project.id == automation.project_id)
            .cloned()?;
        let edit = Draft::from(&project, automation, window, cx);
        let focus = edit.name.read(cx).focus_handle(cx);
        Some((edit, focus))
    }

    pub(super) fn open_one(
        &mut self,
        automation: Automation,
        runs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((edit, focus)) = self.rebuild(&automation, window, cx) else {
            return;
        };
        self.open = Some(Open {
            automation: Some(automation),
            edit,
            runs,
        });
        self.note = None;
        self.scroll_to_top();
        window.focus(&focus, cx);
        cx.notify();
    }

    // A new automation opens on its first bracket.
    fn focus_first_bracket(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = &self.open {
            let focus = open.edit.kind_focus.clone();
            window.focus(&focus, cx);
        }
    }

    pub(super) fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(automation) = self.open.as_ref().and_then(|open| open.automation.clone()) else {
            self.back(window, cx);
            return;
        };
        let Some((edit, focus)) = self.rebuild(&automation, window, cx) else {
            return;
        };
        if let Some(open) = &mut self.open {
            open.automation = Some(automation);
            open.edit = edit;
        }
        self.note = None;
        window.focus(&focus, cx);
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

    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let Ok(op) = open.edit.op(cx) else {
            return;
        };
        let task = match HostClient::try_global(cx) {
            Some(host) => host.dispatch(op, cx),
            None => Workspace::dispatch(op, cx),
        };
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

    pub(super) fn delete(
        id: AutomationId,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = cx.entity().downgrade();
        let focus = cx.focus_handle().tab_stop(true);
        let footer_focus = focus.clone();
        let title = SharedString::from(format!("Delete the automation “{name}”?"));
        window.open_alert_dialog(cx, move |dialog, _, cx| {
            let page = page.clone();
            let id = id.clone();
            dialog
                .title(title.clone())
                .footer(crate::kagan::controls::confirm_footer(
                    "automation-delete",
                    "Delete",
                    &footer_focus,
                    cx.theme().danger,
                    cx.theme().danger_foreground,
                    cx,
                ))
                .on_ok(move |_, window, cx| {
                    _ = page.update(cx, |page, cx| {
                        page.send(
                            Op::Automation(AutomationOp::Delete {
                                id: id.clone(),
                                confirmed: true,
                            }),
                            window,
                            cx,
                        );
                    });
                    true
                })
        });
        window.focus(&focus, cx);
    }

    fn send(&mut self, op: Op, window: &mut Window, cx: &mut Context<Self>) {
        let task = match HostClient::try_global(cx) {
            Some(host) => host.dispatch(op, cx),
            None => Workspace::dispatch(op, cx),
        };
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
        self.scroll.set_offset(gpui::point(px(0.), px(0.)));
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

fn projects(cx: &gpui::App) -> Vec<Project> {
    Workspace::global(cx).read(cx).sidebar(cx).projects
}

impl Page {
    // The page's one title line and the two things a person does from it.
    fn header(&self, cx: &mut Context<Page>) -> AnyElement {
        PageHeader::new("automations-title", "Automations")
            .subtitle(
                "A named text, a program, and a time. A due one starts a thread while kagan is open.",
            )
            .actions(almanac::door(
                crate::design::Button::secondary("automation-new", "New automation")
                    .focus(&self.new_focus)
                    .on_click(cx.listener(|this, _, window, cx| this.new_one(window, cx))),
                Page::new_one,
                cx,
            ))
            .close(PageClose::action(
                "automations-close",
                self.close_focus.clone(),
                Close,
            ))
            .into_any_element()
    }

    // The scrolling column: the list or the one automation, with the cue that more is below.
    fn body(&mut self, window: &mut Window, cx: &mut Context<Page>) -> AnyElement {
        // The Open button of each listed run is made here, in the frame that draws them, so the
        // page's ring holds the controls that are on screen.
        let opened = self
            .open
            .as_ref()
            .filter(|open| open.runs)
            .and_then(|open| open.automation.as_ref())
            .map_or_default(|automation| {
                automation
                    .runs
                    .iter()
                    .rev()
                    .take(10)
                    .map(|run| run.thread_id.clone())
                    .collect::<Vec<_>>()
            });
        self.runs_opens = opened
            .into_iter()
            .map(|thread| {
                crate::kagan::tab_stop(
                    window,
                    cx,
                    gpui::ElementId::Name(format!("automation-open-focus-{thread}").into()),
                )
            })
            .collect();
        let content = match &self.open {
            Some(open) => {
                let project = self
                    .projects
                    .iter()
                    .find(|project| project.id == open.edit.project);
                almanac::body(self, open, project, window, cx)
            }
            None => v_flex()
                .w_full()
                .max_w(px(geometry::COLUMN))
                .mx_auto()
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
                    .find(|project| project.id == open.edit.project);
                almanac::header(self, open, project, window, cx)
            }
            None => self.header(cx),
        };
        let column = match self.open {
            Some(_) => crate::design::prose::MEASURE,
            None => geometry::COLUMN,
        };
        let head = div().w_full().max_w(px(column)).mx_auto().child(head);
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
        self.close_center(cx);
        self.return_focus(FocusReturn::Center, window, cx);
        cx.notify();
    }
}
