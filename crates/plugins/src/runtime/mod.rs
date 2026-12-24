pub(crate) mod area;
pub(crate) mod ask;
pub(crate) mod atomic;
pub(crate) mod browser;
pub(crate) mod chat;
pub(crate) mod clipboard;
pub(crate) mod commands;
pub(crate) mod database;
pub(crate) mod downloads;
pub(crate) mod error_kind;
pub(crate) mod fetch;
pub(crate) mod files;
pub(crate) mod fs;
pub(crate) mod host;
pub(crate) mod jobs;
#[cfg(not(any(test, feature = "test")))]
pub(crate) mod keychain;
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

use gpui::{App, AsyncApp, Global};
use kg_core::WorkspaceHandle;

pub(crate) struct PluginWorkspace(pub(crate) WorkspaceHandle);
impl Global for PluginWorkspace {}

pub(crate) fn workspace(cx: &App) -> Option<WorkspaceHandle> {
    cx.try_global::<PluginWorkspace>()
        .map(|binding| binding.0.clone())
}

pub(crate) fn dispatch_workspace(
    cx: &mut AsyncApp,
    op: kg_domain::Op,
) -> kg_core::RuntimeTask<crate::Result<kg_domain::OpResult>> {
    cx.update(|cx| match workspace(cx) {
        Some(workspace) => workspace.dispatch(op),
        None => kg_core::RuntimeTask::ready(Err(kg_domain::OpError::Failed(
            "the plugin host is unavailable".into(),
        ))),
    })
}

pub(crate) fn app_runtime(cx: &App) -> kg_core::Runtime {
    workspace(cx)
        .and_then(|workspace| {
            workspace
                .read(|workspace, _| workspace.runtime().clone())
                .ok()
        })
        .unwrap_or_else(|| {
            static FALLBACK: std::sync::OnceLock<tokio::runtime::Runtime> =
                std::sync::OnceLock::new();
            let runtime = FALLBACK.get_or_init(|| {
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(1)
                    .enable_time()
                    .thread_name("kg-plugins")
                    .build()
                    .unwrap_or_else(|error| {
                        kg_core::log::error(format_args!("plugin runtime: {error}"));
                        std::process::abort()
                    })
            });
            kg_core::Runtime::tokio(runtime.handle().clone())
        })
}

pub(crate) fn async_runtime(cx: &mut AsyncApp) -> kg_core::Runtime {
    cx.update(|cx| app_runtime(cx))
}

pub(crate) fn blocking<T, F>(cx: &mut AsyncApp, work: F) -> kg_core::RuntimeTask<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    async_runtime(cx).spawn_blocking(work)
}
