use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use kg_core::http::{self, Redirects, Request as HttpRequest};
use kg_script::HostModules;
use url::Url;

use super::net;
use crate::area::bytes_from_items;
use crate::downloads::{Network, http_error};
use crate::host::Bridge;
use crate::manifest::fetch::{LocalHost, local_host};
use crate::manifest::{Fetch, FetchKind};
use crate::module::{HostArguments, HostError, HostValue};

const MAX_BODY_BYTES: u64 = 8 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;

struct Request {
    url: Url,
    method: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

pub(crate) fn install(
    modules: HostModules,
    bridge: &Bridge,
    grants: &[Fetch],
    network: &Arc<Network>,
) -> HostModules {
    let grants = Arc::new(grants.to_vec());
    let bridge = bridge.clone();
    let network = network.clone();
    modules.global_async_function("fetch", move |args, call| {
        let request = parse_request(&args)?;
        let grants = grants.clone();
        let bridge = bridge.clone();
        let network = network.clone();
        bridge.resolve_response(call, async move {
            let _slot = network.acquire().await;
            execute(&grants, &request, network.cancel())
        });
        Ok(())
    })
}

fn parse_request(args: &HostArguments) -> Result<Request, HostError> {
    let url = args.string(0)?;
    let url =
        Url::parse(url).map_err(|error| HostError::new(format!("invalid fetch URL: {error}")))?;
    let options = args.get(1).filter(|value| !value.is_null());
    let mut method = "GET".to_owned();
    let mut headers = Vec::new();
    let mut body = Vec::new();
    if let Some(options) = options {
        let HostValue::Object(fields) = options else {
            return Err(HostError::new(
                "fetch(url, options) expects an object with method, headers and/or body",
            ));
        };
        for (key, _) in fields {
            if !matches!(key.as_str(), "method" | "headers" | "body") {
                return Err(HostError::new(format!(
                    "unknown option `{key}` for fetch(url, options); expected method, headers or body"
                )));
            }
        }
        if let Some((_, value)) = fields.iter().find(|(key, _)| key == "method") {
            let text = value
                .as_str()
                .ok_or_else(|| HostError::new("fetch(url, options).method expects a string"))?;
            let upper = text.to_ascii_uppercase();
            if upper.is_empty()
                || !upper.bytes().all(|byte| {
                    byte.is_ascii_uppercase()
                        || byte.is_ascii_digit()
                        || matches!(
                            byte,
                            b'!' | b'#'
                                | b'$'
                                | b'%'
                                | b'&'
                                | b'\''
                                | b'*'
                                | b'+'
                                | b'-'
                                | b'.'
                                | b'^'
                                | b'_'
                                | b'`'
                                | b'|'
                                | b'~'
                        )
                })
            {
                return Err(HostError::new(format!(
                    "fetch(url, options).method `{text}` is not an HTTP method"
                )));
            }
            method = upper;
        }
        if let Some((_, value)) = fields.iter().find(|(key, _)| key == "headers") {
            headers = parse_headers(value)?;
        }
        if let Some((_, value)) = fields.iter().find(|(key, _)| key == "body") {
            body = parse_body(value)?;
        }
    }
    Ok(Request {
        url,
        method,
        headers,
        body,
    })
}

fn parse_headers(value: &HostValue) -> Result<Vec<(String, String)>, HostError> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let HostValue::Object(fields) = value else {
        return Err(HostError::new(
            "fetch(url, options).headers expects a plain object of string values",
        ));
    };
    let mut headers = Vec::new();
    for (name, value) in fields {
        if prohibited_header(name) {
            return Err(HostError::new(format!(
                "fetch(url, options).headers may not set `{name}`"
            )));
        }
        let Some(value) = value.as_str() else {
            return Err(HostError::new(
                "fetch(url, options).headers expects string header values",
            ));
        };
        headers.push((name.clone(), value.to_owned()));
    }
    Ok(headers)
}

fn prohibited_header(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "host"
            | "content-length"
            | "connection"
            | "expect"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
    )
}

fn parse_body(value: &HostValue) -> Result<Vec<u8>, HostError> {
    let bytes = match value {
        HostValue::Null => return Ok(Vec::new()),
        HostValue::Str(text) => text.as_bytes().to_vec(),
        HostValue::Bytes(bytes) => bytes.clone(),
        HostValue::Array(items) => bytes_from_items(
            items,
            "fetch body bytes must be whole numbers from 0 to 255",
        )?,
        _ => {
            return Err(HostError::new(
                "fetch(url, options).body expects a string or Uint8Array",
            ));
        }
    };
    if bytes.len() as u64 > MAX_BODY_BYTES {
        return Err(HostError::new(format!(
            "fetch request body exceeded the {MAX_BODY_BYTES} byte limit"
        )));
    }
    Ok(bytes)
}

fn authorize(grants: &[Fetch], url: &Url, method: &str) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(format!("fetch URL {url} must be HTTP or HTTPS"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("fetch URL must not carry userinfo".into());
    }
    let host = url.host_str().unwrap_or_default();
    if matches!(local_host(host), Some(LocalHost::IpLiteral))
        && !host.eq_ignore_ascii_case("127.0.0.1")
    {
        return Err(format!("fetch URL {url} names an IP literal"));
    }
    if grants.iter().any(|grant| grant.allows(url, method)) {
        Ok(())
    } else {
        Err(format!("HTTP request {method} {url} is not granted"))
    }
}

fn execute(
    grants: &[Fetch],
    request: &Request,
    cancel: &AtomicBool,
) -> Result<kg_script::Response, HostError> {
    if cancel.load(Ordering::Acquire) {
        return Err(HostError::new("fetch cancelled").with_kind("cancelled"));
    }
    authorize(grants, &request.url, &request.method).map_err(HostError::new)?;
    let resolve = |url: &Url| {
        let kind = grants
            .iter()
            .find_map(|grant| grant.target(url))
            .ok_or_else(|| format!("fetch URL {url} is not granted"))?;
        let policy = match kind {
            FetchKind::Loopback { .. } => net::Policy::Loopback,
            FetchKind::Remote => net::Policy::Public,
        };
        net::check(url, policy)
    };
    let header_refs: Vec<(&str, &str)> = request
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let redirect_grants = grants.to_vec();
    let response = http::get(
        &request.url,
        &HttpRequest {
            headers: &header_refs,
            method: &request.method,
            body: &request.body,
            timeout: Duration::from_secs(30),
            connect_timeout: Duration::from_secs(10),
            stall_timeout: None,
            limit: MAX_BODY_BYTES,
            redirects: Redirects::Follow {
                max: MAX_REDIRECTS,
                allowed: Box::new(move |url, method| {
                    authorize(&redirect_grants, url, method).is_ok()
                }),
            },
            cancel: Some(cancel),
            proxy: http::Proxy::Refuse,
            resolve: Some(&resolve),
        },
    )
    .map_err(|error| {
        http_error(error, "fetch", |limit| {
            format!("fetch reply is over the {limit} byte limit")
        })
    })?;
    let mut answer = kg_script::Response::new(response.status, response.url, response.body);
    for (name, value) in response.headers {
        answer = answer.header(name, value);
    }
    Ok(answer)
}

#[cfg(test)]
#[path = "fetch_test.rs"]
mod fetch_test;
