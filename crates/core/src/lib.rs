//! The workspace: projects, threads, environments, and the `Op` dispatch that drives them.

#![forbid(unsafe_code)]

mod attention;
mod automation;
mod blocking;
mod bus;
mod check;
mod common;
pub mod cron;
mod diff;
mod dispatch;
mod end;
mod environment;
mod host;
pub mod http;
mod instructions;
pub mod keymap;
pub mod keys;
mod lifecycle;
mod plugin_folder;
mod preview;
mod private_data_folder;
mod project;
mod runtime;
mod saved_prompt;
pub mod semver;
mod settings;
mod skill;
pub mod svg;
#[cfg(any(test, feature = "test"))]
#[path = "tests/test_support.rs"]
pub mod test_support;
#[cfg(test)]
mod tests;
mod theme;
mod thread;
mod workspace;

pub use attention::{Attention, attention};
pub use bus::{
    CoreEvent, CoreEventBus, CoreEventItem, CoreEventSubscription, WorkspaceEvent,
    WorkspaceSnapshot,
};
pub use check::{CheckError, check};
pub use cron::{Cron, CronError};
pub use dispatch::asks_person;
pub use dispatch::ui::UiJob;
pub use keymap::{
    CommandGroup, FIXED_KEYS, FixedKey, KeymapAction, SHORTCUTS, Shortcut, ShortcutGroup,
    ShortcutScope, ShortcutWhen, conflict, default_chord, expand_secondary, overlaps,
};
pub use keys::{
    InvalidKeystrokeError, Keystroke, Modifiers, PROGRAM_KEY, for_window, function_key, host_os,
    is_known_key, os, parse_chord, parse_key,
};
pub use kg_domain::prefs::PreferenceChanged;
pub use kg_process::{capture, lock, log};
pub use plugin_folder::{plugin_data_dir, plugin_dir, plugin_log_file, plugins_dir};
pub use preview::{grouped, human_size, preview_note, preview_supports};
pub use private_data_folder::private_data_folder;
pub use runtime::{OrderedRuntime, Runtime, RuntimeTask, RuntimeTimer, tokio_runtime};
#[cfg(any(test, feature = "test"))]
pub use runtime::{TestExecutor, TestHandle, TestOutcome};
#[cfg(any(test, feature = "test"))]
pub use settings::preference_help_keys;
pub use settings::validate_preference;
#[cfg(any(test, feature = "test"))]
pub use skill::bundled_skills;
pub use skill::{hash_tree, parse_skill};
pub use theme::{
    Color, Highlight, Look, MAX_THEME_BYTES, Palette, Space, TerminalColors, ThemeFile,
    ThemeFileError,
};
pub use workspace::entity::{Environment, Project, Thread};
pub use workspace::waiting::{Approval, Requester};

pub use common::TYPING_QUIET;
pub use workspace::{ConfirmRole, Permit, PluginDispatch, PluginRequest, UiDispatch, Workspace};

pub use lifecycle::open_workspace;
#[cfg(any(test, feature = "test"))]
pub use workspace::test_support::{
    TestWorkspace, WeakTestWorkspace, open_test as open_test_workspace,
    register as register_test_workspace, reset as reset_test_workspace, set_event_pump,
};
pub use workspace::{EventSubscription, WorkspaceCx, WorkspaceHandle};
