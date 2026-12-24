use std::path::{Path, PathBuf};
use std::time::Duration;

use kg_domain::{UsageAccount, UsageProvider, UsageStatus, UsageWindow};
use rusqlite::{Connection, OpenFlags, OptionalExtension as _};
use serde_json::Value;
use url::Url;

use super::answer::{Answer, as_text, as_time, error, plain};
use super::http::{self, Refused};

pub(super) const HOST: &str = "opencode.ai";
pub(super) const BASE: &str = "https://opencode.ai";
const ACCOUNT_PATH: &str = "/inference/go/v1/usage";
const KEY_PATH: &str = "/zen/go/v1/usage";
const TIMEOUT: Duration = Duration::from_secs(15);
const BUSY_TIMEOUT: Duration = Duration::from_millis(250);
const PLAN: &str = "Go";
const MIGRATION: &str = "20260805200742_import_legacy_credentials";
const UNREADABLE: &str = "Could not read the OpenCode sign-in.";
const BAD_REPLY: &str = "OpenCode sent a reply kagan could not read.";
const OFFICIAL: &str = "https://opencode.ai/console";

#[derive(Clone)]
pub(super) struct Source {
    pub(super) data: Option<PathBuf>,
    pub(super) url: String,
    pub(super) timeout: Duration,
}

impl Source {
    pub(super) fn live() -> Self {
        Self {
            data: data_dir(),
            url: base_url(),
            timeout: TIMEOUT,
        }
    }

    pub(super) fn dead() -> Self {
        Self {
            data: None,
            url: "https://127.0.0.1:1".to_owned(),
            timeout: TIMEOUT,
        }
    }
}

fn base_url() -> String {
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("KG_USAGE_OPENCODE_URL") {
        return url;
    }
    BASE.to_owned()
}

fn data_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            crate::host::program::user_home().map(|home| home.join(".local").join("share"))
        })?;
    Some(base.join("opencode"))
}

struct Credential {
    token: String,
    email: Option<String>,
    org: Option<String>,
    expires: Option<i64>,
}

pub(super) fn read(source: &Source, now: i64) -> Option<Answer> {
    let data = source.data.as_deref()?;
    let credential = match signed_in(data) {
        Ok(Some(credential)) => credential,
        Ok(None) => return None,
        Err(message) => {
            return Some(plain(UsageProvider::OpenCode, error(message), now));
        }
    };
    let login = Login::new(credential);
    if login.expired(now) {
        return Some(login.answer(Vec::new(), UsageStatus::Expired, now, false));
    }
    Some(match fetch(&login, source) {
        Ok(body) => match parse(&body) {
            Ok(windows) => login.answer(windows, UsageStatus::Ok, now, false),
            Err(message) => login.answer(Vec::new(), error(message), now, false),
        },
        Err(Refused::Status(status)) => login.answer(Vec::new(), status, now, false),
        Err(Refused::Forbidden(_)) => login.answer(Vec::new(), UsageStatus::NoLimits, now, false),
        Err(Refused::Busy(status)) => login.answer(Vec::new(), status, now, true),
    })
}

fn signed_in(data: &Path) -> Result<Option<Credential>, &'static str> {
    let database = data.join("opencode.db");
    match std::fs::metadata(&database) {
        Ok(_) => {}
        Err(failure) if failure.kind() == std::io::ErrorKind::NotFound => {
            return auth_file(data);
        }
        Err(_) => return Err(UNREADABLE),
    }
    let connection = Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|connection| {
            connection.busy_timeout(BUSY_TIMEOUT)?;
            Ok(connection)
        })
        .map_err(|_| UNREADABLE)?;
    if open_code_2(&connection).map_err(|_| UNREADABLE)? {
        stored(&connection).map_err(|_| UNREADABLE)
    } else {
        match legacy(&connection).map_err(|_| UNREADABLE)? {
            Some(credential) => Ok(Some(credential)),
            None => auth_file(data),
        }
    }
}

fn has_table(connection: &Connection, name: &str) -> rusqlite::Result<bool> {
    connection
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [name],
            |_| Ok(()),
        )
        .optional()
        .map(|row| row.is_some())
}

fn open_code_2(connection: &Connection) -> rusqlite::Result<bool> {
    if !has_table(connection, "migration")? {
        return Ok(false);
    }
    connection
        .query_row("SELECT 1 FROM migration WHERE id = ?1", [MIGRATION], |_| {
            Ok(())
        })
        .optional()
        .map(|row| row.is_some())
}

fn stored(connection: &Connection) -> rusqlite::Result<Option<Credential>> {
    if !has_table(connection, "credential")? {
        return Ok(None);
    }
    for provider in ["opencode-go", "opencode"] {
        let value: Option<String> = connection
            .query_row(
                "SELECT value FROM credential WHERE integration_id = ?1 \
                 ORDER BY active DESC, time_created DESC, id DESC LIMIT 1",
                [provider],
                |row| row.get(0),
            )
            .optional()?;
        let Some(value) = value else {
            continue;
        };
        let parsed = serde_json::from_str::<Value>(&value).map_err(|failure| {
            rusqlite::Error::FromSqlConversionFailure(
                0,
                rusqlite::types::Type::Text,
                Box::new(failure),
            )
        })?;
        if let Some(credential) = from_stored(&parsed) {
            return Ok(Some(credential));
        }
    }
    Ok(None)
}

fn from_stored(value: &Value) -> Option<Credential> {
    match value.get("type")?.as_str()? {
        "key" => Some(Credential {
            token: value.get("key").and_then(as_text)?,
            email: None,
            org: None,
            expires: None,
        }),
        "oauth" => {
            if value.get("methodID")?.as_str()? != "device" {
                return None;
            }
            let metadata = value.get("metadata")?;
            let server = metadata
                .get("server")
                .and_then(Value::as_str)
                .unwrap_or(OFFICIAL);
            if !official(server) {
                return None;
            }
            metadata.get("accountID").and_then(as_text)?;
            let expires = value.get("expires")?.as_i64()?;
            if expires < 0 {
                return None;
            }
            Some(Credential {
                token: value.get("access").and_then(as_text)?,
                email: metadata.get("email").and_then(as_text),
                org: Some(metadata.get("orgID").and_then(as_text)?),
                expires: Some(expires),
            })
        }
        _ => None,
    }
}

fn legacy(connection: &Connection) -> rusqlite::Result<Option<Credential>> {
    if !has_table(connection, "account")? || !has_table(connection, "account_state")? {
        return Ok(None);
    }
    let row = connection
        .query_row(
            "SELECT a.email, a.url, a.access_token, a.token_expiry, s.active_org_id \
             FROM account a JOIN account_state s ON s.active_account_id = a.id \
             WHERE s.id = 1",
            [],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<i64>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                ))
            },
        )
        .optional()?;
    let Some((email, url, token, expires, org)) = row else {
        return Ok(None);
    };
    if !official(&url) || token.is_empty() || expires.is_some_and(|at| at < 0) {
        return Ok(None);
    }
    let Some(org) = org.filter(|org| !org.is_empty()) else {
        return Ok(None);
    };
    Ok(Some(Credential {
        token,
        email: email.filter(|email| !email.is_empty()),
        org: Some(org),
        expires,
    }))
}

fn auth_file(data: &Path) -> Result<Option<Credential>, &'static str> {
    let path = data.join("auth.json");
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(failure) if failure.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(UNREADABLE),
    };
    let Ok(file) = serde_json::from_str::<Value>(&text) else {
        return Err(UNREADABLE);
    };
    if !file.is_object() {
        return Err(UNREADABLE);
    }
    for provider in ["opencode-go", "opencode"] {
        let entry = file.get(provider);
        if entry
            .and_then(|value| value.get("type"))
            .and_then(Value::as_str)
            != Some("api")
        {
            continue;
        }
        if let Some(token) = entry.and_then(|value| value.get("key")).and_then(as_text) {
            return Ok(Some(Credential {
                token,
                email: None,
                org: None,
                expires: None,
            }));
        }
    }
    Ok(None)
}

fn official(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    url.scheme() == "https"
        && url.host_str() == Some(HOST)
        && url.port_or_known_default() == Some(443)
        && matches!(url.path(), "/" | "/console" | "/console/")
}

struct Login {
    token: String,
    email: Option<String>,
    org: Option<String>,
    expires: Option<i64>,
}

impl Login {
    fn new(credential: Credential) -> Self {
        Self {
            token: credential.token,
            email: credential.email,
            org: credential.org,
            expires: credential.expires,
        }
    }

    fn expired(&self, now: i64) -> bool {
        self.expires
            .is_some_and(|expires| expires <= now.saturating_mul(1000))
    }

    fn answer(
        &self,
        windows: Vec<UsageWindow>,
        status: UsageStatus,
        now: i64,
        busy: bool,
    ) -> Answer {
        Answer {
            account: UsageAccount {
                provider: UsageProvider::OpenCode,
                email: self.email.clone(),
                plan: Some(PLAN.to_owned()),
                windows,
                status,
                fetched_at: Some(now),
            },
            busy,
        }
    }
}

fn fetch(login: &Login, source: &Source) -> Result<Vec<u8>, Refused> {
    let path = if login.org.is_some() {
        ACCOUNT_PATH
    } else {
        KEY_PATH
    };
    let url = format!("{}{path}", source.url.trim_end_matches('/'));
    let headers: Vec<(&str, &str)> = login
        .org
        .as_deref()
        .map(|org| ("x-opencode-org-id", org))
        .into_iter()
        .collect();
    http::get(
        "OpenCode",
        &url,
        HOST,
        &login.token,
        &headers,
        source.timeout,
    )
}

fn parse(body: &[u8]) -> Result<Vec<UsageWindow>, &'static str> {
    let Ok(reply) = serde_json::from_slice::<Value>(body) else {
        return Err(BAD_REPLY);
    };
    let usage = reply.get("usage").ok_or(BAD_REPLY)?;
    [("rolling", "5h"), ("weekly", "7d"), ("monthly", "month")]
        .into_iter()
        .map(|(key, label)| {
            usage
                .get(key)
                .and_then(|value| window(value, label))
                .ok_or(BAD_REPLY)
        })
        .collect()
}

fn window(value: &Value, label: &str) -> Option<UsageWindow> {
    let status = value.get("status")?.as_str()?;
    if !matches!(status, "ok" | "rate-limited") {
        return None;
    }
    let percent = value.get("percent")?.as_f64()?;
    let resets_at = value.get("resetsAt").and_then(as_time)?;
    Some(UsageWindow {
        label: label.to_owned(),
        percent: percent.clamp(0.0, 100.0),
        resets_at: Some(resets_at),
    })
}

#[cfg(test)]
#[path = "opencode_test.rs"]
mod opencode_test;
