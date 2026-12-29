//! The plugin host: discovery, activation, contributions, and the panels and pages plugins add.

mod authoring;
pub mod http;
mod install;
mod runtime;
mod schedule;

pub(crate) use authoring::{command, contributions, development, discover, icon, manifest, share};
pub(crate) use install::source;
pub use install::source::shown;
pub use runtime::keys;
pub(crate) use runtime::log;
pub(crate) use runtime::log::{Level, log};
pub use runtime::strip::{PluginStrip, StatusItem, StatusTone};
pub(crate) use runtime::{
    area, ask, browser, clipboard, commands, database, downloads, fetch, fs, host, jobs,
    local_storage, module, ops, page, process, programs, secret, sidecar, strip, threads, ui_host,
    watchdog,
};

#[cfg(any(test, feature = "test"))]
mod test_support;
#[cfg(test)]
mod tests;
#[cfg(any(test, feature = "test"))]
pub use test_support::git_daemon_url;

use kg_core::ThemeFile;
use kg_domain::{OpError, PluginId};
use serde_json::Value;
use std::sync::Arc;

pub use contributions::{Contributions, Follows, PanelContribution, Placement, StatusContribution};
pub(crate) use discover::{Discovered, discover};
#[cfg(test)]
pub(crate) use host::PluginHostGlobal;
pub use host::{
    HostCx, MountError, PluginHost, PluginHostHandle, contributions, init, init_safe_mode,
};
pub use manifest::{AgentChoice, Setting, ViewGrant, ViewScheme};
pub use page::{MESSAGE_CAP, PageFileError, SCHEME, parse_message, read_plugin_file};
pub use runtime::changes::{subscribe_changes, subscribe_strip_changes};
pub use ui_host::{
    HostContext, HostTheme, HostUi, HostUiEvent, HostWindow, ReviewComment, ToastAction, UiCx,
    WorkbenchColors, WorkbenchTheme, set_host_theme,
};
pub use watchdog::PluginStatus;

type Result<T> = std::result::Result<T, OpError>;
type DropPages = Arc<dyn Fn(&PluginId) + Send + Sync>;

fn event_data(kind: &kg_domain::EventKind) -> Value {
    serde_json::to_value(kind)
        .ok()
        .and_then(|value| value.get("data").cloned())
        .unwrap_or(Value::Null)
}

const INSTRUCT_CAP: usize = 4096;
const INSTRUCT_TOTAL: usize = 16 * 1024;
// What every reader but the plugin sees for a secret setting that holds a value.
const SET: &str = "set";

pub use command::{CommandKind, CommandWhen};
pub use commands::{CommandContribution, KeySource};
#[cfg(any(test, feature = "test"))]
pub use manifest::fixture_approved;

/// A theme an enabled plugin ships.
#[derive(Clone, Copy, Debug)]
pub struct PluginTheme<'a> {
    /// `<plugin id>/<theme id>`
    pub id: &'a str,
    /// The plugin's name
    pub plugin: &'a str,
    pub file: &'a ThemeFile,
}

/// The kagan version this build is. A plugin's `kagan` requirement is checked against it.
pub const KAGAN_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Whether `running` is at least `minimum`. `None` when either is not a semantic version.
#[must_use]
pub fn kagan_at_least(minimum: &str, running: &str) -> Option<bool> {
    let minimum = kg_core::semver::Version::parse(minimum).ok()?;
    let running = kg_core::semver::Version::parse(running).ok()?;
    Some(running >= minimum)
}

#[cfg(test)]
mod kagan_version_tests {
    use super::kagan_at_least;

    #[test]
    fn a_build_meets_a_minimum_it_reaches_and_not_one_above_it() {
        assert_eq!(kagan_at_least("0.1.3", "0.1.3"), Some(true));
        assert_eq!(kagan_at_least("0.1.3", "0.9.0"), Some(true));
        assert_eq!(kagan_at_least("0.1.3", "0.1.0"), Some(false));
        assert_eq!(kagan_at_least("0.1.3", "not a version"), None);
    }
}
