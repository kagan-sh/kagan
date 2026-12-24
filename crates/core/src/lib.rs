//! The workspace: projects, threads, environments, and the `Op` dispatch that drives them.

mod automation;
mod blocking;
mod bus;
mod common;
mod diff;
mod dispatch;
mod end;
mod environment;
mod host;
pub mod http;
mod instructions;
mod lifecycle;
mod plugin_folder;
mod preview;
mod private_data_folder;
mod project;
mod runtime;
mod saved_prompt;
mod settings;
mod skill;
#[cfg(test)]
mod tests;
mod thread;
mod update;
mod usage;
mod workspace;

pub use bus::{CoreEvent, CoreEventBus, CoreEventItem, CoreEventSubscription, WorkspaceSnapshot};
pub use dispatch::ui::UiJob;
pub use kg_process::{capture, lock, log};
pub use kg_terminal::{
    Ansi, Cell, Color, Cursor, Grid, LinkScheme, Motion, Mouse, Weight, ZeroWidth, link_scheme,
};
pub use plugin_folder::{plugin_data_dir, plugin_dir, plugin_log_file, plugins_dir, previews_dir};
pub use preview::{grouped, human_size, image_size, preview_image, preview_note, preview_supports};
pub use private_data_folder::private_data_folder;
pub use runtime::{Runtime, RuntimeTask, RuntimeTimer};
pub use settings::keys::{host_os, is_known_key, os, parse_chord, parse_key};
pub use settings::{fixed_owner, keymap_file, keymap_warnings};
pub use skill::hash_tree;
pub use update::{InstallWhen, Target, Updater, WhatsNew, bundle};
pub use workspace::entity::{Environment, Project, Thread};
pub use workspace::waiting::{Approval, Requester};
#[cfg(any(test, feature = "test"))]
pub use workspace::{
    advance_usage_clock, use_agy_path, use_agy_timeout, use_claude_path, use_claude_timeout,
    use_codex_source, use_codex_timeout,
};

pub use workspace::{
    ConfirmRole, NO_ONE_HERE, Permit, PluginDispatch, PluginRequest, UiDispatch, Workspace,
    WorkspaceEvent, seed_preview, seed_preview_interactive,
};

// How long the person must stop typing before held questions show, and before a child's line
// follows their Enter. A design value, not a number from the research.
pub const TYPING_QUIET: std::time::Duration = std::time::Duration::from_millis(1500);

pub use workspace::handle::WorkspaceHandle;
