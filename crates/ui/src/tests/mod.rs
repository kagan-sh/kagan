#![expect(
    clippy::disallowed_methods,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
)]
#![expect(
    clippy::disallowed_types,
    reason = "temporary W0-B allowlist: UI filesystem and process call sites are cleaned up in W5"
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
