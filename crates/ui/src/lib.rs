//! The Kagan window: theme, terminal, review, settings, and plugin surfaces.

mod about;
mod brand;
pub(crate) use kg_ui_shared::{design, ui_observe, ui_registry};
mod failed;
mod hooks;
mod host_client;
mod kagan;
pub mod keymap;
pub(crate) mod keys;
#[cfg(feature = "desktop")]
mod plugin_notify;
mod plugins;
mod presentation;
mod remote;
mod run_command;
mod synthetic;
mod terminal;
#[cfg(feature = "test")]
pub mod testing;
#[cfg(test)]
mod tests;
mod theme;
#[cfg(feature = "desktop")]
mod ui_dispatch;
#[cfg(feature = "desktop")]
mod ui_driver;
pub(crate) mod updater;
#[cfg(feature = "desktop")]
mod web;
#[cfg(feature = "desktop")]
mod web_page;

use gpui::{App, Task};

pub use brand::{Assets, prepare_window};
pub use host_client::HostClient;
pub use presentation::{Presentation, set_presentation};
pub use remote::{
    RemoteControl, RemoteDevice, RemoteHostEntry, RemoteStatus, install_remote_control,
};
pub(crate) use updater::Updater;
pub use updater::{UpdateSource, install_updates};

pub fn init(cx: &mut App) {
    #[cfg(target_os = "linux")]
    kg_kit::base::set_popups_beyond_window(false, cx);
    theme::load_fonts(cx);
    Updater::install(cx, None);
    let themes = HostClient::global(cx).themes_dir(cx);
    theme::init_in(themes, cx);
    // A popover binds space to confirm, which would swallow it while typing in a list's search.
    cx.bind_keys([gpui::KeyBinding::new(
        "space",
        gpui::NoAction,
        Some("List > Input"),
    )]);
    crate::design::modal::init(cx);
    kagan::install_keys(cx);
    HostClient::global(cx)
        .subscribe_workspace_app(cx, |event, cx| {
            let task = match event {
                kg_core::WorkspaceEvent::Settings => kagan::show_settings(cx),
                kg_core::WorkspaceEvent::SettingsPlugins => kagan::show_plugin_settings(cx),
                kg_core::WorkspaceEvent::Skills => kagan::show_skills(cx),
                kg_core::WorkspaceEvent::Automations(project) => {
                    kagan::show_automations(project.clone(), cx)
                }
                kg_core::WorkspaceEvent::ProjectSettings(id) => {
                    kagan::show_project_settings(id.clone(), cx)
                }
                kg_core::WorkspaceEvent::NewPlugin => kagan::start_plugin(cx),
                kg_core::WorkspaceEvent::NewSkill => kagan::start_skill(cx),
                _ => return,
            };
            cx.spawn(async move |_| {
                if let Err(error) = task.await {
                    kg_core::log::error(format_args!("{error}"));
                }
            })
            .detach();
        })
        .detach();
    kagan::watch_waiting(cx);
    #[cfg(feature = "desktop")]
    ui_driver::install(cx);
    hooks::install(cx);
}

/// Installs plugin command bindings. Call once `kg_plugins::init` has made the host global, so
/// plugin commands work before the first window opens.
pub fn plugins_ready(cx: &mut App) {
    #[cfg(feature = "desktop")]
    {
        if let Some(ui) = kg_plugins::HostUi::global(cx) {
            let theme = web::workbench_theme(cx);
            ui.update(cx, |ui, cx| ui.set_theme(theme, cx));
        }
        plugins::init(cx);
    }
    #[cfg(not(feature = "desktop"))]
    let _ = cx;
}

/// Shows the Kagan window. An open window comes forward and the app comes to the front; a new
/// window opens only when none is open.
///
/// # Errors
///
/// When the platform cannot open a window.
pub fn open_window(cx: &mut App) -> Task<gpui::Result<()>> {
    kagan::show(cx)
}

/// Shows why kagan could not start in a small window. Quit, or closing it, ends the app.
///
/// # Errors
///
/// When the platform cannot open a window.
pub fn show_start_failure(message: String, cx: &mut App) -> Task<gpui::Result<()>> {
    kg_kit::init(cx);
    #[cfg(target_os = "linux")]
    kg_kit::base::set_popups_beyond_window(false, cx);
    failed::show(message.into(), cx)
}
