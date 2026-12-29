#![expect(
    clippy::disallowed_methods,
    reason = "tests create temporary fixture files and run fixture programs"
)]
#![expect(
    clippy::disallowed_types,
    reason = "tests create temporary fixture files and run fixture programs"
)]
mod app;
mod automations;
pub(crate) mod kagan;
mod keymap;
mod plugin;
mod presentation;
mod settings;
mod sidebar;
mod windows;
