use gpui_kit::{Context, Focusable as _, Window};
use kg_domain::SurfacePlacement;

use super::{Declared, panels, row_id};
use crate::kagan::Kagan;
use crate::kagan::Shown;
use crate::kagan::screen::Center;

impl Kagan {
    pub(in crate::kagan) fn closed_right_panels(&self) -> impl Iterator<Item = &Declared> {
        self.right
            .panels
            .iter()
            .filter(|item| !self.right.slots.iter().any(|slot| slot.is(item)))
    }

    pub(in crate::kagan) fn show_right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.screen.review().is_none() && self.room_panes(self.layout.left_open, true).right {
            self.force_sidebar(false, true, window, cx);
        } else {
            self.open_overlay(
                crate::kagan::screen::Side::Right,
                crate::kagan::screen::Activation::Focus,
                window,
                cx,
            );
        }
    }

    // The pane that held the keyboard is gone, so the keyboard goes to the page it now shows: the
    // strip's own door when the window is empty, a page's Close on a page, else the work.
    pub(in crate::kagan) fn focus_after_list_hidden(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.screen.current() {
            Center::Work(Shown::Nothing) => {
                let focus = self.sidebar.read(cx).show_list_focus();
                window.focus(&focus, cx);
            }
            Center::Review(_) => self.focus_review(window, cx),
            Center::Page(_) => window.focus(&self.surface_close_focus, cx),
            Center::Archived(_) => {
                let focus = self.archived.read(cx).close_focus();
                window.focus(&focus, cx);
            }
            Center::Skills(_) => {
                let focus = super::super::tab_stop(window, cx, "skills-close-focus");
                window.focus(&focus, cx);
            }
            Center::Project(page) => {
                let focus = page.read(cx).close_focus();
                window.focus(&focus, cx);
            }
            Center::Automations(page) => {
                let focus = page.read(cx).close_focus();
                window.focus(&focus, cx);
            }
            Center::Design(page) => {
                let focus = page.read(cx).focus();
                window.focus(&focus, cx);
            }
            Center::Work(_) => self.focus_work(window, cx),
            Center::Settings => window.focus(&self.focus, cx),
        }
    }

    pub(crate) fn focus_work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = super::super::ask_form::global(cx).read(cx).card.clone()
            && self.terminal_thread(cx).is_some()
        {
            window.focus(&card, cx);
            return;
        }
        match self.screen.shown() {
            Shown::Thread(view) => window.focus(&view.focus_handle(cx), cx),
            Shown::Chat(view) => window.focus(&view.read(cx).focus_handle(cx), cx),
            Shown::Start(_) => {
                // The plugin ask hides the Title field, so its own field is the center's control.
                if let Some(focus) = self.start.ask_focus() {
                    window.focus(focus, cx);
                } else if let Some(title) = self.start.title.clone() {
                    window.focus(&title.read(cx).focus_handle(cx), cx);
                } else {
                    self.focus_threads_icon(window, cx);
                }
            }
            // With no thread and no form, the Threads icon is the named control that is always
            // drawn, so the keyboard never lands on the unnamed window root.
            Shown::Nothing => self.focus_threads_icon(window, cx),
        }
    }

    // The list is the one named control the left side always draws, so the keyboard never lands
    // on the unnamed window root.
    pub(in crate::kagan) fn focus_threads_icon(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_row_on_paint = None;
        if self.panes.left {
            let focus = self.sidebar.read(cx).focus().clone();
            window.focus(&focus, cx);
        } else {
            window.focus(&self.center_focus, cx);
        }
    }

    pub(super) fn restore_surface_focus(
        &mut self,
        tool_held: bool,
        page_held: bool,
        close_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if page_held && self.screen.page().is_some() {
            window.focus(&self.surface_close_focus, cx);
            return;
        }
        if page_held || (close_held && self.screen.page().is_none()) {
            self.focus_work(window, cx);
            return;
        }
        if tool_held {
            self.focus_tool_or_work(window, cx);
        }
    }

    pub(super) fn focus_tool_or_work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A narrow overlay is drawn over the center, so its keys (Escape first) must reach it.
        if self.screen.drawn(crate::kagan::screen::Side::Left)
            && !self.panes.left
            && !self.in_settings()
        {
            window.focus(&self.left_overlay_focus, cx);
            return;
        }
        let closed = self
            .sidebar
            .update(cx, |sidebar, _| sidebar.take_return_tool());
        let sidebar = self.sidebar.read(cx);
        let row = self
            .slots
            .tool
            .as_ref()
            .map(|slot| row_id(&slot.plugin, &slot.contribution))
            .filter(|id| sidebar.row_focus(id).is_some())
            .or(closed.filter(|id| sidebar.row_focus(id).is_some()))
            .or_else(|| {
                panels(cx).into_iter().find_map(|item| {
                    (item.placement == SurfacePlacement::Left)
                        .then(|| row_id(&item.plugin, &item.id))
                })
            })
            .filter(|id| sidebar.row_focus(id).is_some())
            // The doors are the foot's triggers now, so a closed tool returns to the shelf.
            .or_else(|| Some(crate::kagan::sidebar::PLUGINS_DOOR.to_owned()))
            .filter(|id| sidebar.row_focus(id).is_some());
        let handle = row.and_then(|id| sidebar.row_focus(&id).cloned());
        if self.panes.left
            && !self.in_settings()
            && let Some(handle) = handle
        {
            window.focus(&handle, cx);
        } else if self.in_settings() {
            window.focus(&self.focus, cx);
        } else {
            self.focus_work(window, cx);
        }
    }
}
