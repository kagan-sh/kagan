use std::time::Duration;

use kg_domain::NpmAdapter;
use kg_domain::semver::Version;
use url::Url;

const REGISTRY_LIMIT: u64 = 32 * 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
const REGISTRY_HOST: &str = "registry.npmjs.org";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Candidate {
    pub(super) version: String,
    pub(super) integrity: String,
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

pub(super) fn trusted_tarball(tarball: &str, package: &str) -> bool {
    Url::parse(tarball).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str() == Some(REGISTRY_HOST)
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none_or(|port| port == 443)
            && url.path().starts_with(&format!("/{package}/-/"))
    })
}

pub(super) fn pick_version(
    registry: &[u8],
    adapter: &NpmAdapter,
    broken: &[String],
) -> Option<Candidate> {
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

pub(super) fn fetch_registry(adapter: NpmAdapter) -> Result<Vec<u8>, String> {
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
