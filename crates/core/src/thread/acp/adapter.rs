use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kg_domain::NpmAdapter;
use kg_domain::semver::Version;
use kg_process::pathext;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::host::program::{ProgramEnvironment, locate, search_path};
use crate::runtime::Runtime;

use crate::thread::program::{AdapterRun, ResolveError, resolve_program};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
const REGISTRY_LIMIT: u64 = 32 * 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
const INSTALL_TIMEOUT: Duration = Duration::from_secs(180);
const REGISTRY_HOST: &str = "registry.npmjs.org";

static STATE_LOCK: Mutex<()> = Mutex::new(());
static REFRESHING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct AdapterState {
    #[serde(default)]
    current: Option<String>,
    #[serde(default)]
    lkg: Option<String>,
    #[serde(default)]
    broken: Vec<String>,
    #[serde(default)]
    checked_at_ms: u64,
    #[serde(default)]
    integrity: Option<String>,
}

pub(in crate::thread) struct AdapterLaunch {
    pub(in crate::thread) path: PathBuf,
    pub(in crate::thread) args: Vec<OsString>,
    pub(in crate::thread) version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate {
    version: String,
    integrity: String,
}

struct Refreshing(PathBuf);

impl Drop for Refreshing {
    fn drop(&mut self) {
        kg_process::lock(&REFRESHING).remove(&self.0);
    }
}

fn binary_name(adapter: NpmAdapter) -> &'static str {
    adapter
        .package
        .rsplit('/')
        .next()
        .unwrap_or(adapter.package)
}

fn state_path(data_dir: &Path, stem: &str) -> PathBuf {
    data_dir.join("adapters").join(stem).join("state.json")
}

fn version_dir(data_dir: &Path, stem: &str, version: &str) -> PathBuf {
    data_dir
        .join("adapters")
        .join(stem)
        .join("versions")
        .join(version)
}

fn read_state(data_dir: &Path, stem: &str) -> AdapterState {
    fs::read_to_string(state_path(data_dir, stem))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_state(data_dir: &Path, stem: &str, state: &AdapterState) -> Result<(), String> {
    let path = state_path(data_dir, stem);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let body = serde_json::to_vec_pretty(state).map_err(|error| error.to_string())?;
    let parent = path
        .parent()
        .ok_or_else(|| "state path has no parent".to_owned())?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    file.write_all(&body).map_err(|error| error.to_string())?;
    file.persist(&path)
        .map_err(|error| error.error.to_string())?;
    Ok(())
}

fn broken(state: &AdapterState, version: &str) -> bool {
    state.broken.iter().any(|entry| entry == version)
}

fn preferred_version(state: &AdapterState, adapter: NpmAdapter) -> Option<String> {
    if let Some(current) = state.current.as_deref()
        && adapter.accepts(current)
        && !broken(state, current)
    {
        return Some(current.to_owned());
    }
    if let Some(lkg) = state.lkg.as_deref()
        && adapter.accepts(lkg)
        && !broken(state, lkg)
    {
        return Some(lkg.to_owned());
    }
    None
}

#[cfg(windows)]
fn executable(dir: &Path, binary: &str) -> Option<PathBuf> {
    ["cmd", "exe", "bat"]
        .into_iter()
        .map(|extension| dir.join(format!("{binary}.{extension}")))
        .find(|candidate| candidate.is_file())
}

#[cfg(not(windows))]
fn executable(dir: &Path, binary: &str) -> Option<PathBuf> {
    let direct = dir.join(binary);
    direct.is_file().then_some(direct)
}

fn managed_bin(data_dir: &Path, stem: &str, adapter: NpmAdapter, version: &str) -> Option<PathBuf> {
    let dir = version_dir(data_dir, stem, version);
    executable(&dir.join("node_modules").join(".bin"), binary_name(adapter))
        .or_else(|| executable(&dir, binary_name(adapter)))
}

pub(in crate::thread) fn resolve(
    stem: &str,
    adapter: NpmAdapter,
    environment: Option<&ProgramEnvironment>,
    home: Option<&Path>,
    data_dir: Option<&Path>,
) -> Result<AdapterLaunch, ResolveError> {
    let path = search_path(environment);
    let extensions = pathext();
    if let Some(found) = locate(
        Path::new(binary_name(adapter)),
        path.as_deref(),
        extensions.as_deref(),
        home,
    ) {
        return Ok(AdapterLaunch {
            path: found,
            args: Vec::new(),
            version: None,
        });
    }
    let state = data_dir.map_or_default(|data_dir| read_state(data_dir, stem));
    if let Some(data_dir) = data_dir
        && let Some(version) = preferred_version(&state, adapter)
        && let Some(found) = managed_bin(data_dir, stem, adapter, &version)
    {
        return Ok(AdapterLaunch {
            path: found,
            args: Vec::new(),
            version: Some(version),
        });
    }
    let version = preferred_version(&state, adapter).unwrap_or_else(|| adapter.floor.to_owned());
    let npx = resolve_program("npx", environment, home)?;
    Ok(AdapterLaunch {
        path: npx.path,
        args: vec![
            OsString::from("-y"),
            OsString::from(format!("{}@{version}", adapter.package)),
        ],
        version: Some(version),
    })
}

pub(in crate::thread) fn succeeded(run: &AdapterRun) {
    let (Some(data_dir), Some(version)) = (run.data_dir.as_deref(), run.version.as_deref()) else {
        return;
    };
    let _guard = kg_process::lock(&STATE_LOCK);
    let mut state = read_state(data_dir, &run.stem);
    if state.lkg.as_deref() == Some(version) {
        return;
    }
    state.lkg = Some(version.to_owned());
    if let Err(error) = write_state(data_dir, &run.stem, &state) {
        crate::log::error(format_args!("could not record adapter state: {error}"));
    }
}

pub(in crate::thread) fn failed(run: &AdapterRun) {
    let (Some(data_dir), Some(version)) = (run.data_dir.as_deref(), run.version.as_deref()) else {
        return;
    };
    let adapter = run.adapter;
    if version == adapter.floor {
        return;
    }
    let _guard = kg_process::lock(&STATE_LOCK);
    let mut state = read_state(data_dir, &run.stem);
    if state.lkg.as_deref() == Some(version) || state.current.as_deref() != Some(version) {
        return;
    }
    if !broken(&state, version) {
        state.broken.push(version.to_owned());
    }
    let fallback = state
        .lkg
        .clone()
        .filter(|lkg| adapter.accepts(lkg))
        .unwrap_or_else(|| adapter.floor.to_owned());
    state.current = Some(fallback);
    state.integrity = None;
    if let Err(error) = write_state(data_dir, &run.stem, &state) {
        crate::log::error(format_args!("could not record adapter state: {error}"));
    }
}

fn offline() -> bool {
    std::env::var_os("KG_OFFLINE").is_some_and(|value| !value.is_empty())
}

fn background_disabled() -> bool {
    cfg!(any(test, feature = "test")) || offline()
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

fn due(checked_at_ms: u64, now_ms: u64) -> bool {
    checked_at_ms == 0 || now_ms.saturating_sub(checked_at_ms) >= DAY_MS
}

fn begin_refresh(root: PathBuf) -> Option<Refreshing> {
    let mut active = kg_process::lock(&REFRESHING);
    active.insert(root.clone()).then(|| Refreshing(root))
}

fn deprecated(entry: &serde_json::Value) -> bool {
    match entry.get("deprecated") {
        Some(serde_json::Value::Bool(value)) => *value,
        Some(serde_json::Value::String(value)) => !value.trim().is_empty(),
        Some(serde_json::Value::Null) | None => false,
        Some(_) => true,
    }
}

fn valid_integrity(integrity: &str) -> bool {
    integrity.split_whitespace().any(|part| {
        part.strip_prefix("sha512-").is_some_and(|digest| {
            digest.len() == 88
                && digest.ends_with("==")
                && digest.as_bytes()[..86]
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
        })
    })
}

fn trusted_tarball(tarball: &str, package: &str) -> bool {
    Url::parse(tarball).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str() == Some(REGISTRY_HOST)
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none_or(|port| port == 443)
            && url.path().starts_with(&format!("/{package}/-/"))
    })
}

fn pick_version(registry: &[u8], adapter: &NpmAdapter, broken: &[String]) -> Option<Candidate> {
    let document: serde_json::Value = serde_json::from_slice(registry).ok()?;
    let versions = document.get("versions")?.as_object()?;
    let mut best: Option<(Version, Candidate)> = None;
    for (key, entry) in versions {
        if broken.iter().any(|version| version == key) || !adapter.accepts(key) {
            continue;
        }
        let Ok(version) = Version::parse(key) else {
            continue;
        };
        if deprecated(entry) {
            continue;
        }
        let Some(dist) = entry.get("dist") else {
            continue;
        };
        let Some(integrity) = dist.get("integrity").and_then(|value| value.as_str()) else {
            continue;
        };
        if !valid_integrity(integrity) {
            continue;
        }
        let Some(tarball) = dist.get("tarball").and_then(|value| value.as_str()) else {
            continue;
        };
        if !trusted_tarball(tarball, adapter.package) {
            continue;
        }
        if best.as_ref().is_none_or(|(known, _)| version > *known) {
            best = Some((
                version,
                Candidate {
                    version: key.clone(),
                    integrity: integrity.to_owned(),
                },
            ));
        }
    }
    best.map(|(_, candidate)| candidate)
}

fn fetch_registry(adapter: NpmAdapter) -> Result<Vec<u8>, String> {
    let url = Url::parse(&format!("https://{REGISTRY_HOST}/{}", adapter.package))
        .map_err(|error| error.to_string())?;
    let response = crate::http::get(
        &url,
        &crate::http::Request {
            headers: &[],
            method: "GET",
            body: &[],
            timeout: FETCH_TIMEOUT,
            connect_timeout: Duration::from_secs(10),
            stall_timeout: None,
            limit: REGISTRY_LIMIT,
            redirects: crate::http::Redirects::None,
            cancel: None,
            proxy: crate::http::Proxy::System,
            resolve: None,
        },
    )
    .map_err(|error| error.to_string())?;
    if !(200..300).contains(&response.status) {
        return Err(format!("registry answered {}", response.status));
    }
    Ok(response.body)
}

fn npm_program(environment: Option<&ProgramEnvironment>) -> Option<PathBuf> {
    let path = search_path(environment);
    let extensions = pathext();
    kg_process::find_program(Path::new("npm"), path.as_deref(), extensions.as_deref())
}

fn install(
    prefix: &Path,
    npm: &Path,
    adapter: NpmAdapter,
    version: &str,
    environment: Option<&ProgramEnvironment>,
) -> bool {
    if fs::create_dir_all(prefix).is_err() {
        return false;
    }
    let mut command = Command::new(npm);
    command
        .arg("install")
        .arg("--ignore-scripts")
        .arg("--no-audit")
        .arg("--no-fund")
        .arg("--prefix")
        .arg(prefix)
        .arg(format!("{}@{version}", adapter.package));
    if let Some(path) = search_path(environment) {
        command.env("PATH", path);
    }
    matches!(
        kg_process::capture(command, INSTALL_TIMEOUT, || false),
        Ok(output) if output.code == 0
    )
}

fn save_checked(data_dir: &Path, stem: &str, now_ms: u64) -> Result<(), String> {
    let _guard = kg_process::lock(&STATE_LOCK);
    let mut state = read_state(data_dir, stem);
    state.checked_at_ms = now_ms;
    write_state(data_dir, stem, &state)
}

fn refresh_once(
    data_dir: &Path,
    stem: &str,
    adapter: NpmAdapter,
    environment: Option<&ProgramEnvironment>,
    now_ms: u64,
    fetch: impl FnOnce(NpmAdapter) -> Result<Vec<u8>, String>,
) -> Result<Option<String>, String> {
    let state = read_state(data_dir, stem);
    if !due(state.checked_at_ms, now_ms) {
        return Ok(None);
    }
    let registry = match fetch(adapter) {
        Ok(registry) => registry,
        Err(error) => {
            let _ = save_checked(data_dir, stem, now_ms);
            return Err(error);
        }
    };
    let Some(candidate) = pick_version(&registry, &adapter, &state.broken) else {
        let _guard = kg_process::lock(&STATE_LOCK);
        let mut state = read_state(data_dir, stem);
        state.checked_at_ms = now_ms;
        write_state(data_dir, stem, &state)?;
        return Ok(None);
    };
    if managed_bin(data_dir, stem, adapter, &candidate.version).is_none() {
        install_staged(data_dir, stem, adapter, &candidate.version, environment);
    }
    let _guard = kg_process::lock(&STATE_LOCK);
    let mut state = read_state(data_dir, stem);
    state.current = Some(candidate.version.clone());
    state.integrity = Some(candidate.integrity);
    state.checked_at_ms = now_ms;
    write_state(data_dir, stem, &state)?;
    Ok(Some(candidate.version))
}

fn install_staged(
    data_dir: &Path,
    stem: &str,
    adapter: NpmAdapter,
    version: &str,
    environment: Option<&ProgramEnvironment>,
) {
    let Some(npm) = npm_program(environment) else {
        return;
    };
    let versions = data_dir.join("adapters").join(stem).join("versions");
    if fs::create_dir_all(&versions).is_err() {
        return;
    }
    let Ok(staging) = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(&versions)
    else {
        return;
    };
    let staged = staging.path();
    if !install(staged, &npm, adapter, version, environment) {
        return;
    }
    let bin = executable(
        &staged.join("node_modules").join(".bin"),
        binary_name(adapter),
    )
    .or_else(|| executable(staged, binary_name(adapter)));
    if bin.is_none() {
        return;
    }
    let final_dir = version_dir(data_dir, stem, version);
    let staged = staging.keep();
    if fs::rename(&staged, &final_dir).is_err() {
        let _ = fs::remove_dir_all(&staged);
    }
}

pub(in crate::thread) fn schedule(
    run: &AdapterRun,
    environment: Option<&ProgramEnvironment>,
    runtime: &Runtime,
) {
    if background_disabled() {
        return;
    }
    let Some(data_dir) = run.data_dir.clone() else {
        return;
    };
    let root = data_dir.join("adapters").join(&run.stem);
    if !due(read_state(&data_dir, &run.stem).checked_at_ms, now_ms()) {
        return;
    }
    let Some(guard) = begin_refresh(root) else {
        return;
    };
    let stem = run.stem.clone();
    let adapter = run.adapter;
    let environment = environment.cloned();
    runtime
        .spawn_blocking(move || {
            let _guard = guard;
            if let Err(error) = refresh_once(
                &data_dir,
                &stem,
                adapter,
                environment.as_ref(),
                now_ms(),
                fetch_registry,
            ) {
                crate::log::error(format_args!("adapter update check failed: {error}"));
            }
        })
        .detach();
}

#[cfg(test)]
#[path = "adapter_test.rs"]
mod tests;
