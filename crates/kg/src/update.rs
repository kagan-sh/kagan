mod api;
mod check;
mod fetch;
mod install;
mod lifecycle;
mod notes;
mod startup;
mod state;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_core::{RuntimeTask, WorkspaceHandle};
use kg_domain::semver::Version;
use kg_domain::{OpError, UpdateState};

use fetch::Asset;
pub(crate) use install::bundle;

pub(crate) type Result<T> = std::result::Result<T, OpError>;

const KEY: &str = match option_env!("KG_UPDATE_KEY") {
    Some(key) => key,
    None => "RWSUEdbT8kzFInVNdQBN8fW1I4JQT5JiTj3TBCWZOlDbV7Pttvn2cEKu",
};
const DAY: Duration = Duration::from_hours(24);
pub(crate) const TICK: Duration = Duration::from_hours(1);

impl std::fmt::Debug for Updater {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = kg_process::lock(&self.inner);
        f.debug_struct("Updater")
            .field("version", &inner.version)
            .field("state", &inner.state)
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub(crate) struct Updater {
    inner: std::sync::Arc<std::sync::Mutex<UpdaterInner>>,
    changes: async_channel::Receiver<()>,
}

struct UpdaterInner {
    version: Version,
    target: install::Target,
    endpoint: String,
    key: String,
    state: UpdateState,
    asset: Option<Asset>,
    staged: Option<PathBuf>,
    restart: bool,
    checked: Option<Instant>,
    workspace: WorkspaceHandle,
    runtime: kg_core::Runtime,
    notes: Option<notes::CachedNotes>,
    seen: Option<String>,
    changes: async_channel::Sender<()>,
    automatic: Option<RuntimeTask<()>>,
    load: Option<RuntimeTask<()>>,
}

impl Drop for UpdaterInner {
    fn drop(&mut self) {
        self.automatic.take();
        self.load.take();
    }
}

impl UpdaterInner {
    fn touch(&self) {
        let _ = self.changes.try_send(());
    }
}

pub(crate) enum DownloadStart {
    Changed,
    Error(OpError),
    Started(Download),
}

pub(crate) struct Download {
    context: DownloadContext,
    task: RuntimeTask<std::result::Result<(install::Target, PathBuf), String>>,
}

struct DownloadContext {
    version: String,
    notes: String,
    notes_markdown: Option<String>,
    at_quit: bool,
}

pub(crate) struct DownloadDone {
    context: DownloadContext,
    staged: std::result::Result<(install::Target, PathBuf), String>,
}

impl Download {
    pub(crate) async fn finish(self) -> DownloadDone {
        DownloadDone {
            context: self.context,
            staged: self.task.await,
        }
    }
}

impl DownloadDone {
    pub(crate) fn apply(self, updater: &Updater) -> Result<()> {
        let mut inner = kg_process::lock(&updater.inner);
        let result = match self.staged {
            Ok((target, path)) => {
                inner.target = target;
                inner.staged = Some(path);
                inner.state = UpdateState::Ready {
                    version: self.context.version,
                    notes: self.context.notes,
                    notes_markdown: self.context.notes_markdown,
                    at_quit: self.context.at_quit,
                };
                Ok(())
            }
            Err(reason) => {
                inner.state = UpdateState::Available {
                    version: self.context.version,
                    notes: self.context.notes,
                    notes_markdown: self.context.notes_markdown,
                };
                Err(OpError::Failed(reason))
            }
        };
        inner.touch();
        result
    }
}

pub(crate) enum CheckOutcome {
    Available {
        version: Version,
        asset: Asset,
        notes_markdown: Option<String>,
        cached: Option<notes::CachedNotes>,
    },
    Current,
    Failed(String),
}

pub(crate) async fn saved(
    workspace: &WorkspaceHandle,
) -> (Option<notes::CachedNotes>, Option<String>) {
    notes::saved(workspace).await
}

pub(crate) async fn automatic_on(workspace: &WorkspaceHandle) -> bool {
    workspace
        .host_setting(kg_domain::prefs::UPDATE_CHECK)
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

fn current() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or_else(|_| Version::new(0, 0, 0))
}

fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

fn notes(version: &Version) -> String {
    format!("https://github.com/kagan-sh/kagan/releases/tag/v{version}")
}

pub(crate) fn newer(current: &Version, offered: &str) -> Option<Version> {
    let offered = Version::parse(offered.trim_start_matches('v')).ok()?;
    (!offered.is_prerelease() && offered > *current).then_some(offered)
}

pub(crate) async fn off_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (send, receive) = async_channel::bounded(1);
    let spawned = std::thread::Builder::new()
        .name("kg-update".into())
        .spawn(move || {
            let _ = send.send_blocking(work());
        });
    assert!(spawned.is_ok(), "an update worker could not start");
    let Ok(value) = receive.recv().await else {
        panic!("an update worker ended without a result");
    };
    value
}

#[cfg(test)]
mod tests;
