mod fetch;
mod install;
mod notes;
mod whats_new;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_domain::semver::Version;
use kg_domain::{InstallKind, OpError, UpdateState, UpdateStatus};

use crate::host::database::{Database, Result};
use crate::runtime::{Runtime, RuntimeTask};
use fetch::{Asset, MANIFEST, UpdateError, get, signed_manifest, verify};
pub use install::Target;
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

impl Updater {
    pub(crate) fn install(database: &Database, runtime: &Runtime) -> Self {
        let database = database.clone();
        let runtime = runtime.clone();
        let target = Target::detect();
        let cleaning = target.clone();
        runtime.spawn_blocking(move || cleaning.clean()).detach();
        let (changes, _) = tokio::sync::broadcast::channel(16);
        let updater = Self {
            inner: std::sync::Arc::new(std::sync::Mutex::new(UpdaterInner {
                version: current(),
                target,
                endpoint: if cfg!(any(test, debug_assertions)) {
                    std::env::var("KG_UPDATE_URL").unwrap_or_else(|_| MANIFEST.into())
                } else {
                    MANIFEST.into()
                },
                key: KEY.into(),
                state: UpdateState::Unchecked,
                asset: None,
                staged: None,
                restart: false,
                checked: None,
                database: database.clone(),
                runtime: runtime.clone(),
                notes: None,
                seen: None,
                changes,
                automatic: None,
                load: None,
            })),
        };
        let load = {
            let database = database.clone();
            let weak = std::sync::Arc::downgrade(&updater.inner);
            runtime.spawn(async move {
                let saved = saved(&database).await;
                if let Some(inner) = weak.upgrade() {
                    let mut inner = kg_process::lock(&inner);
                    inner.apply_saved(saved);
                    inner.touch();
                }
            })
        };
        let automatic = {
            let database = database.clone();
            let timer_runtime = runtime.clone();
            let spawn = runtime.clone();
            let weak = std::sync::Arc::downgrade(&updater.inner);
            spawn.spawn(async move {
                loop {
                    let on = automatic_on(&database).await;
                    let Some(inner) = weak.upgrade() else {
                        return;
                    };
                    let now = timer_runtime.now();
                    let work = {
                        let mut inner = kg_process::lock(&inner);
                        if on && inner.due(now) {
                            let work = inner.begin_check();
                            inner.touch();
                            work
                        } else {
                            None
                        }
                    };
                    if let Some(work) = work {
                        let outcome = work.await;
                        let mut inner = kg_process::lock(&inner);
                        let _ = inner.finish_check(outcome);
                        inner.touch();
                    }
                    timer_runtime.timer(TICK).await;
                }
            })
        };
        {
            let mut inner = kg_process::lock(&updater.inner);
            inner.load = Some(load);
            inner.automatic = Some(automatic);
        }
        updater
    }

    #[must_use]
    pub fn changes(&self) -> UpdateChanges {
        UpdateChanges(kg_process::lock(&self.inner).changes.subscribe())
    }

    #[must_use]
    pub fn state(&self) -> UpdateState {
        kg_process::lock(&self.inner).state.clone()
    }

    #[must_use]
    pub fn kind(&self) -> InstallKind {
        kg_process::lock(&self.inner).target.install
    }

    #[must_use]
    pub fn version(&self) -> String {
        kg_process::lock(&self.inner).version.to_string()
    }

    pub(crate) fn status(&self, automatic: bool) -> UpdateStatus {
        let inner = kg_process::lock(&self.inner);
        UpdateStatus {
            version: inner.version.to_string(),
            install: inner.target.install,
            automatic,
            state: inner.state.clone(),
        }
    }

    pub(crate) async fn check(&self) -> Result<()> {
        let work = {
            let mut inner = kg_process::lock(&self.inner);
            let work = inner.begin_check();
            inner.touch();
            work
        };
        let Some(work) = work else {
            return Ok(());
        };
        let outcome = work.await;
        let mut inner = kg_process::lock(&self.inner);
        let result = inner.finish_check(outcome);
        inner.touch();
        result
    }

    pub fn download(&self, when: InstallWhen) -> RuntimeTask<Result<()>> {
        let handle = self.clone();
        let runtime = kg_process::lock(&self.inner).runtime.clone();
        runtime.spawn(async move {
            match handle.begin_download(when) {
                DownloadStart::Changed => Ok(()),
                DownloadStart::Error(error) => Err(error),
                DownloadStart::Started(work) => {
                    let done = work.finish().await;
                    done.apply(&handle)
                }
            }
        })
    }

    pub fn replace(&self) -> RuntimeTask<Result<()>> {
        let handle = self.clone();
        let runtime = kg_process::lock(&self.inner).runtime.clone();
        runtime.spawn(async move {
            let work = handle.begin_replace()?;
            let replaced = work.await;
            handle.finish_replace(replaced)
        })
    }

    pub(crate) fn begin_download(&self, when: InstallWhen) -> DownloadStart {
        let mut inner = kg_process::lock(&self.inner);
        let start = inner.begin_download(when);
        match &start {
            DownloadStart::Started(_) | DownloadStart::Changed => inner.touch(),
            DownloadStart::Error(_) => {}
        }
        start
    }

    pub(crate) fn begin_replace(&self) -> Result<RuntimeTask<std::result::Result<(), String>>> {
        let mut inner = kg_process::lock(&self.inner);
        inner.begin_replace()
    }

    pub(crate) fn finish_replace(&self, replaced: std::result::Result<(), String>) -> Result<()> {
        let mut inner = kg_process::lock(&self.inner);
        let result = inner.finish_replace(replaced);
        if result.is_ok() {
            inner.touch();
        }
        result
    }

    pub fn quit_work(&self) -> RuntimeTask<()> {
        let mut inner = kg_process::lock(&self.inner);
        inner.quit_work()
    }

    #[must_use]
    pub fn whats_new(&self) -> Option<WhatsNew> {
        kg_process::lock(&self.inner).whats_new()
    }

    #[must_use]
    pub fn whats_new_pending(&self) -> bool {
        kg_process::lock(&self.inner).whats_new_pending()
    }

    #[must_use]
    pub fn mark_seen(&self) -> bool {
        let mut inner = kg_process::lock(&self.inner);
        let changed = inner.mark_seen();
        if changed {
            inner.touch();
        }
        changed
    }

    #[cfg(any(test, feature = "test"))]
    pub fn use_state(&self, state: UpdateState, target: Target) {
        let mut inner = kg_process::lock(&self.inner);
        inner.set_for_test(state, target);
        inner.touch();
    }

    #[cfg(any(test, feature = "test"))]
    pub fn use_whats_new(&self, markdown: Option<String>, seen: Option<String>) {
        let mut inner = kg_process::lock(&self.inner);
        inner.set_whats_new(markdown, seen);
        inner.touch();
    }

    #[cfg(any(test, feature = "test"))]
    pub fn use_source(&self, endpoint: String, key: String, target: Target) {
        let mut inner = kg_process::lock(&self.inner);
        inner.endpoint = endpoint;
        inner.key = key;
        inner.target = target;
    }
}

impl UpdaterInner {
    fn due(&self, now: Instant) -> bool {
        self.checked
            .is_none_or(|checked| now.duration_since(checked) >= DAY)
    }

    fn whats_new(&self) -> Option<WhatsNew> {
        let cached = self.notes.as_ref()?;
        let version = self.version.to_string();
        (cached.version == version && !cached.markdown.trim().is_empty()).then(|| WhatsNew {
            version: cached.version.clone(),
            markdown: cached.markdown.clone(),
        })
    }

    fn whats_new_pending(&self) -> bool {
        let Some(cached) = self.notes.as_ref() else {
            return false;
        };
        let version = self.version.to_string();
        cached.version == version
            && !cached.markdown.trim().is_empty()
            && self.seen.as_deref() != Some(version.as_str())
    }

    fn mark_seen(&mut self) -> bool {
        let version = self.version.to_string();
        if self.seen.as_deref() == Some(version.as_str()) {
            return false;
        }
        self.seen = Some(version.clone());
        let database = self.database.clone();
        let runtime = self.runtime.clone();
        runtime
            .spawn(async move {
                let value = serde_json::Value::String(version);
                if let Err(error) = database
                    .call(move |store| store.set_setting(notes::SEEN_SETTING, &value))
                    .await
                {
                    crate::log::error(format_args!(
                        "could not save the What's New version: {error}"
                    ));
                }
            })
            .detach();
        true
    }

    fn apply_saved(&mut self, (notes, seen): (Option<notes::CachedNotes>, Option<String>)) {
        if self.notes.is_none() {
            self.notes = notes;
        }
        if self.seen.is_none() {
            self.seen = seen;
        }
    }

    fn begin_check(&mut self) -> Option<RuntimeTask<CheckOutcome>> {
        if matches!(
            self.state,
            UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Ready { .. }
        ) {
            return None;
        }
        self.state = UpdateState::Checking;
        self.checked = Some(self.runtime.now());
        let endpoint = self.endpoint.clone();
        let key = self.key.clone();
        let database = self.database.clone();
        let current = self.version.clone();
        Some(self.runtime.spawn(async move {
            let found = crate::blocking::off_thread(move || signed_manifest(&endpoint, &key)).await;
            let manifest = match found {
                Ok(manifest) => manifest,
                Err(error) => return CheckOutcome::Failed(error.to_string()),
            };
            let offered = newer(&current, &manifest.version)
                .zip(manifest.platforms.get(&platform()).cloned());
            let Some((version, asset)) = offered else {
                return CheckOutcome::Current;
            };
            let notes_markdown = manifest
                .notes_markdown
                .as_deref()
                .map(str::trim)
                .filter(|markdown| !markdown.is_empty())
                .map(str::to_owned);
            let cached = match notes_markdown.as_deref() {
                Some(markdown) => notes::cache(&database, &version, markdown).await,
                None => None,
            };
            CheckOutcome::Available {
                version,
                asset,
                notes_markdown,
                cached,
            }
        }))
    }

    fn finish_check(&mut self, outcome: CheckOutcome) -> Result<()> {
        match outcome {
            CheckOutcome::Available {
                version,
                asset,
                notes_markdown,
                cached,
            } => {
                self.asset = Some(asset);
                if let Some(cached) = cached {
                    self.notes = Some(cached);
                }
                self.state = UpdateState::Available {
                    notes: notes(&version),
                    version: version.to_string(),
                    notes_markdown,
                };
                Ok(())
            }
            CheckOutcome::Current => {
                self.state = UpdateState::Current;
                Ok(())
            }
            CheckOutcome::Failed(reason) => {
                self.state = UpdateState::Failed {
                    reason: reason.clone(),
                };
                Err(OpError::Failed(reason))
            }
        }
    }

    fn begin_download(&mut self, when: InstallWhen) -> DownloadStart {
        let at_quit = matches!(when, InstallWhen::AtQuit);
        if let UpdateState::Ready {
            at_quit: chosen, ..
        } = &mut self.state
        {
            *chosen = at_quit;
            return DownloadStart::Changed;
        }
        let UpdateState::Available {
            version,
            notes,
            notes_markdown,
        } = self.state.clone()
        else {
            return DownloadStart::Error(OpError::Invalid("no update is waiting".into()));
        };
        let Some(asset) = self.asset.clone() else {
            return DownloadStart::Error(OpError::Invalid("no update is waiting".into()));
        };
        if !self.target.install.replaces_itself() {
            return DownloadStart::Error(OpError::Invalid(
                "this copy of kagan is updated outside kagan".into(),
            ));
        }
        self.state = UpdateState::Downloading {
            version: version.clone(),
        };
        let key = self.key.clone();
        let mut target = self.target.clone();
        let task = self.runtime.spawn(async move {
            let staged = crate::blocking::off_thread(move || {
                target
                    .prepare()
                    .map_err(|error| UpdateError::Step(error.to_string()))?;
                let bytes = get(&asset.url)?;
                verify(&bytes, &asset.signature, &key)?;
                let staged = target
                    .stage(&bytes)
                    .map_err(|error| UpdateError::Step(error.to_string()))?;
                Ok::<_, UpdateError>((target, staged))
            })
            .await;
            staged.map_err(|error| error.to_string())
        });
        DownloadStart::Started(Download {
            context: DownloadContext {
                version,
                notes,
                notes_markdown,
                at_quit,
            },
            task,
        })
    }

    fn begin_replace(&mut self) -> Result<RuntimeTask<std::result::Result<(), String>>> {
        let Some(staged) = self.staged.clone() else {
            return Err(OpError::Invalid("no update is downloaded".into()));
        };
        let target = self.target.clone();
        Ok(self.runtime.spawn_blocking(move || {
            if target.install == InstallKind::Installer {
                return Ok(());
            }
            target.replace(&staged).map_err(|error| error.to_string())
        }))
    }

    fn finish_replace(&mut self, replaced: std::result::Result<(), String>) -> Result<()> {
        replaced.map_err(OpError::Failed)?;
        self.staged = None;
        self.restart = true;
        Ok(())
    }

    fn quit_work(&mut self) -> RuntimeTask<()> {
        let target = self.target.clone();
        let at_quit = matches!(self.state, UpdateState::Ready { at_quit: true, .. });
        let staged = self.staged.take().filter(|_| at_quit);
        let restart = self.restart;
        self.runtime.spawn_blocking(move || {
            if let Some(staged) = staged
                && let Err(error) = target.replace(&staged)
            {
                crate::log::error(format_args!("could not install the update: {error}"));
            }
            if restart && let Err(error) = target.relaunch() {
                crate::log::error(format_args!("could not start kagan again: {error}"));
            }
        })
    }

    #[cfg(any(test, feature = "test"))]
    pub(crate) fn set_for_test(&mut self, state: UpdateState, target: Target) {
        self.target = target;
        self.state = state;
    }

    #[cfg(any(test, feature = "test"))]
    pub(crate) fn set_whats_new(&mut self, markdown: Option<String>, seen: Option<String>) {
        let version = self.version.to_string();
        self.notes = markdown.map(|markdown| notes::CachedNotes { version, markdown });
        self.seen = seen;
    }
}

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
