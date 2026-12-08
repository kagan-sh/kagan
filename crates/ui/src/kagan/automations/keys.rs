//! The page's keyboard: which control Tab reaches next, where the focus is, and the rows whose
//! controls are drawn from it.

use gpui_kit::{Context, Focusable as _, Window, px};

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
        // Tab from the page's Close enters the list it heads, so the rows are a keyboard away.
        if self.open.is_none() && self.close_focus.is_focused(window) {
            let first = self.rows.first().map(|row| row.id.clone());
            if let Some(focus) = first
                .as_ref()
                .and_then(|id| self.row_focus(id))
                .map(|focus| focus.row.clone())
            {
                window.focus(&focus, cx);
                // The row now draws its switch and menu, so the next Tab can reach them.
                cx.notify();
                return;
            }
        }
        if !self.cycle(Step::Forward, window, cx) {
            window.focus_next(cx);
        }
        self.reveal_focused(window, cx);
    }

    pub(super) fn previous_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.cycle(Step::Back, window, cx) {
            window.focus_prev(cx);
        }
        self.reveal_focused(window, cx);
    }

    // One automation's controls ring inside the page, so Tab never leaves it before Save and the
    // keyboard alone can finish a sentence. The list keeps the window's own walk.
    pub(super) fn cycle(&self, step: Step, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.open_state() else {
            return false;
        };
        let order = open.tab_order(&self.programs, cx);
        let Some(current) = window.focused(cx) else {
            return false;
        };
        let Some(at) = order
            .iter()
            .position(|handle| *handle == current || handle.contains(&current, window))
        else {
            return false;
        };
        let next = match step {
            Step::Forward => (at + 1) % order.len(),
            Step::Back => (at + order.len() - 1) % order.len(),
        };
        window.focus(&order[next], cx);
        cx.notify();
        true
    }

    // The page scrolls the control the keyboard just reached into view.
    pub(super) fn reveal_focused(&self, window: &Window, cx: &gpui_kit::App) {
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
    pub(super) fn focused_id(&self, window: &Window, cx: &gpui_kit::App) -> Option<&'static str> {
        let focus = window.focused(cx)?;
        if self.close_focus.contains(&focus, window) {
            return Some("automations-close");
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
        fields
            .into_iter()
            .find(|(_, handle)| *handle == focus || handle.contains(&focus, window))
            .map(|(id, _)| id)
    }
}
