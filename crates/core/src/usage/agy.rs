// Antigravity's usage, asked of the installed `agy` CLI with `agy usage --json`. kagan never reads
// Antigravity's sign-in or token. When `agy` is not installed, no account is shown.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use kg_domain::{UsageAccount, UsageProvider, UsageStatus, UsageWindow};
use serde_json::Value;

use super::{Answer, as_text, as_time, error, plain};

const PROGRAM: &str = "agy";
const ARGS: &[&str] = &["usage", "--json"];
const INSTALL_FOLDER: &str = ".local/bin";
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub(super) enum Search {
    Off,
    Login,
    #[cfg(any(test, feature = "test"))]
    Path {
        path: Option<std::ffi::OsString>,
        home: Option<PathBuf>,
    },
}

#[derive(Clone)]
pub(super) struct Source {
    pub(super) search: Search,
    pub(super) timeout: Duration,
}

impl Source {
    pub(super) fn initial() -> Self {
        let search = if cfg!(any(test, feature = "test")) {
            Search::Off
        } else {
            Search::Login
        };
        Self {
            search,
            timeout: TIMEOUT,
        }
    }
}

pub(super) fn read(source: &Source, now: i64) -> Option<Answer> {
    let (path, home) = match &source.search {
        Search::Off => return None,
        Search::Login => (kg_process::user_path(), crate::host::program::user_home()),
        #[cfg(any(test, feature = "test"))]
        Search::Path { path, home } => (path.clone(), home.clone()),
    };
    let program = locate(
        path.as_deref(),
        kg_process::pathext().as_deref(),
        home.as_deref(),
    )?;
    let cwd = home
        .filter(|dir| dir.is_dir())
        .or_else(crate::host::program::user_home)
        .unwrap_or_else(std::env::temp_dir);
    let mut command = Command::new(program);
    command.args(ARGS).current_dir(cwd);
    Some(
        match kg_process::capture(command, source.timeout, || false) {
            Ok(output) => answer(output.code, &output.stdout, &output.stderr, now),
            Err(failed) if failed.kind() == io::ErrorKind::TimedOut => plain(
                UsageProvider::Agy,
                error("Antigravity did not answer in time."),
                now,
            ),
            Err(_) => plain(
                UsageProvider::Agy,
                error("Could not start Antigravity."),
                now,
            ),
        },
    )
}

fn locate(path: Option<&OsStr>, pathext: Option<&OsStr>, home: Option<&Path>) -> Option<PathBuf> {
    kg_process::find_program(Path::new(PROGRAM), path, pathext).or_else(|| {
        let candidate = home?.join(INSTALL_FOLDER).join(PROGRAM);
        kg_process::find_program(&candidate, None, pathext)
    })
}

fn answer(code: i32, stdout: &[u8], stderr: &str, now: i64) -> Answer {
    if let Ok(reply) = serde_json::from_slice::<Value>(stdout) {
        if code == 0 && reply.get("status").and_then(Value::as_str) == Some("SUCCESS") {
            let Some(groups) = reply
                .pointer("/command/data/groups")
                .and_then(Value::as_array)
            else {
                return plain(
                    UsageProvider::Agy,
                    error("Antigravity sent a reply kagan could not read."),
                    now,
                );
            };
            let (status, windows) = parse_groups(groups);
            return Answer {
                account: UsageAccount {
                    provider: UsageProvider::Agy,
                    email: None,
                    plan: None,
                    windows,
                    status,
                    fetched_at: Some(now),
                },
                busy: false,
            };
        }
        let json_detail = json_error(&reply);
        if json_detail.as_deref().is_some_and(is_auth_error) || is_auth_error(stderr) {
            return plain(UsageProvider::Agy, UsageStatus::Expired, now);
        }
        let message = json_detail
            .and_then(|detail| clean_detail(&detail))
            .or_else(|| clean_detail(stderr))
            .unwrap_or_else(|| "Antigravity could not give its usage.".to_owned());
        return plain(UsageProvider::Agy, error(&message), now);
    }
    if code != 0 {
        let out = String::from_utf8_lossy(stdout);
        if is_auth_error(stderr) || is_auth_error(&out) {
            return plain(UsageProvider::Agy, UsageStatus::Expired, now);
        }
        let message = clean_detail(stderr)
            .or_else(|| clean_detail(&out))
            .unwrap_or_else(|| "Antigravity could not give its usage.".to_owned());
        return plain(UsageProvider::Agy, error(&message), now);
    }
    plain(
        UsageProvider::Agy,
        error("Antigravity sent a reply kagan could not read."),
        now,
    )
}

fn json_error(reply: &Value) -> Option<String> {
    [
        "/error/message",
        "/error/code",
        "/error",
        "/command/error/message",
        "/command/error",
        "/message",
    ]
    .into_iter()
    .find_map(|pointer| reply.pointer(pointer).and_then(as_text))
}

fn clean_detail(raw: &str) -> Option<String> {
    let line = raw.lines().map(str::trim).find(|line| !line.is_empty())?;
    let line = line
        .strip_prefix("Error:")
        .or_else(|| line.strip_prefix("error:"))
        .map_or(line, str::trim);
    (!line.is_empty() && !line.starts_with('<') && line.chars().count() <= 160)
        .then(|| line.to_owned())
}

fn is_auth_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "sign in",
        "sign-in",
        "signed out",
        "not signed",
        "log in",
        "logged in",
        "logged out",
        "agy login",
        "unauthenticated",
        "unauthorized",
        "not authenticated",
        "authentication required",
        "authentication failed",
        "auth expired",
        "token expired",
        "session expired",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn parse_groups(groups: &[Value]) -> (UsageStatus, Vec<UsageWindow>) {
    let mut windows = Vec::new();
    for group in groups {
        let scope = group
            .get("name")
            .and_then(as_text)
            .and_then(|name| group_scope(&name));
        let Some(buckets) = group.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        let mut parsed: Vec<(u8, u32, UsageWindow)> = buckets
            .iter()
            .filter_map(|bucket| parse_bucket(bucket, scope.as_deref()))
            .collect();
        parsed.sort_by_key(|(tier, span, _)| (*tier, *span));
        windows.extend(parsed.into_iter().map(|(_, _, window)| window));
    }
    let status = if windows.is_empty() {
        UsageStatus::NoLimits
    } else {
        UsageStatus::Ok
    };
    (status, windows)
}

fn group_scope(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case("gemini models") {
        return Some("Gemini".to_owned());
    }
    if trimmed.eq_ignore_ascii_case("claude and gpt models") {
        return Some("Claude/GPT".to_owned());
    }
    let short = trimmed
        .strip_suffix(" Models")
        .or_else(|| trimmed.strip_suffix(" models"))
        .map(str::trim)
        .filter(|rest| !rest.is_empty())
        .unwrap_or(trimmed);
    Some(short.to_owned())
}

fn parse_bucket(bucket: &Value, scope: Option<&str>) -> Option<(u8, u32, UsageWindow)> {
    let remaining = bucket.get("remaining_fraction")?.as_f64()?;
    if !remaining.is_finite() {
        return None;
    }
    let raw_window = bucket.get("window").and_then(as_text)?;
    let (tier, span, base) = window_kind(&raw_window);
    let label = match scope {
        Some(scope) => format!("{base} · {scope}"),
        None => base,
    };
    let percent = ((1.0 - remaining) * 100.0).clamp(0.0, 100.0);
    let resets_at = bucket.get("reset_time").and_then(as_time);
    Some((
        tier,
        span,
        UsageWindow {
            label,
            percent,
            resets_at,
        },
    ))
}

fn window_kind(raw: &str) -> (u8, u32, String) {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "daily" | "1d" | "24h" => (1, 1, "1d".to_owned()),
        "weekly" | "7d" | "168h" => (2, 7, "7d".to_owned()),
        "monthly" | "30d" | "720h" => (3, 30, "30d".to_owned()),
        lower => {
            if let Some(hours) = lower.strip_suffix('h').and_then(|h| h.parse::<u32>().ok()) {
                (0, hours, format!("{hours}h"))
            } else {
                (4, 0, trimmed.to_owned())
            }
        }
    }
}

#[cfg(test)]
#[path = "agy_test.rs"]
mod agy_test;
