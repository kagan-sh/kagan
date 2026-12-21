use crate::HostClient;
use gpui::{Context, Window};
use kg_core::Workspace;
use kg_domain::{AutomationOp, Link, Op, OpResult, Program, ProgramOp, ProjectOp};

use super::Page;

impl Page {
    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        let listed = match HostClient::try_global(cx) {
            Some(host) => {
                host.dispatch(Op::Automation(AutomationOp::List { project_id: None }), cx)
            }
            None => {
                Workspace::dispatch(Op::Automation(AutomationOp::List { project_id: None }), cx)
            }
        };
        let projects = match HostClient::try_global(cx) {
            Some(host) => host.dispatch(Op::Project(ProjectOp::List), cx),
            None => Workspace::dispatch(Op::Project(ProjectOp::List), cx),
        };
        let programs = match HostClient::try_global(cx) {
            Some(host) => host.dispatch(Op::Program(ProgramOp::Discover { project_id: None }), cx),
            None => Workspace::dispatch(Op::Program(ProgramOp::Discover { project_id: None }), cx),
        };
        self.load = Some(cx.spawn(async move |this, cx| {
            let listed = listed.await;
            let projects = projects.await;
            let programs = programs.await;
            _ = this.update_in(cx, |this, window, cx| {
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
                this.seed_program(window, cx);
                this.keep_open(cx);
                cx.notify();
            });
        }));
    }

    // A new automation whose project names no program waits for the list, then runs the first
    // installed one, so its sentence never reads `Pick a program` over a machine that has them.
    fn seed_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(program) = self.programs.first().cloned() else {
            return;
        };
        let Some(open) = &mut self.open else {
            return;
        };
        if open.automation.is_some() || open.edit.program_seeded(cx) {
            return;
        }
        let state = open.edit.program.clone();
        let chosen = program.clone();
        state.update(cx, |state, cx| state.set_value(chosen, window, cx));
        let link = if crate::kagan::picker::mark::is_acp_program(&program, cx) {
            Link::Acp
        } else {
            Link::Terminal
        };
        open.edit.link = link;
        open.edit.program_seeded = true;
    }

    // Every row keeps one focus handle while it is listed, so Tab and the switch stay on it.
    fn sync_focuses(&mut self, cx: &mut Context<Self>) {
        let rows = self.rows.clone();
        self.focuses = rows
            .into_iter()
            .map(|automation| {
                let id = automation.id;
                let kept = self.focuses.iter().find(|row| row.id == id);
                // A tracked handle keeps whatever `tab_stop` it was made with, so the three are
                // made as stops; a hidden control is never painted, so it is never inserted.
                let stop = || cx.focus_handle().tab_stop(true);
                super::RowFocus {
                    row: kept.map_or_else(&stop, |row| row.row.clone()),
                    switch: kept.map_or_else(&stop, |row| row.switch.clone()),
                    menu: kept.map_or_else(&stop, |row| row.menu.clone()),
                    id,
                }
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
