//! The workspace: projects, threads, environments, and the `Op` dispatch that drives them.

mod attention;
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

pub use attention::{Attention, attention};
pub use bus::{
    CoreEvent, CoreEventBus, CoreEventItem, CoreEventSubscription, PreferenceBus, PreferenceItem,
    PreferenceSubscription, WorkspaceEvent, WorkspaceSnapshot,
};
pub use dispatch::asks_person;
pub use dispatch::ui::UiJob;
pub use kg_domain::prefs::PreferenceChanged;
pub use kg_process::{capture, lock, log};
pub use kg_terminal::{
    Ansi, Cell, Color, Cursor, Grid, LinkScheme, Motion, Mouse, Weight, ZeroWidth, link_scheme,
};
pub use plugin_folder::{plugin_data_dir, plugin_dir, plugin_log_file, plugins_dir, previews_dir};
pub use preview::{grouped, human_size, image_size, preview_image, preview_note, preview_supports};
pub use private_data_folder::private_data_folder;
pub use runtime::{OrderedRuntime, Runtime, RuntimeTask, RuntimeTimer, tokio_runtime};
#[cfg(any(test, feature = "test"))]
pub use runtime::{RuntimeExecutor, RuntimeHandle, RuntimeOutcome};
pub use settings::keys::{Keystroke, Modifiers, host_os, is_known_key, os, parse_chord, parse_key};
pub use settings::{fixed_owner, keymap_file, keymap_warnings};
pub use skill::hash_tree;
pub use update::{InstallWhen, Target, Updater, WhatsNew, bundle};
#[cfg(any(test, feature = "test"))]
pub use workspace::compat::{
    advance_usage_clock, use_agy_path, use_agy_timeout, use_claude_path, use_claude_timeout,
    use_codex_source, use_codex_timeout, use_opencode_source,
};
pub use workspace::entity::{Environment, Project, Thread};
pub use workspace::waiting::{Approval, Requester};

pub use common::TYPING_QUIET;
pub use workspace::{
    ConfirmRole, NO_ONE_HERE, Permit, PluginDispatch, PluginRequest, UiDispatch, Workspace,
    seed_preview, seed_preview_interactive,
};

pub use lifecycle::open_workspace;
#[cfg(any(test, feature = "test"))]
pub use workspace::compat::{
    TestWorkspace, WeakTestWorkspace, open_test as open_test_workspace,
    register as register_test_workspace, reset as reset_test_workspace, set_event_pump,
};
pub use workspace::{EventSubscription, WorkspaceCx, WorkspaceHandle};
