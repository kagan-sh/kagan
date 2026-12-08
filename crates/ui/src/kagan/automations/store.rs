//! The page's store: the automations it lists, the projects and programs behind them, and the
//! copy of the one automation it has open.

use gpui_kit::Context;
use kg_core::Workspace;
use kg_domain::{AutomationOp, Op, OpResult, Program, ProgramOp, ProjectOp};

use super::Page;

impl Page {
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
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
                    this.sync_focuses(cx);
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
                this.keep_open(cx);
                cx.notify();
            });
        }));
    }

    // Every row keeps one focus handle while it is listed, so Tab and the switch stay on it.
    fn sync_focuses(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows.clone();
        self.focuses = rows
            .into_iter()
            .map(|automation| {
                let id = automation.id;
                let focus = self
                    .focuses
                    .iter()
                    .find(|(row, _)| *row == id)
                    .map_or_else(|| cx.focus_handle(), |(_, focus)| focus.clone());
                (id, focus)
            })
            .collect();
    }

    // The open automation follows the store; one the store no longer has returns to the list.
    fn keep_open(&mut self, cx: &mut Context<Self>) {
        let Some(current) = self.open.as_ref().and_then(|open| open.automation.clone()) else {
            return;
        };
        if let Some(row) = self.rows.iter().find(|row| row.id == current.id).cloned() {
            if let Some(open) = &mut self.open {
                open.automation = Some(row);
            }
        } else {
            self.open = None;
            cx.notify();
        }
    }
}
