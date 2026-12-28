#[cfg(unix)]
use crate::kagan::right::tab;
use gpui::{App, Entity, Window};
use kg_domain::ProjectId;

use crate::kagan::Kagan;
#[cfg(unix)]
use crate::kagan::right;
use crate::kagan::screen::state::Shown;
use crate::terminal::TerminalView;

pub(crate) fn start_project(kagan: &Kagan) -> Option<ProjectId> {
    match kagan.screen.shown() {
        Shown::Start(project) => Some(project.clone()),
        Shown::Nothing | Shown::Thread(_) | Shown::Chat(_) => None,
    }
}

pub(crate) fn project_picker_selected(kagan: &Kagan) -> Option<ProjectId> {
    match kagan.start.project_picker.as_ref() {
        Some(picker) => picker.selected(),
        None => None,
    }
}

pub(crate) fn move_card_selected(kagan: &Kagan) -> Option<ProjectId> {
    kagan.move_card_selected()
}

pub(crate) fn in_settings(kagan: &Kagan) -> bool {
    kagan.in_settings()
}

pub(crate) fn settings_focused(kagan: &Kagan, window: &Window, cx: &App) -> bool {
    kagan.in_settings() && kagan.settings.page.contains_focused(window, cx)
}

pub(crate) fn settings_section(kagan: &Kagan) -> String {
    kagan.settings.section_key()
}

pub(crate) fn center_focus_is(kagan: &Kagan, focus: &gpui::FocusHandle) -> bool {
    kagan
        .screen
        .center_focus
        .as_ref()
        .is_some_and(|weak| weak == focus)
}

pub(crate) fn terminal_focused(kagan: &Kagan, window: &Window, cx: &App) -> bool {
    match kagan.screen.shown() {
        Shown::Thread(view) => view.read(cx).focused(window),
        Shown::Chat(_) | Shown::Nothing | Shown::Start(_) => false,
    }
}

pub(crate) fn terminal_fitted(kagan: &Kagan, cx: &App) -> Option<(u16, u16)> {
    match kagan.screen.shown() {
        Shown::Thread(view) => view.read(cx).fitted(),
        Shown::Chat(_) | Shown::Nothing | Shown::Start(_) => None,
    }
}

pub(crate) fn terminal_view(kagan: &Kagan) -> Option<Entity<TerminalView>> {
    match kagan.screen.shown() {
        Shown::Thread(view) => Some(view.clone()),
        Shown::Chat(_) | Shown::Nothing | Shown::Start(_) => None,
    }
}

pub(crate) fn terminal_grid(kagan: &Kagan, cx: &App) -> Option<kg_domain::Grid> {
    match kagan.screen.shown() {
        Shown::Thread(view) => Some(view.read(cx).grid().clone()),
        Shown::Chat(_) | Shown::Nothing | Shown::Start(_) => None,
    }
}

#[cfg(unix)]
pub(crate) fn tab_numbers(kagan: &Kagan) -> Vec<u32> {
    kagan.tabs.numbers().collect()
}

/// The extra terminal the right sidebar shows, if it shows one.
#[cfg(unix)]
pub(crate) fn shown_tab(kagan: &Kagan, cx: &App) -> Option<u32> {
    match tab::selected_tab(kagan, cx) {
        Some(right::Tab::Terminal(number)) => Some(number),
        _ => None,
    }
}

/// The right panel's recorded tab, even when it names something no longer drawn.
#[cfg(unix)]
pub(crate) fn right_tab(kagan: &Kagan) -> String {
    format!("{:?}", kagan.right.tab)
}

#[cfg(unix)]
pub(crate) fn tab_grid(kagan: &Kagan, number: u32, cx: &App) -> Option<kg_domain::Grid> {
    Some(kagan.tabs.view(number)?.read(cx).grid().clone())
}

#[cfg(unix)]
pub(crate) fn browser_drawn(kagan: &Kagan, cx: &App) -> bool {
    kagan.browser_drawn(cx)
}

pub(crate) fn browser_address(kagan: &Kagan, cx: &App) -> String {
    kagan.browser.address(cx)
}

#[cfg(unix)]
pub(crate) fn right_holds_focus(kagan: &Kagan, window: &Window, cx: &App) -> bool {
    kagan.right_holds_focus(window, cx)
}

#[cfg(unix)]
pub(crate) fn tab_focused(kagan: &Kagan, number: u32, window: &Window, cx: &App) -> bool {
    kagan
        .tabs
        .view(number)
        .is_some_and(|view| view.read(cx).focused(window))
}
