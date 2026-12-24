pub(crate) mod area;
pub(crate) mod ask;
pub(crate) mod atomic;
pub(crate) mod browser;
pub(crate) mod changes;
pub(crate) mod chat;
pub(crate) mod clipboard;
pub(crate) mod commands;
pub(crate) mod context;
pub(crate) mod database;
pub(crate) mod dispatch;
pub(crate) mod downloads;
pub(crate) mod error_kind;
pub(crate) mod fetch;
pub(crate) mod files;
pub(crate) mod fs;
pub(crate) mod host;
pub(crate) mod jobs;
#[cfg(not(any(test, feature = "test")))]
pub(crate) mod keychain;
pub(crate) mod tasks;
#[cfg(all(target_os = "macos", any(test, feature = "test")))]
use apple_native_keyring_store as _;
#[cfg(all(windows, any(test, feature = "test")))]
use windows_native_keyring_store as _;
#[cfg(all(unix, not(target_os = "macos"), any(test, feature = "test")))]
use zbus_secret_service_keyring_store as _;
pub mod keys;
pub(crate) mod local_storage;
pub(crate) mod log;
pub(crate) mod module;
pub(crate) mod modules;
pub(crate) mod net;
pub(crate) mod ops;
pub(crate) mod page;
pub(crate) mod preview;
pub(crate) mod process;
pub(crate) mod programs;
pub(crate) mod secret;
pub(crate) mod sidecar;
pub(crate) mod strip;
pub(crate) mod threads;
pub(crate) mod ui_host;
pub(crate) mod watch;
pub(crate) mod watchdog;
pub(crate) mod web_store;

use kg_core::RuntimeTask;
use kg_domain::OpResult;

pub(crate) use host::PluginHostHandle;

pub(crate) fn dispatch_workspace(
    cx: &PluginHostHandle,
    op: kg_domain::Op,
) -> RuntimeTask<crate::Result<OpResult>> {
    cx.workspace().dispatch(op)
}

pub(crate) fn blocking<T, F>(cx: &PluginHostHandle, work: F) -> RuntimeTask<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    cx.runtime().spawn_blocking(work)
}
