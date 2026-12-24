mod fetch;
mod install;
mod notes;
mod whats_new;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_domain::semver::Version;
use kg_domain::{OpError, UpdateState};

use crate::host::database::{Database, Result};
use crate::runtime::{Runtime, RuntimeTask};
use fetch::Asset;
pub use install::{Target, bundle};
pub use whats_new::WhatsNew;

// A test build can name its own key. Nothing at runtime can replace it.
const KEY: &str = match option_env!("KG_UPDATE_KEY") {
    Some(key) => key,
    None => "RWSUEdbT8kzFInVNdQBN8fW1I4JQT5JiTj3TBCWZOlDbV7Pttvn2cEKu",
};
const DAY: Duration = Duration::from_hours(24);
pub(crate) const TICK: Duration = Duration::from_hours(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallWhen {
    Now,
    AtQuit,
}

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
pub struct Updater {
    inner: std::sync::Arc<std::sync::Mutex<UpdaterInner>>,
}

struct UpdaterInner {
    version: Version,
    target: Target,
    endpoint: String,
    key: String,
    state: UpdateState,
    asset: Option<Asset>,
    staged: Option<PathBuf>,
    restart: bool,
    checked: Option<Instant>,
    database: Database,
    runtime: Runtime,
    notes: Option<notes::CachedNotes>,
    seen: Option<String>,
    changes: tokio::sync::broadcast::Sender<()>,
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
        let _ = self.changes.send(());
    }
}

pub struct UpdateChanges(tokio::sync::broadcast::Receiver<()>);

impl std::fmt::Debug for UpdateChanges {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UpdateChanges")
    }
}

impl UpdateChanges {
    pub async fn changed(&mut self) -> bool {
        !matches!(
            self.0.recv().await,
            Err(tokio::sync::broadcast::error::RecvError::Closed)
        )
    }
}

pub(crate) enum DownloadStart {
    Changed,
    Error(OpError),
    Started(Download),
}

pub(crate) struct Download {
    context: DownloadContext,
    task: RuntimeTask<std::result::Result<(Target, PathBuf), String>>,
}

struct DownloadContext {
    version: String,
    notes: String,
    notes_markdown: Option<String>,
    at_quit: bool,
}

pub(crate) struct DownloadDone {
    context: DownloadContext,
    staged: std::result::Result<(Target, PathBuf), String>,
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

mod api;
mod check;
mod lifecycle;
mod startup;
mod state;

pub(crate) async fn saved(database: &Database) -> (Option<notes::CachedNotes>, Option<String>) {
    notes::saved(database).await
}

pub(crate) async fn automatic_on(database: &Database) -> bool {
    database
        .call(|store| store.setting(kg_domain::prefs::UPDATE_CHECK))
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

#[cfg(test)]
mod tests {
    use super::UpdateChanges;

    #[test]
    fn a_lagged_watcher_keeps_watching() {
        let (send, receive) = tokio::sync::broadcast::channel(1);
        let mut changes = UpdateChanges(receive);
        for _ in 0..3 {
            let _ = send.send(());
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("tokio runtime builds");
        runtime.block_on(async {
            assert!(
                changes.changed().await,
                "a lagged watcher must keep watching instead of stopping"
            );
            let _ = send.send(());
            assert!(changes.changed().await);
        });
    }
}
