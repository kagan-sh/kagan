mod fetch;
mod install;
mod notes;
mod whats_new;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use kg_domain::semver::Version;
use kg_domain::{InstallKind, OpError, OpResult, UpdateOp, UpdateState, UpdateStatus};

use crate::host::database::{Database, Result};
use crate::runtime::{Runtime, RuntimeTask};
use crate::workspace::WorkspaceHandle;
use fetch::{Asset, MANIFEST, UpdateError, get, signed_manifest, verify};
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
        f.debug_struct("Updater")
            .field("version", &self.version)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

pub struct Updater {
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
    _automatic: RuntimeTask<()>,
    _load: RuntimeTask<()>,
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
    pub(crate) fn apply(self, updater: &mut Updater) -> Result<()> {
        match self.staged {
            Ok((target, path)) => {
                updater.target = target;
                updater.staged = Some(path);
                updater.state = UpdateState::Ready {
                    version: self.context.version,
                    notes: self.context.notes,
                    notes_markdown: self.context.notes_markdown,
                    at_quit: self.context.at_quit,
                };
                Ok(())
            }
            Err(reason) => {
                updater.state = UpdateState::Available {
                    version: self.context.version,
                    notes: self.context.notes,
                    notes_markdown: self.context.notes_markdown,
                };
                Err(OpError::Failed(reason))
            }
        }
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
    pub(crate) fn new(
        database: Database,
        runtime: Runtime,
        load: RuntimeTask<()>,
        automatic: RuntimeTask<()>,
    ) -> Self {
        let target = Target::detect();
        let cleaning = target.clone();
        runtime.spawn_blocking(move || cleaning.clean()).detach();
        Self {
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
            database,
            runtime,
            notes: None,
            seen: None,
            _automatic: automatic,
            _load: load,
        }
    }

    #[must_use]
    pub fn state(&self) -> &UpdateState {
        &self.state
    }

    #[must_use]
    pub fn kind(&self) -> InstallKind {
        self.target.install
    }

    #[must_use]
    pub fn version(&self) -> String {
        self.version.to_string()
    }

    pub(crate) fn status(&self, automatic: bool) -> UpdateStatus {
        UpdateStatus {
            version: self.version(),
            install: self.target.install,
            automatic,
            state: self.state.clone(),
        }
    }

    pub(crate) fn due(&self, now: Instant) -> bool {
        self.checked
            .is_none_or(|checked| now.duration_since(checked) >= DAY)
    }

    pub(crate) fn apply_saved(
        &mut self,
        (notes, seen): (Option<notes::CachedNotes>, Option<String>),
    ) {
        if self.notes.is_none() {
            self.notes = notes;
        }
        if self.seen.is_none() {
            self.seen = seen;
        }
    }

    pub(crate) fn begin_check(&mut self) -> Option<RuntimeTask<CheckOutcome>> {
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

    pub(crate) fn finish_check(&mut self, outcome: CheckOutcome) -> Result<()> {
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

    pub(crate) fn begin_download(&mut self, when: InstallWhen) -> DownloadStart {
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

    pub(crate) fn begin_replace(&mut self) -> Result<RuntimeTask<std::result::Result<(), String>>> {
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

    pub(crate) fn finish_replace(
        &mut self,
        replaced: std::result::Result<(), String>,
    ) -> Result<()> {
        replaced.map_err(OpError::Failed)?;
        self.staged = None;
        self.restart = true;
        Ok(())
    }

    pub(crate) fn quit_work(&mut self) -> RuntimeTask<()> {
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
    pub fn use_source(&mut self, endpoint: String, key: String, target: Target) {
        self.endpoint = endpoint;
        self.key = key;
        self.target = target;
    }
}

pub(crate) async fn saved(database: &Database) -> (Option<notes::CachedNotes>, Option<String>) {
    notes::saved(database).await
}

pub(crate) async fn run(handle: &WorkspaceHandle, op: UpdateOp) -> Result<OpResult> {
    let database = handle.database()?;
    handle
        .run(move |_, cx| async move {
            let mut cx = cx;
            let updater = cx.update(|cx| Updater::global(cx));
            if op == UpdateOp::Check {
                updater.update(&mut cx, Updater::check).await?;
            }
            let automatic = automatic_on(&database).await;
            Ok(OpResult::Update(
                updater.read_with(&cx, |updater, _| updater.status(automatic)),
            ))
        })
        .await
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
