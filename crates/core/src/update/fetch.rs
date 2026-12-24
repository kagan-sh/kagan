use std::collections::HashMap;
use std::time::Duration;

use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;

pub(super) const MANIFEST: &str =
    "https://github.com/kagan-sh/kagan/releases/latest/download/update.json";

const LIMIT: u64 = 512 * 1024 * 1024;

#[derive(Deserialize)]
pub(super) struct Manifest {
    pub(super) version: String,
    #[serde(default)]
    pub(super) notes_markdown: Option<String>,
    pub(super) platforms: HashMap<String, Asset>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Asset {
    pub(super) url: String,
    pub(super) signature: String,
}

#[derive(Debug, thiserror::Error)]
pub(super) enum UpdateError {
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

pub(super) fn verify(
    bytes: &[u8],
    minisign_base64: &str,
    key: &str,
) -> std::result::Result<(), UpdateError> {
    let key = PublicKey::from_base64(key).map_err(|error| UpdateError::Key(error.to_string()))?;
    let text = kg_domain::base64::decode(minisign_base64.trim())
        .ok()
        .and_then(|text| String::from_utf8(text).ok())
        .ok_or(UpdateError::Signature)?;
    let signature = Signature::decode(&text).map_err(|_| UpdateError::Signature)?;
    key.verify(bytes, &signature, false)
        .map_err(|_| UpdateError::Mismatch)
}

fn https_or_test_loopback(url: &url::Url) -> bool {
    url.scheme() == "https"
        || (cfg!(any(test, debug_assertions))
            && url.scheme() == "http"
            && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")))
}

pub(super) fn get(url: &str) -> std::result::Result<Vec<u8>, UpdateError> {
    let parsed = url::Url::parse(url).map_err(|error| UpdateError::Link {
        url: url.to_owned(),
        reason: error.to_string(),
    })?;
    if !https_or_test_loopback(&parsed) {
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
                allowed: Box::new(|url, _| https_or_test_loopback(url)),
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

pub(super) fn signed_manifest(url: &str, key: &str) -> std::result::Result<Manifest, UpdateError> {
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
                https_or_test_loopback(&url::Url::parse(loopback).unwrap()),
                cfg!(any(test, debug_assertions)),
                "loopback HTTP must stay test-only: {loopback}"
            );
        }
        assert!(!https_or_test_loopback(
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
