use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_shell::{Capabilities, HostError, HostModule};
use serde::Deserialize;
use serde_json::json;

use crate::area::{from_host, to_host, with_app};
use crate::manifest::Grant;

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

pub(crate) const DECLARATIONS: &str = "export function download(url: string, dest: string, options: { sha256: string; maxBytes?: number }): Promise<{ bytes: number; sha256: string; url: string }>;";

pub(crate) fn module(cancel: &Arc<AtomicBool>, grant: &Grant, data: &Path) -> HostModule {
    let grants = grant
        .powers
        .downloads
        .iter()
        .map(|download| {
            gpui_shell::download::DownloadGrant::new(download.host.clone(), download.max_bytes)
        })
        .collect::<Vec<_>>();
    let grants = std::sync::Arc::new(grants);
    let root = data.to_owned();
    let cancel = cancel.clone();
    HostModule::new("kagan/downloads")
        .declarations(DECLARATIONS)
        .async_function("download", move |arguments| {
            let grants = grants.clone();
            let data = root.clone();
            let cancel = cancel.clone();
            let url = arguments.string(0)?.to_owned();
            let dest = dest(arguments.string(1)?)?;
            let options: DownloadOptions = arguments.get(2).map_or_else(
                || Ok(DownloadOptions::default()),
                |value| serde_json::from_value(from_host(value)).map_err(error),
            )?;
            let request = gpui_shell::download::DownloadRequest {
                url,
                dest,
                sha256: digest(&options.sha256)?,
                max_bytes: options.max_bytes,
            };
            let executor = with_app(|cx| cx.background_executor().clone())?;
            let (done, reply) = async_channel::bounded(1);
            executor
                .spawn(async move {
                    let capabilities = Capabilities::new().write_roots([data]);
                    let outcome = gpui_shell::download::stream_to_file(
                        &capabilities,
                        &grants,
                        request,
                        &cancel,
                    )
                    .map_err(|error| HostError::new(error.to_string()))
                    .map(|outcome| {
                        to_host(json!({
                            "bytes": outcome.bytes,
                            "sha256": outcome.sha256,
                            "url": outcome.final_url,
                        }))
                    });
                    let _ = done.send(outcome).await;
                })
                .detach();
            Ok(async move {
                reply
                    .recv()
                    .await
                    .map_err(|_| HostError::new("the plugin was unloaded"))?
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dest_stays_inside_the_data_folder() {
        for bad in ["..", "../x", "/abs", "a\\b", "a\0b", ""] {
            assert!(dest(bad).is_err(), "{bad:?}");
        }
        assert_eq!(dest("a/b.bin").unwrap(), PathBuf::from("a/b.bin"));
    }
}
