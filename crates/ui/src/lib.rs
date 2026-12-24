//! The Kagan window: theme, terminal, review, settings, and plugin surfaces.

mod about;
mod brand;
mod design;
mod failed;
mod hooks;
mod host_client;
mod kagan;
pub(crate) mod keys;
mod plugins;
mod presentation;
mod synthetic;
mod terminal;
#[cfg(test)]
mod tests;
mod theme;
mod ui_dispatch;
mod ui_driver;
mod ui_observe;
mod ui_registry;
pub(crate) mod updater;
mod web;
mod web_page;

use gpui::{App, Task};

pub use brand::{Assets, prepare_window};
pub use host_client::{HostClient, RemoteHostClient, RemoteTarget};
pub use presentation::{Presentation, set_presentation};
pub(crate) use updater::Updater;

/// Sets up the Workbench theme. Call once after [`HostClient::install_in_process`] and
/// `kg_kit::init`, before the first [`open_window`]; on Linux popups stay inside the window.
#[doc = "# Panics\n\nPanics when the workspace is not open."]
pub fn init(cx: &mut App) {
    #[cfg(target_os = "linux")]
    kg_kit::base::set_popups_beyond_window(false, cx);
    theme::load_fonts(cx);
    if let Some(core) = HostClient::global(cx).updater() {
        Updater::install(cx, core);
    }
    let themes = match HostClient::global(cx).data_dir(cx) {
        Some(data) => data.join("themes"),
        None => panic!("the workspace is open"),
    };
    theme::init_in(themes, cx);
    // A popover binds space to confirm, which would swallow it while typing in a list's search.
    cx.bind_keys([gpui::KeyBinding::new(
        "space",
        gpui::NoAction,
        Some("List > Input"),
    )]);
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
    ui_driver::install(cx);
    hooks::install(cx);
}

/// Installs plugin command bindings. Call once `kg_plugins::init` has made the host global, so
/// plugin commands work before the first window opens.
pub fn plugins_ready(cx: &mut App) {
    if let Some(ui) = kg_plugins::HostUi::global(cx) {
        let theme = web::workbench_theme(cx);
        ui.update(cx, |ui, cx| ui.set_theme(theme, cx));
    }
    plugins::init(cx);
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
