use std::time::Duration;

use kg_domain::UsageStatus;
use url::Url;

use super::error;

const LIMIT: u64 = 1024 * 1024;

pub(super) enum Refused {
    Status(UsageStatus),
    Busy(UsageStatus),
}

#[cfg(test)]
pub(super) fn allowed(url: &str, host: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    allowed_url(&url, host)
}

fn allowed_url(url: &Url, host: &str) -> bool {
    match url.scheme() {
        "https" => url.host_str() == Some(host),
        "http" => {
            cfg!(any(test, debug_assertions))
                && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        }
        _ => false,
    }
}

pub(super) fn get(
    provider: &str,
    url: &str,
    host: &str,
    token: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<Vec<u8>, Refused> {
    let Ok(parsed) = Url::parse(url) else {
        return Err(Refused::Status(error(
            "Usage is only sent to the provider.",
        )));
    };
    if !allowed_url(&parsed, host) {
        return Err(Refused::Status(error(
            "Usage is only sent to the provider.",
        )));
    }
    let bearer = format!("Bearer {token}");
    let mut all = Vec::with_capacity(headers.len() + 1);
    all.push(("Authorization", bearer.as_str()));
    all.extend_from_slice(headers);
    let response = crate::http::get(
        &parsed,
        &crate::http::Request {
            headers: &all,
            method: "GET",
            body: &[],
            timeout,
            connect_timeout: timeout,
            stall_timeout: None,
            limit: LIMIT,
            redirects: crate::http::Redirects::None,
            cancel: None,
        },
    )
    .map_err(|failure| match failure {
        crate::http::HttpError::TooBig(_) => {
            Refused::Status(error(&format!("{provider}'s reply is too large.")))
        }
        crate::http::HttpError::Body(_) => {
            Refused::Status(error(&format!("{provider}'s reply stopped early.")))
        }
        _ => Refused::Status(error(&format!("Could not reach {provider}."))),
    })?;
    let status = response.status;
    if status == 401 {
        return Err(Refused::Status(UsageStatus::Expired));
    }
    if status == 429 || (500..600).contains(&status) {
        return Err(Refused::Busy(error(&format!(
            "{provider} answered {status}."
        ))));
    }
    if !(200..300).contains(&status) {
        return Err(Refused::Status(error(&format!(
            "{provider} answered {status}."
        ))));
    }
    if response.body.len() as u64 > LIMIT {
        return Err(Refused::Status(error(&format!(
            "{provider}'s reply is too large."
        ))));
    }
    Ok(response.body)
}
