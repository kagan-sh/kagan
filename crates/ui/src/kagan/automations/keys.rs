//! The page's keyboard: which control Tab reaches next, where the focus is, and the rows whose
//! controls are drawn from it.

use gpui_kit::{Context, FocusHandle, Focusable as _, Window, px};

use super::Page;
use crate::theme::{SpaceStep, space};
use crate::ui_registry::bounds;

/// Which way the page's own keyboard walk moves.
#[derive(Clone, Copy)]
pub(super) enum Step {
    Forward,
    Back,
}

impl Page {
    // Enter on a focused row opens it, so the list is a keyboard away from one automation.
    pub(super) fn open_focused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self
            .focuses
            .iter()
            .find(|focus| focus.row.is_focused(window))
            .map(|focus| focus.id.clone())
        else {
            return;
        };
        let Some(automation) = self.rows.iter().find(|row| row.id == id).cloned() else {
            return;
        };
        self.open_one(automation, false, window, cx);
    }

    pub(super) fn next_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step_field(Step::Forward, window, cx);
    }

    pub(super) fn previous_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step_field(Step::Back, window, cx);
    }

    // Tab and Shift+Tab ring inside the page and wrap through Close, so the window behind it never
    // takes the keyboard. A control outside the ring (a menu's own row, the page's own background)
    // still steps, and a step that leaves the page comes back to Close.
    fn step_field(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        if !self.cycle(step, window, cx) {
            match step {
                Step::Forward => window.focus_next(cx),
                Step::Back => window.focus_prev(cx),
            }
            if !self.focus.contains_focused(window, cx) {
                window.focus(&self.close_focus, cx);
            }
        }
        self.reveal_focused(window, cx);
    }

    // The page's controls in the order the keyboard walks them: Close first, then the header's own
    // action and the list's row, switch and menu per automation, or the one automation's fields.
    fn ring(&self, cx: &gpui_kit::App) -> Vec<FocusHandle> {
        let mut ring = vec![self.close_focus.clone()];
        if let Some(open) = &self.open {
            ring.extend(open.tab_order(&self.programs, &self.runs_opens, cx));
        } else {
            ring.push(self.new_focus.clone());
            if self.rows.is_empty() {
                ring.push(self.empty_focus.clone());
            }
            ring.extend(
                self.focuses
                    .iter()
                    .flat_map(|row| [row.row.clone(), row.switch.clone(), row.menu.clone()]),
            );
        }
        ring
    }

    // One walk inside that ring, so Tab never leaves the page before Save and the keyboard alone can
    // finish a sentence.
    fn cycle(&self, step: Step, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let ring = self.ring(cx);
        if ring.len() < 2 {
            return false;
        }
        let Some(current) = window.focused(cx) else {
            return false;
        };
        let at = ring
            .iter()
            .position(|handle| *handle == current)
            .or_else(|| {
                ring.iter()
                    .position(|handle| handle.contains(&current, window))
            });
        let Some(at) = at else {
            return false;
        };
        let next = match step {
            Step::Forward => (at + 1) % ring.len(),
            Step::Back => (at + ring.len() - 1) % ring.len(),
        };
        window.focus(&ring[next], cx);
        cx.notify();
        true
    }

    // The page scrolls the control the keyboard just reached into view.
    pub(super) fn reveal_focused(&self, window: &Window, cx: &gpui_kit::App) {
        let Some(id) = self.focused_id(window, cx) else {
            return;
        };
        let Some(field) = bounds(window, &id) else {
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
    pub(super) fn focused_id(&self, window: &Window, cx: &gpui_kit::App) -> Option<String> {
        let focus = window.focused(cx)?;
        if self.close_focus.contains(&focus, window) {
            return Some("automations-close".to_owned());
        }
        if let Some(row) = self.focuses.iter().find(|row| {
            [&row.row, &row.switch, &row.menu]
                .into_iter()
                .any(|handle| *handle == focus)
        }) {
            let at = if row.row == focus {
                "automation"
            } else if row.switch == focus {
                "automation-pause"
            } else if row.menu == focus {
                "automation-menu"
            } else {
                return None;
            };
            return Some(format!("{at}-{}", row.id));
        }
        let open = self.open.as_ref()?;
        let fields = [
            ("automation-back", open.edit.back_focus()),
            ("automation-name", open.edit.name_focus(cx)),
            ("automation-when-kind", open.edit.kind_focus()),
            ("automation-when", open.edit.value_focus(cx)),
            ("automation-program", open.edit.program_line_focus(cx)),
            ("automation-program-pick", open.edit.program_pick_focus()),
            ("automation-folder", open.edit.folder_focus()),
            ("automation-link", open.edit.link_focus()),
            (
                "automation-text",
                open.edit.text().read(cx).focus_handle(cx),
            ),
            ("automation-options", open.edit.options_focus(cx)),
            ("automation-save", open.edit.save_focus()),
            ("automation-cancel", open.edit.cancel_focus()),
            ("automation-all-runs", open.edit.runs_focus()),
        ];
        if let Some(id) = self
            .runs_opens
            .iter()
            .position(|handle| *handle == focus || handle.contains(&focus, window))
            && let Some(automation) = &open.automation
            && let Some(run) = automation.runs.iter().rev().take(10).nth(id)
        {
            return Some(format!("automation-open-{}", run.thread_id));
        }
        fields
            .into_iter()
            .find(|(_, handle)| *handle == focus || handle.contains(&focus, window))
            .map(|(id, _)| id.to_owned())
    }
}
