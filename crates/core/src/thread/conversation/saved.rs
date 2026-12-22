use std::ffi::OsStr;
use std::io::BufRead as _;
use std::path::{Path, PathBuf};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use kg_domain::{Conversation, Timestamp};
use serde::Deserialize;

#[derive(Deserialize)]
struct KimiState {
    id: String,
    cwd: PathBuf,
    #[serde(rename = "createdAt")]
    created_at: i64,
}

// Kimi Code writes `sessions/<workspace>/session_<uuid>/state.json`. `--session` resumes that id
// and does not create one, so the id has to be read from the file. The layout is what Kimi Code
// 2.4 writes, and what herdr resumes with `kimi --session <id>`.
pub(super) fn kimi_kept(root: &Path, conversation: &Conversation) -> bool {
    let name = format!("session_{conversation}");
    entries(&root.join("sessions"))
        .any(|workspace| workspace.join(&name).join("state.json").is_file())
}

pub(super) fn kimi_started(root: &Path, folder: &Path, since: Timestamp) -> Option<Conversation> {
    match kimi_matches(root, folder, since).as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

pub(super) fn kimi_matches(root: &Path, folder: &Path, since: Timestamp) -> Vec<Conversation> {
    let folder = dunce::canonicalize(folder).ok();
    entries(&root.join("sessions"))
        .flat_map(|workspace| entries(&workspace))
        .filter_map(|dir| kimi_state(&dir.join("state.json")))
        .filter(move |(_, cwd, created_at)| {
            *created_at >= since.0 && dunce::canonicalize(cwd).ok() == folder
        })
        .map(|(id, _, _)| id)
        .collect()
}

fn kimi_state(file: &Path) -> Option<(Conversation, PathBuf, i64)> {
    let text = std::fs::read_to_string(file).ok()?;
    let state: KimiState = serde_json::from_str(&text).ok()?;
    let id = state.id.strip_prefix("session_")?.parse().ok()?;
    Some((id, state.cwd, state.created_at))
}

// Claude Code writes a conversation to `projects/<folder>/<id>.jsonl` once something is said, and
// `--resume` with an id it has not written fails. The folder name is Claude's own encoding of the
// working folder, so every folder is searched for the id.
pub(super) fn claude_kept(config: &Path, conversation: &Conversation) -> bool {
    let name = format!("{conversation}.jsonl");
    entries(&config.join("projects")).any(|folder| folder.join(&name).is_file())
}

#[derive(Deserialize)]
struct CodexLine {
    #[serde(rename = "type")]
    kind: String,
    payload: CodexMeta,
}

#[derive(Deserialize)]
struct CodexMeta {
    id: Conversation,
    cwd: PathBuf,
    timestamp: String,
}

// Codex writes `sessions/<year>/<month>/<day>/rollout-<local time>-<id>.jsonl`.
pub(super) fn codex_kept(sessions: &Path, conversation: &Conversation) -> bool {
    let end = format!("-{conversation}.jsonl");
    days(sessions, Date::MIN)
        .flat_map(|day| entries(&day))
        .any(|file| {
            file.file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|name| name.ends_with(&end))
        })
}

// The one conversation Codex began in this folder since the thread's last start. The first line of
// each file names its folder and its start in UTC; the folder names are local dates, so the day
// before the start is read too. Two candidates, or none, find nothing.
pub(super) fn codex_started(
    sessions: &Path,
    folder: &Path,
    since: Timestamp,
) -> Option<Conversation> {
    match codex_matches(sessions, folder, since).as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

pub(super) fn codex_matches(sessions: &Path, folder: &Path, since: Timestamp) -> Vec<Conversation> {
    let Some(folder) = dunce::canonicalize(folder).ok() else {
        return Vec::new();
    };
    let Ok(since) = jiff::Timestamp::from_millisecond(since.0) else {
        return Vec::new();
    };
    let Ok(first) = since.to_zoned_datetime(TimeZone::UTC).date().yesterday() else {
        return Vec::new();
    };
    days(sessions, first)
        .flat_map(|day| entries(&day))
        .filter(|file| file.extension() == Some(OsStr::new("jsonl")))
        .filter_map(|file| codex_meta(&file))
        .filter(|(meta, started)| {
            *started >= since && dunce::canonicalize(&meta.cwd).is_ok_and(|cwd| cwd == folder)
        })
        .map(|(meta, _)| meta.id)
        .collect()
}

fn codex_meta(file: &Path) -> Option<(CodexMeta, jiff::Timestamp)> {
    let mut line = String::new();
    std::io::BufReader::new(std::fs::File::open(file).ok()?)
        .read_line(&mut line)
        .ok()?;
    let line: CodexLine = serde_json::from_str(&line).ok()?;
    let started = line.payload.timestamp.parse().ok()?;
    (line.kind == "session_meta").then_some((line.payload, started))
}

fn days(sessions: &Path, first: Date) -> impl Iterator<Item = PathBuf> + use<> {
    entries(sessions)
        .flat_map(|year| entries(&year))
        .flat_map(|month| entries(&month))
        .filter(move |day| date(day).is_some_and(|date| date >= first))
}

fn date(day: &Path) -> Option<Date> {
    let mut parts = day
        .iter()
        .rev()
        .map(|part| part.to_str()?.parse::<i16>().ok());
    let (day, month, year) = (parts.next()??, parts.next()??, parts.next()??);
    Date::new(year, i8::try_from(month).ok()?, i8::try_from(day).ok()?).ok()
}

fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}
