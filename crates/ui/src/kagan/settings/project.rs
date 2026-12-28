use crate::kagan::settings::project::state::Page;
use crate::theme::{SpaceStep, TypeScale as _, space};

use gpui::{
    AppContext as _, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    InteractiveElement as _, IntoElement, KeyBinding, ParentElement as _, Render, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, actions, div,
    px,
};
use kg_domain::{Op, OpResult, Program, ProgramOp, ProjectId, ProjectOp};
use kg_kit::component::menu::PopupMenu;
use kg_kit::component::scroll::ScrollableElement as _;
use kg_kit::component::{ActiveTheme as _, v_flex};

use super::group_block;
use super::row::{Group, Row, group, row};
use crate::design::{PageClose, PageHeader};
use crate::kagan::Kagan;
use crate::kagan::controls::{choice_item, choice_trigger, program_key};
use crate::kagan::rules::RulesEditor;
use crate::kagan::screen::FocusReturn;
use crate::kagan::screen::state::Center;
use crate::kagan::variables::Variables;
use crate::ui_observe::UiObserveExt as _;
use crate::ui_registry::Facts;

actions!(project_settings, [Close]);

const CONTEXT: &str = "ProjectSettings";

pub(crate) fn bindings() -> Vec<KeyBinding> {
    vec![KeyBinding::new("escape", Close, Some(CONTEXT))]
}

impl EventEmitter<DismissEvent> for Page {}

impl Page {
    pub(in crate::kagan) fn new(
        project: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let scope = project.clone();
        let variables = cx.new(|cx| Variables::new(Some(scope.clone()), window, cx));
        let rules = cx.new(|cx| RulesEditor::new(Some(scope), window, cx));
        let mut page = Self {
            frame: crate::ui_observe::FrameBounds::default(),
            project,
            covered: None,
            name: SharedString::default(),
            program: None,
            programs: Vec::new(),
            programs_loaded: false,
            focus: cx.focus_handle(),
            close_focus: cx.focus_handle().tab_stop(true),
            variables,
            rules,
            scroll: ScrollHandle::new(),
            note: None,
            load: None,
            change: None,
        };
        page.reload(cx);
        page
    }

    pub(in crate::kagan) fn project(&self) -> &ProjectId {
        &self.project
    }

    pub(in crate::kagan) fn close_focus(&self) -> FocusHandle {
        self.close_focus.clone()
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let op = Op::Project(ProjectOp::Get {
            id: self.project.clone(),
        });
        let project = crate::kagan::dispatch::send(op, cx);
        let op = Op::Program(ProgramOp::Discover {
            project_id: Some(self.project.clone()),
        });
        let programs = crate::kagan::dispatch::send(op, cx);
        self.load = Some(cx.spawn(async move |this, cx| {
            let project = project.await;
            let programs = programs.await;
            _ = this.update(cx, |this, cx| {
                if let Ok(OpResult::Project(project)) = project {
                    this.name = project.name.into();
                    this.program = project.program;
                }
                if let Ok(OpResult::Programs(list)) = programs {
                    this.programs = list
                        .programs
                        .into_iter()
                        .filter(Program::installed)
                        .collect();
                    this.programs_loaded = true;
                }
                cx.notify();
            });
        }));
    }

    fn pick(&mut self, program: Option<String>, cx: &mut Context<Self>) {
        let op = Op::Project(ProjectOp::SetProgram {
            id: self.project.clone(),
            program: program.clone(),
        });
        let task = crate::kagan::dispatch::send(op, cx);
        self.change = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| {
                match result {
                    Ok(_) => {
                        this.program = program;
                        this.note = None;
                    }
                    Err(error) => this.note = Some(error.to_string().into()),
                }
                cx.notify();
            });
        }));
    }

    fn program_label(&self) -> String {
        match &self.program {
            Some(stored) => self
                .programs
                .iter()
                .find(|program| &program.command == stored)
                .map_or_else(|| stored.clone(), |program| program.label.clone()),
            None => "First installed".to_owned(),
        }
    }

    fn program_row(&self, window: &mut Window, cx: &mut Context<Self>) -> Row {
        let label = self.program_label();
        let page = cx.entity().downgrade();
        let current = self.program.clone();
        let (picked, programs) = (current.clone(), self.programs.clone());
        let focus = crate::design::tab_stop(window, cx, "project-program-choice-focus");
        let choice = choice_trigger(
            &focus,
            "project-program-choice",
            label,
            move |menu, _, _| program_menu(menu, &page, picked.as_ref(), &programs),
        );
        let mut column = v_flex()
            .w_full()
            .items_end()
            .gap(px(crate::design::space(crate::design::SpaceStep::Sm, cx)))
            .child(choice);
        if let Some(stored) = current.filter(|stored| {
            self.programs_loaded && !self.programs.iter().any(|p| &p.command == stored)
        }) {
            let text = format!(
                "{stored} is not a listed program, so the first installed program is used."
            );
            column = column.child(
                div()
                    .id("project-program-missing")
                    .type_caption(cx)
                    .text_color(cx.theme().muted_foreground)
                    .ui_observe_as(Facts {
                        role: Role::Label,
                        ..Facts::button(text.clone())
                    })
                    .child(text),
            );
        }
        row(
            "project-program",
            "Program",
            "New threads in this project start with this program. Only installed programs are listed.",
            column.into_any_element(),
        )
    }

    fn groups(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Group> {
        let variables = row(
            "project-variables",
            "Variables",
            "Only for this project. A value here wins over the same name set in General.",
            self.variables.clone().into_any_element(),
        );
        let mut rules = row(
            "project-rules",
            "Rules",
            "Text each agent is told when it starts in this project. It comes after the global rules.",
            self.rules.clone().into_any_element(),
        );
        rules.wide = true;
        vec![
            Group {
                headed: true,
                ..group(
                    "project-variables",
                    "Environment variables",
                    vec![variables],
                )
            },
            Group {
                headed: true,
                ..group(
                    "project-program",
                    "Default program",
                    vec![self.program_row(window, cx)],
                )
            },
            Group {
                headed: true,
                ..group("project-rules", "Agent rules", vec![rules])
            },
        ]
    }
}

// The row a stored line marks. A line can be saved under several names, so only the first row that
// runs it is marked, the same row the trigger's label names.
pub(crate) fn marked_program(programs: &[Program], current: Option<&String>) -> Option<usize> {
    current.and_then(|stored| {
        programs
            .iter()
            .position(|program| &program.command == stored)
    })
}

fn program_menu(
    menu: PopupMenu,
    page: &gpui::WeakEntity<Page>,
    current: Option<&String>,
    programs: &[Program],
) -> PopupMenu {
    let marked = marked_program(programs, current);
    let menu = programs
        .iter()
        .enumerate()
        .fold(menu.scrollable(true), |menu, (index, program)| {
            let item = choice_item(
                format!("project-program-menu-{}", program_key(program)),
                program.label.clone(),
                marked == Some(index),
            );
            let pick = program.command.clone();
            let page = page.clone();
            menu.item(item.on_click(move |_, _, cx| {
                _ = page.update(cx, |page, cx| page.pick(Some(pick.clone()), cx));
            }))
        });
    let page = page.clone();
    menu.item(
        choice_item(
            "project-program-menu-first".to_owned(),
            "First installed".to_owned(),
            current.is_none(),
        )
        .on_click(move |_, _, cx| {
            _ = page.update(cx, |page, cx| page.pick(None, cx));
        }),
    )
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _frame = crate::ui_observe::frame_guard(window, &self.frame);
        let groups = self.groups(window, cx);
        let header = PageHeader::new("project-settings-title", "Project settings")
            .subtitle(self.name.clone())
            .close(PageClose::action(
                "project-settings-close",
                self.close_focus.clone(),
                Close,
            ));
        let page = v_flex()
            .id("project-settings-scroll")
            .size_full()
            .items_center()
            .p(px(space(SpaceStep::Xl, cx)))
            .gap(px(space(SpaceStep::Xl, cx)))
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .children(groups.into_iter().map(|group| {
                div()
                    .w_full()
                    .max_w(px(crate::design::geometry::forms::SETTINGS_COLUMN_WIDTH))
                    .child(group_block(group, cx))
            }));
        let content = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(page)
            .vertical_scrollbar(&self.scroll);
        v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(DismissEvent)))
            .size_full()
            .child(
                div()
                    .px(px(space(SpaceStep::Xl, cx)))
                    .pt(px(space(SpaceStep::Xl, cx)))
                    .child(header),
            )
            .children(self.note.clone().map(|note| {
                div()
                    .px(px(space(SpaceStep::Xl, cx)))
                    .type_caption(cx)
                    .text_color(cx.theme().danger)
                    .child(note)
            }))
            .child(content)
    }
}

impl Kagan {
    pub(in crate::kagan) fn open_project_page(
        &mut self,
        project: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Page> {
        let already_project = matches!(self.screen.current(), Center::Project { .. });
        let covered = match self.screen.current() {
            Center::Settings => Some(Center::Settings),
            Center::Work(_) => None,
            Center::Project { .. } => match self.screen.lay_aside() {
                Some(Center::Project { page, .. }) => {
                    page.update(cx, |page, _| page.covered.take())
                }
                _ => None,
            },
            _ => self.screen.lay_aside(),
        };
        if !already_project {
            self.screen.remember_center(window, cx);
        }
        let page = cx.new(|cx| Page::new(project, window, cx));
        let frame = self.frame.clone();
        page.update(cx, |page, _| {
            page.covered = covered;
            page.frame = frame;
        });
        let leave = cx.subscribe_in(&page, window, |this, _, _: &DismissEvent, window, cx| {
            this.leave_project_page(window, cx);
        });
        let focus = page.read(cx).focus.clone();
        self.open_center(
            Center::Project {
                page: page.clone(),
                _leave: leave,
            },
            window,
            cx,
        );
        window.focus(&focus, cx);
        cx.notify();
        page
    }

    pub(in crate::kagan) fn leave_project_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let covered = match self.screen.current() {
            Center::Project { page, .. } => page.update(cx, |page, _| page.covered.take()),
            _ => None,
        };
        let center = covered.unwrap_or_else(|| Center::Work(self.screen.shown().clone()));
        self.open_center(center, window, cx);
        self.return_focus(FocusReturn::Center, window, cx);
        cx.notify();
    }
}

pub(in crate::kagan) mod state;
#[cfg(test)]
#[path = "project_test.rs"]
mod tests;
