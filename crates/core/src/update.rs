mod install;
mod notes;
mod whats_new;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui::{App, AppContext as _, AsyncApp, Context, Entity, Global, Subscription, Task};
use kg_domain::semver::Version;
use kg_domain::{InstallKind, OpError, OpResult, UpdateOp, UpdateState, UpdateStatus};
use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;

use crate::host::database::{Database, Result};
use crate::runtime::Runtime;
pub use install::Target;
pub use whats_new::WhatsNew;

// A test build can name its own key. Nothing at runtime can replace it.
const KEY: &str = match option_env!("KG_UPDATE_KEY") {
    Some(key) => key,
    None => "RWSUEdbT8kzFInVNdQBN8fW1I4JQT5JiTj3TBCWZOlDbV7Pttvn2cEKu",
};
const MANIFEST: &str = "https://github.com/kagan-sh/kagan/releases/latest/download/update.json";
const DAY: Duration = Duration::from_hours(24);
const TICK: Duration = Duration::from_hours(1);
const LIMIT: u64 = 512 * 1024 * 1024;

// `update.json`, read only after its own signature checks.
#[derive(Deserialize)]
struct Manifest {
    version: String,
    #[serde(default)]
    notes_markdown: Option<String>,
    platforms: HashMap<String, Asset>,
}

#[derive(Clone, Deserialize)]
struct Asset {
    url: String,
    signature: String,
}

#[derive(Debug, thiserror::Error)]
enum UpdateError {
    #[error("bad public key: {0}")]
    Key(String),
    #[error("the update has no readable signature")]
    Signature,
    #[error("the update's signature does not match kagan's key")]
    Mismatch,
    #[error("bad link {url}: {reason}")]
    Link { url: String, reason: String },
    #[error("kagan updates only over HTTPS, not {0}")]
    Insecure(String),
    #[error("could not reach {url}: {reason}")]
    Reach { url: String, reason: String },
    #[error("{url} is larger than {} MiB", LIMIT / 1024 / 1024)]
    TooBig { url: String },
    #[error("could not download {url}: {reason}")]
    Download { url: String, reason: String },
    #[error("the update list's signature does not match kagan's key")]
    ListSignature,
    #[error("the update list is not valid: {0}")]
    List(String),
    #[error("{0}")]
    Step(String),
}

struct UpdaterGlobal(Entity<Updater>);
impl Global for UpdaterGlobal {}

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
    _automatic: Task<()>,
    _load: Task<()>,
    _quit: Subscription,
}

impl Updater {
    pub(crate) fn install(database: Database, runtime: Runtime, cx: &mut App) {
        let updater = cx.new(|cx: &mut Context<Self>| {
            let target = Target::detect();
            let cleaning = target.clone();
            runtime.spawn_blocking(move || cleaning.clean()).detach();
            let load_database = database.clone();
            let automatic_database = database.clone();
            let automatic_runtime = runtime.clone();
            let load = cx.spawn(async move |this: gpui::WeakEntity<Self>, cx| {
                let (notes, seen) = notes::saved(&load_database).await;
                _ = this.update(cx, |this, cx| {
                    if this.notes.is_none() {
                        this.notes = notes;
                    }
                    if this.seen.is_none() {
                        this.seen = seen;
                    }
                    cx.notify();
                });
            });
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
                _automatic: cx.spawn(async move |this, cx| {
                    automatic(this, automatic_database, automatic_runtime, cx).await;
                }),
                _load: load,
                _quit: cx.on_app_quit(Self::quit),
            }
        });
        cx.set_global(UpdaterGlobal(updater));
    }

    #[must_use]
    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<UpdaterGlobal>().0.clone()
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

    /// Reads the manifest. A version that is not newer, or is a pre-release, is not offered.
    pub fn check(&mut self, cx: &mut Context<Self>) -> Task<Result<()>> {
        if matches!(
            self.state,
            UpdateState::Checking | UpdateState::Downloading { .. } | UpdateState::Ready { .. }
        ) {
            return Task::ready(Ok(()));
        }
        self.set(UpdateState::Checking, cx);
        self.checked = Some(self.runtime.now());
        let endpoint = self.endpoint.clone();
        let key = self.key.clone();
        let database = self.database.clone();
        let current = self.version.clone();
        let runtime = self.runtime.clone();
        let fetch = runtime.spawn(async move {
            crate::blocking::off_thread(move || manifest(&endpoint, &key)).await
        });
        cx.spawn(async move |this, cx| {
            let found = fetch.await;
            let found = match found {
                Ok(manifest) => {
                    let offered = newer(&current, &manifest.version)
                        .zip(manifest.platforms.get(&platform()).cloned());
                    match offered {
                        Some((version, asset)) => {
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
                            Ok(Some((version, asset, notes_markdown, cached)))
                        }
                        None => Ok(None),
                    }
                }
                Err(error) => Err(error),
            };
            this.update(cx, |this, cx| match found {
                Ok(Some((version, asset, notes_markdown, cached))) => {
                    this.asset = Some(asset);
                    if let Some(cached) = cached {
                        this.notes = Some(cached);
                    }
                    this.set(
                        UpdateState::Available {
                            notes: notes(&version),
                            version: version.to_string(),
                            notes_markdown,
                        },
                        cx,
                    );
                    Ok(())
                }
                Ok(None) => {
                    this.set(UpdateState::Current, cx);
                    Ok(())
                }
                Err(error) => {
                    let reason = error.to_string();
                    this.set(
                        UpdateState::Failed {
                            reason: reason.clone(),
                        },
                        cx,
                    );
                    Err(OpError::Failed(reason))
                }
            })
            .map_err(|_| OpError::Failed("kagan is quitting".into()))?
        })
    }

    /// Downloads the offered version and checks its signature; a finished download only
    /// changes whether it installs at quit. Not an `Op`: only the person installs, from the window.
    pub fn download(&mut self, when: InstallWhen, cx: &mut Context<Self>) -> Task<Result<()>> {
        let at_quit = matches!(when, InstallWhen::AtQuit);
        if let UpdateState::Ready {
            version,
            notes,
            notes_markdown,
            ..
        } = self.state.clone()
        {
            self.set(
                UpdateState::Ready {
                    version,
                    notes,
                    notes_markdown,
                    at_quit,
                },
                cx,
            );
            return Task::ready(Ok(()));
        }
        let UpdateState::Available {
            version,
            notes,
            notes_markdown,
        } = self.state.clone()
        else {
            return Task::ready(Err(OpError::Invalid("no update is waiting".into())));
        };
        let Some(asset) = self.asset.clone() else {
            return Task::ready(Err(OpError::Invalid("no update is waiting".into())));
        };
        if !self.target.install.replaces_itself() {
            return Task::ready(Err(OpError::Invalid(
                "this copy of kagan is updated outside kagan".into(),
            )));
        }
        self.set(
            UpdateState::Downloading {
                version: version.clone(),
            },
            cx,
        );
        let key = self.key.clone();
        let mut target = self.target.clone();
        let runtime = self.runtime.clone();
        let work = runtime.spawn(async move {
            crate::blocking::off_thread(move || {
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
            .await
        });
        cx.spawn(async move |this, cx| {
            let staged = work.await;
            this.update(cx, |this, cx| match staged {
                Ok((target, path)) => {
                    this.target = target;
                    this.staged = Some(path);
                    this.set(
                        UpdateState::Ready {
                            version,
                            notes,
                            notes_markdown,
                            at_quit,
                        },
                        cx,
                    );
                    Ok(())
                }
                Err(error) => {
                    let reason = error.to_string();
                    this.set(
                        UpdateState::Available {
                            version,
                            notes,
                            notes_markdown,
                        },
                        cx,
                    );
                    Err(OpError::Failed(reason))
                }
            })
            .map_err(|_| OpError::Failed("kagan is quitting".into()))?
        })
    }

    /// Puts the downloaded copy in place of this one, and starts it when kagan quits. The
    /// Windows installer runs only after kagan has quit.
    pub fn replace(&mut self, cx: &mut Context<Self>) -> Task<Result<()>> {
        let Some(staged) = self.staged.clone() else {
            return Task::ready(Err(OpError::Invalid("no update is downloaded".into())));
        };
        let target = self.target.clone();
        let runtime = self.runtime.clone();
        let work = runtime.spawn_blocking(move || {
            if target.install == InstallKind::Installer {
                return Ok(());
            }
            target.replace(&staged)
        });
        cx.spawn(async move |this, cx| {
            let replaced = work.await;
            this.update(cx, |this, _| {
                replaced.map_err(|error| OpError::Failed(error.to_string()))?;
                this.staged = None;
                this.restart = true;
                Ok(())
            })
            .map_err(|_| OpError::Failed("kagan is quitting".into()))?
        })
    }

    fn quit(&mut self, _cx: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
        let target = self.target.clone();
        let at_quit = matches!(self.state, UpdateState::Ready { at_quit: true, .. });
        let staged = self.staged.take().filter(|_| at_quit);
        let restart = self.restart;
        let runtime = self.runtime.clone();
        runtime.spawn_blocking(move || {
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

    fn set(&mut self, state: UpdateState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }

    #[cfg(any(test, feature = "test"))]
    pub fn use_state(&mut self, state: UpdateState, target: Target, cx: &mut Context<Self>) {
        self.target = target;
        self.set(state, cx);
    }

    #[cfg(any(test, feature = "test"))]
    pub fn use_source(&mut self, endpoint: String, key: String, target: Target) {
        self.endpoint = endpoint;
        self.key = key;
        self.target = target;
    }
}

pub(crate) async fn run(database: &Database, op: UpdateOp, cx: &mut AsyncApp) -> Result<OpResult> {
    let updater = cx.update(|cx| Updater::global(cx));
    if op == UpdateOp::Check {
        updater.update(cx, Updater::check).await?;
    }
    let automatic = automatic_on(database).await;
    Ok(OpResult::Update(
        updater.read_with(cx, |updater, _| updater.status(automatic)),
    ))
}

async fn automatic_on(database: &Database) -> bool {
    database
        .call(|store| store.setting(kg_domain::prefs::UPDATE_CHECK))
        .await
        .ok()
        .flatten()
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

async fn automatic(
    this: gpui::WeakEntity<Updater>,
    database: Database,
    runtime: Runtime,
    cx: &mut AsyncApp,
) {
    loop {
        let on = automatic_on(&database).await;
        let now = runtime.now();
        let checked = this.update(cx, |this, cx| {
            let due = this
                .checked
                .is_none_or(|checked| now.duration_since(checked) >= DAY);
            (on && due).then(|| this.check(cx))
        });
        match checked {
            Ok(Some(task)) => drop(task.await),
            Ok(None) => {}
            Err(_) => return,
        }
        runtime.timer(TICK).await;
    }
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

// `signature` is the `.sig` file cargo-packager writes: a minisign signature, base64 encoded.
fn verify(bytes: &[u8], signature: &str, key: &str) -> std::result::Result<(), UpdateError> {
    let key = PublicKey::from_base64(key).map_err(|error| UpdateError::Key(error.to_string()))?;
    let text = kg_domain::base64::decode(signature.trim())
        .ok()
        .and_then(|text| String::from_utf8(text).ok())
        .ok_or(UpdateError::Signature)?;
    let signature = Signature::decode(&text).map_err(|_| UpdateError::Signature)?;
    key.verify(bytes, &signature, false)
        .map_err(|_| UpdateError::Mismatch)
}

// HTTPS, or plain HTTP to this machine in test builds only. Everything read is signed.
fn allowed(url: &url::Url) -> bool {
    url.scheme() == "https"
        || (cfg!(any(test, debug_assertions))
            && url.scheme() == "http"
            && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")))
}

fn get(url: &str) -> std::result::Result<Vec<u8>, UpdateError> {
    let parsed = url::Url::parse(url).map_err(|error| UpdateError::Link {
        url: url.to_owned(),
        reason: error.to_string(),
    })?;
    if !allowed(&parsed) {
        return Err(UpdateError::Insecure(url.to_owned()));
    }
    let response = crate::http::get(
        &parsed,
        &crate::http::Request {
            headers: &[],
            method: "GET",
            body: &[],
            timeout: Duration::from_secs(600),
            connect_timeout: Duration::from_secs(15),
            stall_timeout: None,
            limit: LIMIT,
            redirects: crate::http::Redirects::Follow {
                max: 10,
                allowed: Box::new(|url, _| allowed(url)),
            },
            cancel: None,
            proxy: crate::http::Proxy::System,
            resolve: None,
        },
    )
    .map_err(|error| match error {
        crate::http::HttpError::TooBig(_) => UpdateError::TooBig {
            url: url.to_owned(),
        },
        crate::http::HttpError::Body(reason) => UpdateError::Download {
            url: url.to_owned(),
            reason,
        },
        other => UpdateError::Reach {
            url: url.to_owned(),
            reason: other.to_string(),
        },
    })?;
    if !(200..300).contains(&response.status) {
        return Err(UpdateError::Reach {
            url: url.to_owned(),
            reason: format!("HTTP status {}", response.status),
        });
    }
    Ok(response.body)
}

fn manifest(url: &str, key: &str) -> std::result::Result<Manifest, UpdateError> {
    let bytes = get(url)?;
    let signature = get(&format!("{url}.sig"))?;
    verify(&bytes, &String::from_utf8_lossy(&signature), key)
        .map_err(|_| UpdateError::ListSignature)?;
    serde_json::from_slice(&bytes).map_err(|error| UpdateError::List(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_http_loopback_is_test_only() {
        assert!(MANIFEST.starts_with("https://"));
        for loopback in [
            "http://127.0.0.1/update.json",
            "http://[::1]:8080/update.json",
        ] {
            assert_eq!(
                allowed(&url::Url::parse(loopback).unwrap()),
                cfg!(any(test, debug_assertions)),
                "loopback HTTP must stay test-only: {loopback}"
            );
        }
        assert!(!allowed(
            &url::Url::parse("http://example.com/update.json").unwrap()
        ));
    }

    #[cfg(unix)]
    #[test]
    fn update_requests_use_the_system_proxy() {
        let dir = tempfile::tempdir().unwrap();
        let program = crate::http::fake_curl(dir.path(), "reply_body='{}'").unwrap();
        crate::http::with_test_curl(&program, || get("https://example.test/update.json"))
            .expect("an update reply");
        let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
        assert!(!args.lines().any(|arg| arg == "--noproxy"), "{args}");
    }
}
