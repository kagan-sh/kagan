use gpui::{Context, FocusHandle, Focusable as _, Window};

use crate::kagan::automations::state::Page;
use crate::kagan::focus_ring;
use crate::theme::SpaceStep;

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
        self.step_field(false, window, cx);
    }

    pub(super) fn previous_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step_field(true, window, cx);
    }

    // Tab and Shift+Tab ring inside the page and wrap through Close, so the window behind it never
    // takes the keyboard. A control outside the ring (a menu's own row, the page's own background)
    // still steps, and a step that leaves the page comes back to Close.
    fn step_field(&mut self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ring = self.ring(cx);
        if focus_ring::step_if_in_ring(&ring, backwards, window, cx).is_some() {
            cx.notify();
        } else {
            if backwards {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            if !self.focus.contains_focused(window, cx) {
                window.focus(&self.close_focus, cx);
            }
        }
        self.reveal_focused(window, cx);
    }

    // The page's controls in the order the keyboard walks them: Close first, then the header's own
    // action and the list's row, switch and menu per automation, or the one automation's fields.
    fn ring(&self, cx: &gpui::App) -> Vec<FocusHandle> {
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

    // The page scrolls the control the keyboard just reached into view.
    pub(super) fn reveal_focused(&self, window: &Window, cx: &gpui::App) {
        let Some(id) = self.focused_id(window, cx) else {
            return;
        };
        focus_ring::reveal_id(&self.scroll, &id, &self.frame, SpaceStep::Xl, cx);
    }

    // The id the page draws the focused control under, so Tab can scroll it into view.
    pub(super) fn focused_id(&self, window: &Window, cx: &gpui::App) -> Option<String> {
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
        let mut fields: Vec<(String, FocusHandle)> = vec![
            ("automation-back", open.edit.back_focus.clone()),
            ("automation-project", open.edit.project_focus.clone()),
            ("automation-name", open.edit.name.read(cx).focus_handle(cx)),
            ("automation-when-kind", open.edit.kind_focus.clone()),
            ("automation-when", open.edit.value.read(cx).focus_handle(cx)),
            ("automation-hour", open.edit.hour_focus.clone()),
            ("automation-minute", open.edit.minute_focus.clone()),
            ("automation-minutes", open.edit.minutes_focus.clone()),
            (
                "automation-program",
                open.edit.program.read(cx).focus_handle(cx),
            ),
            ("automation-program", open.edit.program_focus.clone()),
            (
                "automation-program-pick",
                open.edit.program_pick_focus.clone(),
            ),
            ("automation-folder", open.edit.folder_focus.clone()),
            ("automation-link", open.edit.link_focus.clone()),
            ("automation-text", open.edit.text.read(cx).focus_handle(cx)),
            (
                "automation-options",
                open.edit.options.read(cx).focus_handle(cx),
            ),
            ("automation-save", open.edit.save_focus.clone()),
            ("automation-cancel", open.edit.cancel_focus.clone()),
            ("automation-all-runs", open.edit.runs_focus.clone()),
        ]
        .into_iter()
        .map(|(id, handle)| (id.to_owned(), handle))
        .collect();
        if let Some(automation) = &open.automation {
            fields.push((
                format!("automation-pause-{}", automation.id),
                open.edit.switch_focus.clone(),
            ));
            fields.push((
                format!("automation-menu-{}", automation.id),
                open.edit.menu_focus.clone(),
            ));
        }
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
            .map(|(id, _)| id)
    }
}
