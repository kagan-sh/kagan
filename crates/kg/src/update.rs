#[cfg(feature = "desktop")]
use std::future::Future;
#[cfg(feature = "desktop")]
use std::io::Write as _;
#[cfg(feature = "desktop")]
use std::path::PathBuf;
#[cfg(feature = "desktop")]
use std::pin::Pin;
use std::time::{Duration, Instant};

use kg_core::RuntimeTask;
use kg_core::WorkspaceHandle;
use kg_core::semver::Version;
#[cfg(feature = "desktop")]
use kg_domain::{InstallKind, InstallWhen, WhatsNew};
use kg_domain::{OpError, OpResult, UpdateOp, UpdateState, UpdateStatus};
use serde::{Deserialize, Serialize};

#[cfg(feature = "desktop")]
use fetch::UpdateError;
#[cfg(feature = "desktop")]
use fetch::verified_download;
use fetch::{Asset, MANIFEST, signed_manifest};
use install::Target;

pub(crate) use install::bundle;

pub(crate) type Result<T> = std::result::Result<T, OpError>;

const KEY: &str = match option_env!("KG_UPDATE_KEY") {
    Some(key) => key,
    None => "RWSUEdbT8kzFInVNdQBN8fW1I4JQT5JiTj3TBCWZOlDbV7Pttvn2cEKu",
};
const DAY: Duration = Duration::from_hours(24);
pub(crate) const TICK: Duration = Duration::from_hours(1);
#[cfg(feature = "desktop")]
const NOTES_SETTING: &str = "update-notes";
#[cfg(feature = "desktop")]
const SEEN_SETTING: &str = "update-seen";

mod fetch;
mod install;

#[derive(Clone, Debug, Deserialize, Serialize)]
struct CachedNotes {
    #[cfg(feature = "desktop")]
    version: String,
    #[cfg(feature = "desktop")]
    markdown: String,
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
pub(crate) struct Updater {
    inner: std::sync::Arc<std::sync::Mutex<UpdaterInner>>,
    #[cfg(feature = "desktop")]
    changes: async_channel::Receiver<()>,
}

struct UpdaterInner {
    version: Version,
    target: Target,
    endpoint: String,
    key: String,
    state: UpdateState,
    #[cfg(feature = "desktop")]
    asset: Option<Asset>,
    #[cfg(feature = "desktop")]
    staged: Option<PathBuf>,
    #[cfg(feature = "desktop")]
    restart: bool,
    checked: Option<Instant>,
    workspace: WorkspaceHandle,
    runtime: kg_core::Runtime,
    #[cfg(feature = "desktop")]
    notes: Option<CachedNotes>,
    #[cfg(feature = "desktop")]
    seen: Option<String>,
    changes: Option<async_channel::Sender<()>>,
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
        if let Some(changes) = &self.changes {
            let _ = changes.try_send(());
        }
    }

    fn due(&self, now: Instant) -> bool {
        self.checked
            .is_none_or(|checked| now.duration_since(checked) >= DAY)
    }

    #[cfg(feature = "desktop")]
    fn whats_new(&self) -> Option<WhatsNew> {
        let cached = self.notes.as_ref()?;
        let version = self.version.to_string();
        (cached.version == version && !cached.markdown.trim().is_empty()).then(|| WhatsNew {
            version: cached.version.clone(),
            markdown: cached.markdown.clone(),
        })
    }

    #[cfg(feature = "desktop")]
    fn whats_new_pending(&self) -> bool {
        let Some(cached) = self.notes.as_ref() else {
            return false;
        };
        let version = self.version.to_string();
        cached.version == version
            && !cached.markdown.trim().is_empty()
            && self.seen.as_deref() != Some(version.as_str())
    }

    #[cfg(feature = "desktop")]
    fn mark_seen(&mut self) -> bool {
        let version = self.version.to_string();
        if self.seen.as_deref() == Some(version.as_str()) {
            return false;
        }
        self.seen = Some(version.clone());
        let workspace = self.workspace.clone();
        let runtime = self.runtime.clone();
        runtime
            .spawn(async move {
                let value = serde_json::Value::String(version);
                if let Err(error) = workspace.set_host_setting(SEEN_SETTING, &value).await {
                    kg_core::log::error(format_args!(
                        "could not save the What's New version: {error}"
                    ));
                }
            })
            .detach();
        true
    }

    #[cfg(feature = "desktop")]
    fn apply_saved(&mut self, (notes, seen): (Option<CachedNotes>, Option<String>)) {
        if self.notes.is_none() {
            self.notes = notes;
        }
        if self.seen.is_none() {
            self.seen = seen;
        }
    }
}

enum CheckOutcome {
    Available {
        version: Version,
        asset: Asset,
        notes_markdown: Option<String>,
        cached: Option<CachedNotes>,
    },
    Current,
    Failed(String),
}

impl Updater {
    pub(crate) fn install(workspace: &WorkspaceHandle) -> Result<Self> {
        let runtime = workspace.runtime()?.clone();
        let workspace = workspace.clone();
        let target = Target::detect();
        let cleaning = target.clone();
        runtime.spawn_blocking(move || cleaning.clean()).detach();
        #[cfg(feature = "desktop")]
        let (changes, receiver) = async_channel::bounded(1);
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
                #[cfg(feature = "desktop")]
                asset: None,
                #[cfg(feature = "desktop")]
                staged: None,
                #[cfg(feature = "desktop")]
                restart: false,
                checked: None,
                workspace: workspace.clone(),
                runtime: runtime.clone(),
                #[cfg(feature = "desktop")]
                notes: None,
                #[cfg(feature = "desktop")]
                seen: None,
                changes: {
                    #[cfg(feature = "desktop")]
                    {
                        Some(changes)
                    }
                    #[cfg(not(feature = "desktop"))]
                    {
                        None
                    }
                },
                automatic: None,
                load: None,
            })),
            #[cfg(feature = "desktop")]
            changes: receiver,
        };
        #[cfg(feature = "desktop")]
        let load = {
            let workspace = workspace.clone();
            let weak = std::sync::Arc::downgrade(&updater.inner);
            runtime.spawn(async move {
                let saved = saved_notes(&workspace).await;
                if let Some(inner) = weak.upgrade() {
                    let mut inner = kg_process::lock(&inner);
                    inner.apply_saved(saved);
                    inner.touch();
                }
            })
        };
        let automatic = {
            let workspace = workspace.clone();
            let timer_runtime = runtime.clone();
            let spawn = runtime.clone();
            let weak = std::sync::Arc::downgrade(&updater.inner);
            spawn.spawn(async move {
                loop {
                    let on = automatic_on(&workspace).await;
                    let Some(inner) = weak.upgrade() else {
                        return;
                    };
                    let now = timer_runtime.now();
                    let due = on && kg_process::lock(&inner).due(now);
                    if due {
                        let _ = check_inner(&inner).await;
                    }
                    timer_runtime.timer(TICK).await;
                }
            })
        };
        {
            let mut inner = kg_process::lock(&updater.inner);
            #[cfg(feature = "desktop")]
            {
                inner.load = Some(load);
            }
            inner.automatic = Some(automatic);
        }
        Ok(updater)
    }

    #[cfg(feature = "desktop")]
    fn runtime(&self) -> kg_core::Runtime {
        kg_process::lock(&self.inner).runtime.clone()
    }

    #[cfg(feature = "desktop")]
    #[must_use]
    pub(crate) fn subscribe(&self) -> async_channel::Receiver<()> {
        self.changes.clone()
    }

    #[cfg(feature = "desktop")]
    #[must_use]
    pub(crate) fn state(&self) -> UpdateState {
        kg_process::lock(&self.inner).state.clone()
    }

    #[cfg(feature = "desktop")]
    #[must_use]
    pub(crate) fn kind(&self) -> InstallKind {
        kg_process::lock(&self.inner).target.install
    }

    #[cfg(feature = "desktop")]
    #[must_use]
    pub(crate) fn version(&self) -> String {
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

    pub(crate) async fn op(&self, op: UpdateOp) -> Result<OpResult> {
        if op == UpdateOp::Check {
            self.check().await?;
        }
        let workspace = kg_process::lock(&self.inner).workspace.clone();
        let automatic = automatic_on(&workspace).await;
        Ok(OpResult::Update(self.status(automatic)))
    }

    pub(crate) async fn check(&self) -> Result<()> {
        check_inner(&self.inner).await
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn download(&self, when: InstallWhen) -> RuntimeTask<Result<()>> {
        let handle = self.clone();
        let runtime = self.runtime();
        runtime.spawn(async move { handle.download_now(when).await })
    }

    #[cfg(feature = "desktop")]
    async fn download_now(&self, when: InstallWhen) -> Result<()> {
        let at_quit = matches!(when, InstallWhen::AtQuit);
        let (version, notes, notes_markdown, asset, target, key) = {
            let mut inner = kg_process::lock(&self.inner);
            if let UpdateState::Ready {
                at_quit: chosen, ..
            } = &mut inner.state
            {
                *chosen = at_quit;
                inner.touch();
                return Ok(());
            }
            let UpdateState::Available {
                version,
                notes,
                notes_markdown,
            } = inner.state.clone()
            else {
                return Err(OpError::Invalid("no update is waiting".into()));
            };
            let Some(asset) = inner.asset.clone() else {
                return Err(OpError::Invalid("no update is waiting".into()));
            };
            if !inner.target.install.replaces_itself() {
                return Err(OpError::Invalid(
                    "this copy of kagan is updated outside kagan".into(),
                ));
            }
            inner.state = UpdateState::Downloading {
                version: version.clone(),
            };
            inner.touch();
            (
                version,
                notes,
                notes_markdown,
                asset,
                inner.target.clone(),
                inner.key.clone(),
            )
        };
        let staged = own_thread(move || {
            let mut target = target;
            target
                .prepare()
                .map_err(|error| UpdateError::Step(error.to_string()))?;
            let mut file = target
                .download_file()
                .map_err(|error| UpdateError::Step(error.to_string()))?;
            verified_download(&asset.url, &asset.signature, &key, |chunk| {
                file.write_all(chunk).map_err(|error| error.to_string())
            })?;
            file.flush()
                .map_err(|error| UpdateError::Step(error.to_string()))?;
            let staged = target
                .stage(file.path())
                .map_err(|error| UpdateError::Step(error.to_string()))?;
            Ok::<_, UpdateError>((target, staged))
        })
        .await;
        let staged = match staged {
            Ok(result) => result.map_err(|error| error.to_string()),
            Err(error) => Err(error),
        };
        let mut inner = kg_process::lock(&self.inner);
        let result = match staged {
            Ok((target, path)) => {
                inner.target = target;
                inner.staged = Some(path);
                inner.state = UpdateState::Ready {
                    version,
                    notes,
                    notes_markdown,
                    at_quit,
                };
                Ok(())
            }
            Err(reason) => {
                inner.state = UpdateState::Available {
                    version,
                    notes,
                    notes_markdown,
                };
                Err(OpError::Failed(reason))
            }
        };
        inner.touch();
        result
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn replace(&self) -> RuntimeTask<Result<()>> {
        let handle = self.clone();
        let runtime = self.runtime();
        runtime.spawn(async move { handle.replace_now().await })
    }

    #[cfg(feature = "desktop")]
    async fn replace_now(&self) -> Result<()> {
        let (runtime, target, staged) = {
            let inner = kg_process::lock(&self.inner);
            let Some(staged) = inner.staged.clone() else {
                return Err(OpError::Invalid("no update is downloaded".into()));
            };
            (inner.runtime.clone(), inner.target.clone(), staged)
        };
        let replaced = runtime
            .spawn_blocking(move || {
                if target.install == InstallKind::Installer {
                    return Ok(());
                }
                target.replace(&staged).map_err(|error| error.to_string())
            })
            .await;
        let result = replaced.map_err(OpError::Failed);
        let mut inner = kg_process::lock(&self.inner);
        if result.is_ok() {
            inner.staged = None;
            inner.restart = true;
            inner.touch();
        }
        result
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn quit_work(&self) -> RuntimeTask<()> {
        let (runtime, target, staged, restart) = {
            let mut inner = kg_process::lock(&self.inner);
            let target = inner.target.clone();
            let at_quit = matches!(inner.state, UpdateState::Ready { at_quit: true, .. });
            let staged = inner.staged.take().filter(|_| at_quit);
            let restart = inner.restart;
            (inner.runtime.clone(), target, staged, restart)
        };
        runtime.spawn_blocking(move || {
            if let Some(staged) = staged
                && let Err(error) = target.replace(&staged)
            {
                kg_core::log::error(format_args!("could not install the update: {error}"));
            }
            if restart && let Err(error) = target.relaunch() {
                kg_core::log::error(format_args!("could not start kagan again: {error}"));
            }
        })
    }

    #[cfg(feature = "desktop")]
    #[must_use]
    pub(crate) fn whats_new(&self) -> Option<WhatsNew> {
        kg_process::lock(&self.inner).whats_new()
    }

    #[cfg(feature = "desktop")]
    #[must_use]
    pub(crate) fn whats_new_pending(&self) -> bool {
        kg_process::lock(&self.inner).whats_new_pending()
    }

    #[cfg(feature = "desktop")]
    #[must_use]
    pub(crate) fn mark_seen(&self) -> bool {
        let mut inner = kg_process::lock(&self.inner);
        let changed = inner.mark_seen();
        if changed {
            inner.touch();
        }
        changed
    }

    #[cfg(test)]
    pub(in crate::update) fn use_source(&self, endpoint: String, key: String, target: Target) {
        let mut inner = kg_process::lock(&self.inner);
        inner.endpoint = endpoint;
        inner.key = key;
        inner.target = target;
    }
}

async fn check_inner(inner: &std::sync::Arc<std::sync::Mutex<UpdaterInner>>) -> Result<()> {
    let (endpoint, key, workspace, current) = {
        let mut inner = kg_process::lock(inner);
        if matches!(
            inner.state,
            UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Ready { .. }
        ) {
            inner.touch();
            return Ok(());
        }
        inner.state = UpdateState::Checking;
        inner.checked = Some(inner.runtime.now());
        inner.touch();
        (
            inner.endpoint.clone(),
            inner.key.clone(),
            inner.workspace.clone(),
            inner.version.clone(),
        )
    };
    let found = own_thread(move || signed_manifest(&endpoint, &key)).await;
    let outcome = match found {
        Err(error) => CheckOutcome::Failed(error),
        Ok(Err(error)) => CheckOutcome::Failed(error.to_string()),
        Ok(Ok(manifest)) => {
            let offered = newer(&current, &manifest.version)
                .zip(manifest.platforms.get(&platform()).cloned());
            let Some((version, asset)) = offered else {
                return apply_check(inner, CheckOutcome::Current);
            };
            let notes_markdown = manifest
                .notes_markdown
                .as_deref()
                .map(str::trim)
                .filter(|markdown| !markdown.is_empty())
                .map(str::to_owned);
            #[cfg(feature = "desktop")]
            let cached = match notes_markdown.as_deref() {
                Some(markdown) => cache_notes(&workspace, &version, markdown).await,
                None => None,
            };
            #[cfg(not(feature = "desktop"))]
            let (cached, _) = (None, &workspace);
            CheckOutcome::Available {
                version,
                asset,
                notes_markdown,
                cached,
            }
        }
    };
    apply_check(inner, outcome)
}

fn apply_check(
    inner: &std::sync::Arc<std::sync::Mutex<UpdaterInner>>,
    outcome: CheckOutcome,
) -> Result<()> {
    let mut inner = kg_process::lock(inner);
    let result = match outcome {
        CheckOutcome::Available {
            version,
            asset,
            notes_markdown,
            cached,
        } => {
            #[cfg(feature = "desktop")]
            {
                inner.asset = Some(asset);
                if let Some(cached) = cached {
                    inner.notes = Some(cached);
                }
            }
            #[cfg(not(feature = "desktop"))]
            {
                let _ = (&asset.url, &asset.signature, cached);
            }
            inner.state = UpdateState::Available {
                notes: release_notes_url(&version),
                version: version.to_string(),
                notes_markdown,
            };
            Ok(())
        }
        CheckOutcome::Current => {
            inner.state = UpdateState::Current;
            Ok(())
        }
        CheckOutcome::Failed(reason) => {
            inner.state = UpdateState::Failed {
                reason: reason.clone(),
            };
            Err(OpError::Failed(reason))
        }
    };
    inner.touch();
    result
}

async fn own_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> std::result::Result<T, String> {
    let (send, receive) = async_channel::bounded(1);
    std::thread::Builder::new()
        .name("kg-update".into())
        .spawn(move || {
            let _ = send.send_blocking(work());
        })
        .map_err(|error| format!("could not start the update worker: {error}"))?;
    receive
        .recv()
        .await
        .map_err(|_| "the update worker ended without a result".to_owned())
}

#[cfg(feature = "desktop")]
async fn saved_notes(workspace: &WorkspaceHandle) -> (Option<CachedNotes>, Option<String>) {
    let notes = workspace
        .host_setting(NOTES_SETTING)
        .await
        .ok()
        .flatten()
        .and_then(|value| serde_json::from_value::<CachedNotes>(value).ok());
    let seen = workspace
        .host_setting(SEEN_SETTING)
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_str().map(str::to_owned));
    (notes, seen)
}

#[cfg(feature = "desktop")]
async fn cache_notes(
    workspace: &WorkspaceHandle,
    version: &Version,
    markdown: &str,
) -> Option<CachedNotes> {
    let cached = CachedNotes {
        version: version.to_string(),
        markdown: markdown.to_owned(),
    };
    let Ok(value) = serde_json::to_value(&cached) else {
        return None;
    };
    if let Err(error) = workspace.set_host_setting(NOTES_SETTING, &value).await {
        kg_core::log::error(format_args!("could not cache update notes: {error}"));
    }
    Some(cached)
}

async fn automatic_on(workspace: &WorkspaceHandle) -> bool {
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

fn release_notes_url(version: &Version) -> String {
    format!("https://github.com/kagan-sh/kagan/releases/tag/v{version}")
}

fn newer(current: &Version, offered: &str) -> Option<Version> {
    let offered = Version::parse(offered.trim_start_matches('v')).ok()?;
    (!offered.is_prerelease() && offered > *current).then_some(offered)
}

#[cfg(feature = "desktop")]
type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

#[cfg(feature = "desktop")]
impl kg_ui::UpdateSource for Updater {
    fn state(&self) -> UpdateState {
        Updater::state(self)
    }

    fn kind(&self) -> InstallKind {
        Updater::kind(self)
    }

    fn version(&self) -> String {
        Updater::version(self)
    }

    fn whats_new(&self) -> Option<WhatsNew> {
        Updater::whats_new(self)
    }

    fn whats_new_pending(&self) -> bool {
        Updater::whats_new_pending(self)
    }

    fn mark_seen(&self) -> bool {
        Updater::mark_seen(self)
    }

    fn check(&self) -> BoxFuture<std::result::Result<(), OpError>> {
        let this = self.clone();
        Box::pin(async move { Updater::check(&this).await })
    }

    fn download(&self, when: InstallWhen) -> BoxFuture<std::result::Result<(), OpError>> {
        let this = self.clone();
        Box::pin(async move { Updater::download(&this, when).await })
    }

    fn replace(&self) -> BoxFuture<std::result::Result<(), OpError>> {
        let this = self.clone();
        Box::pin(async move { Updater::replace(&this).await })
    }

    fn quit_work(&self) -> BoxFuture<()> {
        let this = self.clone();
        Box::pin(async move {
            Updater::quit_work(&this).await;
        })
    }

    fn subscribe(&self) -> async_channel::Receiver<()> {
        Updater::subscribe(self)
    }
}

#[cfg(test)]
mod tests;
