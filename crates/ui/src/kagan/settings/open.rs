use gpui_kit::{Context, Window};

use super::nav::Category;
use gpui_kit::Focusable as _;

use super::{CloseSettings, pages, plugins};
use crate::kagan::{Kagan, OpenSettings as OpenSettingsAction};
use crate::theme::ThemeState;

// Tab and Shift+Tab stay on the page, from any control in Settings.
pub(in crate::kagan) fn next_control(
    this: &mut Kagan,
    _: &super::NextControl,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    this.step_settings(true, window, cx);
}

pub(in crate::kagan) fn previous_control(
    this: &mut Kagan,
    _: &super::PreviousControl,
    window: &mut Window,
    cx: &mut Context<Kagan>,
) {
    this.step_settings(false, window, cx);
}

impl Kagan {
    pub(in crate::kagan) fn toggle_settings(
        &mut self,
        _: &OpenSettingsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.in_settings() {
            self.leave_settings(window, cx);
        } else {
            self.open_settings(window, cx);
        }
    }

    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.in_settings() {
            self.screen.remember_center(window, cx);
            self.return_row = self
                .sidebar
                .read(cx)
                .row_for_focus(window.focused(cx).as_ref());
            // Settings and the page it covers are one enum; Close puts that page back (decision
            // 59). A review is left closed, as opening Settings closes it.
            self.settings.covered = self
                .screen
                .lay_aside()
                .filter(|center| !matches!(center, crate::kagan::screen::Center::Review(_)));
        }
        self.open_center(crate::kagan::screen::Center::Settings, window, cx);
        self.dismiss_thread_menus(cx);
        // A search from the last visit is not carried into this one.
        self.settings.marked = None;
        self.forget_searches(window, cx);
        // The section list takes the keyboard, so the Keyboard page is two keys away, not a pointer.
        window.focus(&self.settings.list, cx);
        self.sync_panels_keeping_widths(window, cx);
        plugins::sync(&mut self.settings.drafts, window, cx);
        let rules = self.settings.rules.clone();
        rules.update(cx, |editor, cx| editor.refresh(window, cx));
        // A hand edit of the variables file is only seen by a reload, so Settings reads it on open.
        let variables = self.settings.variables.clone();
        variables.update(cx, crate::kagan::variables::Variables::reload);
        for (id, _) in pages::plugin_entries(cx) {
            self.mount_settings_view(&id, window, cx);
        }
    }

    pub(in crate::kagan) fn manage_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(window, cx);
        self.select_section(Category::Installed, window, cx);
    }

    // Tab or Shift+Tab inside Settings wraps within the page instead of reaching the window behind it.
    pub(in crate::kagan) fn step_settings(
        &mut self,
        next: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = self.settings.page.clone();
        for _ in 0..64 {
            if next {
                window.focus_next(cx);
            } else {
                window.focus_prev(cx);
            }
            if page.contains_focused(window, cx) {
                // The page draws a row's menu from whether its keys have the keyboard, so the
                // frame after a Tab must draw them again.
                cx.notify();
                self.reveal_focus(window, cx);
                return;
            }
        }
        window.focus(&self.settings.list, cx);
    }

    pub(in crate::kagan) fn close_settings(
        &mut self,
        _: &CloseSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_settings(window, cx);
    }

    /// Escape clears the search first, wherever the keyboard is, and closes on the second press.
    pub(in crate::kagan) fn escape_settings(
        &mut self,
        _: &super::EscapeSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.query.read(cx).value().is_empty() {
            let focus = self.settings.query.read(cx).focus_handle(cx);
            self.settings
                .query
                .update(cx, |query, cx| query.set_value("", window, cx));
            // The result the keyboard was on is gone with the query, so the box takes it back.
            window.focus(&focus, cx);
            cx.notify();
            return;
        }
        self.leave_settings(window, cx);
    }

    pub(in crate::kagan) fn leave_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.in_settings() {
            return;
        }
        ThemeState::global(cx).update(cx, ThemeState::end_preview);
        self.stop_recording();
        // Close returns to the page Settings was opened from, not to the work it covered
        // underneath (decision 59).
        if let Some(center) = self.settings.covered.take() {
            self.open_center(center, window, cx);
        } else {
            let work = self.screen.shown().clone();
            self.open_center(crate::kagan::screen::Center::Work(work), window, cx);
        }
        self.announce_questions(window, cx);
        match self.return_row.take() {
            Some(row) => self.focus_row_on_paint = Some(row),
            None => self.return_focus(crate::kagan::screen::FocusReturn::Center, window, cx),
        }
        cx.notify();
    }
}
