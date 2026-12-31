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
    #[cfg(feature = "desktop")]
    #[error("{0}")]
    Step(String),
}

fn signature(minisign_base64: &str) -> Result<Signature, UpdateError> {
    let text = kg_domain::base64::decode(minisign_base64.trim())
        .ok()
        .and_then(|text| String::from_utf8(text).ok())
        .ok_or(UpdateError::Signature)?;
    Signature::decode(&text).map_err(|_| UpdateError::Signature)
}

pub(super) fn verify(bytes: &[u8], minisign_base64: &str, key: &str) -> Result<(), UpdateError> {
    let key = PublicKey::from_base64(key).map_err(|error| UpdateError::Key(error.to_string()))?;
    let signature = signature(minisign_base64)?;
    key.verify(bytes, &signature, false)
        .map_err(|_| UpdateError::Mismatch)
}

fn https_or_test_loopback(url: &url::Url) -> bool {
    url.scheme() == "https"
        || (cfg!(any(test, debug_assertions))
            && url.scheme() == "http"
            && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")))
}

fn checked_url(url: &str) -> Result<url::Url, UpdateError> {
    let parsed = url::Url::parse(url).map_err(|error| UpdateError::Link {
        url: url.to_owned(),
        reason: error.to_string(),
    })?;
    if !https_or_test_loopback(&parsed) {
        return Err(UpdateError::Insecure(url.to_owned()));
    }
    Ok(parsed)
}

fn request() -> kg_plugins::http::Request<'static> {
    kg_plugins::http::Request {
        headers: &[],
        method: "GET",
        body: &[],
        timeout: Duration::from_secs(600),
        connect_timeout: Duration::from_secs(15),
        stall_timeout: None,
        limit: LIMIT,
        redirects: kg_plugins::http::Redirects::Follow {
            max: 10,
            allowed: Box::new(|url, _| https_or_test_loopback(url)),
        },
        cancel: None,
        proxy: kg_plugins::http::Proxy::System,
        resolve: None,
    }
}

pub(super) fn get(url: &str) -> Result<Vec<u8>, UpdateError> {
    let parsed = checked_url(url)?;
    let response = kg_plugins::http::get(&parsed, &request()).map_err(|error| match error {
        kg_plugins::http::HttpError::TooBig(_) => UpdateError::TooBig {
            url: url.to_owned(),
        },
        kg_plugins::http::HttpError::Body(reason) => UpdateError::Download {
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

#[cfg(feature = "desktop")]
pub(super) fn verified_download(
    url: &str,
    minisign_base64: &str,
    key: &str,
    mut sink: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), UpdateError> {
    let key = PublicKey::from_base64(key).map_err(|error| UpdateError::Key(error.to_string()))?;
    let signature = signature(minisign_base64)?;
    let mut verifier = key
        .verify_stream(&signature)
        .map_err(|_| UpdateError::Mismatch)?;
    let parsed = checked_url(url)?;
    kg_plugins::http::download(&parsed, &request(), None, |chunk| {
        verifier.update(chunk);
        sink(chunk)
    })
    .map_err(|error| match error {
        kg_plugins::http::HttpError::TooBig(_) => UpdateError::TooBig {
            url: url.to_owned(),
        },
        kg_plugins::http::HttpError::Status(status) => UpdateError::Reach {
            url: url.to_owned(),
            reason: format!("HTTP status {status}"),
        },
        kg_plugins::http::HttpError::Body(reason) | kg_plugins::http::HttpError::Sink(reason) => {
            UpdateError::Download {
                url: url.to_owned(),
                reason,
            }
        }
        other => UpdateError::Reach {
            url: url.to_owned(),
            reason: other.to_string(),
        },
    })?;
    verifier.finalize().map_err(|_| UpdateError::Mismatch)
}

pub(super) fn signed_manifest(url: &str, key: &str) -> Result<Manifest, UpdateError> {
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

    #[test]
    fn update_requests_use_the_system_proxy() {
        assert!(matches!(request().proxy, kg_plugins::http::Proxy::System));
    }

    #[test]
    fn a_verified_download_streams_to_the_sink() {
        let reply = kg_plugins::http::TestReply {
            status: 200,
            headers: Vec::new(),
            body: b"payload".to_vec(),
        };
        let pair = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
            .unwrap();
        let signed = b"payload";
        let signature = minisign::sign(None, &pair.sk, signed.as_slice(), None, None).unwrap();
        let signature = kg_domain::base64::encode(signature.to_string().as_bytes());
        let mut written = Vec::new();
        kg_plugins::http::with_test_responder(
            move |_| Ok(reply.clone()),
            || {
                verified_download(
                    "https://example.test/update.tgz",
                    &signature,
                    &pair.pk.to_base64(),
                    |chunk| {
                        written.extend_from_slice(chunk);
                        Ok(())
                    },
                )
            },
        )
        .unwrap();
        assert_eq!(written, signed);
    }
}
