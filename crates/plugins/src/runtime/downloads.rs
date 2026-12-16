use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use cap_std::fs::OpenOptions;
use kg_core::http::{self, HttpError, Redirects, Request as HttpRequest};
use kg_domain::PluginId;
use serde::Deserialize;
use serde_json::json;
use url::Url;

use crate::area::{from_host, to_host};
use crate::files::{self, Root};
use crate::manifest::Grant;
use crate::manifest::{Download, is_ip_literal};
use crate::module::{HostError, HostModule, HostValue};

pub(crate) const HARD_MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;
static NEXT: AtomicU64 = AtomicU64::new(1);

pub(crate) struct Downloads {
    cancel: Arc<AtomicBool>,
}

impl Default for Downloads {
    fn default() -> Self {
        Self {
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Downloads {
    pub(crate) fn shared(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    pub(crate) fn close(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

impl Drop for Downloads {
    fn drop(&mut self) {
        self.close();
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DownloadOptions {
    sha256: String,
    max_bytes: Option<u64>,
}

fn digest(text: &str) -> Result<[u8; 32], HostError> {
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(HostError::new("download sha256 must be 64 hex characters"));
    }
    let mut out = [0u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&text[2 * index..2 * index + 2], 16)
            .map_err(|_| HostError::new("download sha256 must be 64 hex characters"))?;
    }
    Ok(out)
}

fn dest(path: &str) -> Result<PathBuf, HostError> {
    let refused = || {
        HostError::new(format!(
            "download destination {path:?} must be a relative path inside the plugin's data folder"
        ))
    };
    if path.is_empty() || path.contains('\0') || path.contains('\\') {
        return Err(refused());
    }
    let mut relative = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => relative.push(part),
            _ => return Err(refused()),
        }
    }
    (!relative.as_os_str().is_empty())
        .then_some(relative)
        .ok_or_else(refused)
}

fn error(error: impl std::fmt::Display) -> HostError {
    HostError::new(error.to_string())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

pub(crate) const DECLARATIONS: &str = "export function download(url: string, dest: string, options: { sha256: string; maxBytes?: number }): Promise<{ bytes: number; sha256: string; url: string }>;";

pub(crate) fn module(
    cancel: &Arc<AtomicBool>,
    grant: &Grant,
    data: &Path,
    id: &PluginId,
    secrets: &crate::secret::Store,
) -> HostModule {
    let grants = grant.powers.downloads.clone();
    let root = match files::hold(data) {
        Ok(root) => root,
        Err(error) => {
            secrets.note(id, crate::log::Level::Error, &error.to_string());
            return HostModule::new("kagan/downloads").declarations(DECLARATIONS);
        }
    };
    let root = Arc::new(root);
    let cancel = cancel.clone();
    HostModule::new("kagan/downloads")
        .declarations(DECLARATIONS)
        .async_function("download", move |arguments| {
            let grants = grants.clone();
            let root = root.clone();
            let cancel = cancel.clone();
            let url = arguments.string(0)?.to_owned();
            let relative = dest(arguments.string(1)?)?;
            let options: DownloadOptions = arguments.get(2).map_or_else(
                || Ok(DownloadOptions::default()),
                |value| serde_json::from_value(from_host(value)).map_err(error),
            )?;
            let expected = digest(&options.sha256)?;
            let parsed = Url::parse(&url)
                .map_err(|error| HostError::new(format!("invalid download URL: {error}")))?;
            let limit = request_limit(&parsed, &grants, options.max_bytes)?;
            Ok(async move {
                execute(
                    root.as_ref(),
                    &grants,
                    &parsed,
                    &relative,
                    expected,
                    limit,
                    &cancel,
                )
            })
        })
}

fn request_limit(url: &Url, grants: &[Download], max_bytes: Option<u64>) -> Result<u64, HostError> {
    let grant = authorize(url, grants)?;
    if max_bytes == Some(0) {
        return Err(HostError::new("download maxBytes must be at least 1 byte"));
    }
    if max_bytes.is_some_and(|asked| asked > HARD_MAX_DOWNLOAD_BYTES) {
        return Err(HostError::new(format!(
            "download request exceeds the {HARD_MAX_DOWNLOAD_BYTES} byte hard cap"
        )));
    }
    let limit = max_bytes.map_or(grant, |asked| asked.min(grant));
    if limit == 0 {
        return Err(HostError::new(
            "download byte limit must be at least 1 byte",
        ));
    }
    Ok(limit)
}

fn authorize(url: &Url, grants: &[Download]) -> Result<u64, HostError> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err(HostError::new("download URL must not carry userinfo"));
    }
    let host = url
        .host_str()
        .ok_or_else(|| HostError::new(format!("download URL {url} has no host")))?;
    let Some(grant) = grants
        .iter()
        .find(|grant| grant.host.eq_ignore_ascii_case(host))
    else {
        return Err(HostError::new(format!(
            "download host {host} is not granted"
        )));
    };
    if grant.max_bytes > HARD_MAX_DOWNLOAD_BYTES {
        return Err(HostError::new(format!(
            "download grant for {host} exceeds the {HARD_MAX_DOWNLOAD_BYTES} byte hard cap"
        )));
    }
    if url.scheme() != "https" {
        return Err(HostError::new(format!("download URL {url} must be HTTPS")));
    }
    if url.port_or_known_default() != Some(443) {
        return Err(HostError::new(format!(
            "download URL {url} must be port 443"
        )));
    }
    if is_ip_literal(host) {
        return Err(HostError::new(format!(
            "download URL {url} names an IP literal"
        )));
    }
    if host.eq_ignore_ascii_case("localhost") || host.ends_with(".localhost") {
        return Err(HostError::new(format!(
            "download URL {url} names this computer"
        )));
    }
    Ok(grant.max_bytes)
}

fn execute(
    root: &Root,
    grants: &[Download],
    url: &Url,
    relative: &Path,
    expected: [u8; 32],
    limit: u64,
    cancel: &Arc<AtomicBool>,
) -> Result<HostValue, HostError> {
    let parent = relative
        .parent()
        .unwrap_or_else(|| Path::new(""))
        .to_path_buf();
    if !parent.as_os_str().is_empty() {
        root.dir
            .create_dir_all(&parent)
            .map_err(|cause| error(format!("cannot create the download folder: {cause}")))?;
    }
    let name = relative
        .file_name()
        .ok_or_else(|| HostError::new("download destination needs a file name"))?
        .to_string_lossy()
        .into_owned();
    let temp = parent.join(format!(
        ".{name}.part-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = root.dir.remove_file(&temp);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    let file = root
        .dir
        .open_with(&temp, &options)
        .map_err(|cause| HostError::new(format!("cannot create the download file: {cause}")))?;
    let mut file = file.into_std();
    let allowed_grants = grants.to_vec();
    let cap_grants = grants.to_vec();
    let response = {
        let mut sink = |chunk: &[u8]| -> Result<(), String> {
            use std::io::Write as _;
            file.write_all(chunk).map_err(|cause| cause.to_string())
        };
        let request = HttpRequest {
            headers: &[],
            method: "GET",
            body: &[],
            timeout: Duration::from_secs(600),
            connect_timeout: Duration::from_secs(30),
            stall_timeout: Some(Duration::from_secs(60)),
            limit,
            redirects: Redirects::Follow {
                max: MAX_REDIRECTS,
                allowed: Box::new(move |url, _| authorize(url, &allowed_grants).is_ok()),
                limit: Some(Box::new(move |url| {
                    authorize(url, &cap_grants).map_err(|error| error.to_string())
                })),
            },
            cancel: None,
        };
        http::download(url, &request, cancel, &mut sink)
    };
    let outcome = match response {
        Ok(outcome) => outcome,
        Err(error) => {
            drop(file);
            let _ = root.dir.remove_file(&temp);
            return Err(match error {
                HttpError::Cancelled => HostError::new("download cancelled"),
                HttpError::TooBig(limit) => {
                    HostError::new(format!("download body exceeded the {limit} byte limit"))
                }
                other => HostError::new(other.to_string()),
            });
        }
    };
    drop(file);
    if outcome.sha256 != hex(&expected) {
        let _ = root.dir.remove_file(&temp);
        return Err(HostError::new("download body does not match its SHA-256"));
    }
    if let Err(error) = root.dir.rename(&temp, &root.dir, relative) {
        let _ = root.dir.remove_file(&temp);
        return Err(HostError::new(format!("cannot save the download: {error}")));
    }
    Ok(to_host(json!({
        "bytes": outcome.bytes,
        "sha256": outcome.sha256,
        "url": outcome.url,
    })))
}

#[cfg(test)]
#[path = "downloads_test.rs"]
mod downloads_test;
