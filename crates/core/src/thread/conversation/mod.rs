use std::ffi::{OsStr, OsString};
use std::io::BufRead as _;
use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, AsyncApp, WeakEntity};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use kg_domain::{Conversation, Timestamp};
use serde::Deserialize;

use crate::Workspace;
use crate::host::database::Result;
use crate::workspace::closed;

use super::agent::{Known, Start};

mod written;

// Flags with which the person already picks the conversation, so kagan adds none of its own.
const CLAUDE_FLAGS: &[&str] = &[
    "-c",
    "--continue",
    "-r",
    "--resume",
    "--session-id",
    "--fork-session",
    "--from-pr",
    "--teleport",
    "-p",
    "--print",
    "--no-session-persistence",
];

const CODEX_SUBCOMMANDS: &[&str] = &["resume", "fork"];

const CURSOR_FLAGS: &[&str] = &["--continue", "--new-session-id", "--resume"];

const OPENCODE_FLAGS: &[&str] = &["--session", "-s", "--continue", "-c"];

const PI_FLAGS: &[&str] = &[
    "--session",
    "--session-id",
    "--continue",
    "-c",
    "--resume",
    "-r",
    "--fork",
    "--no-session",
];

const KIMI_FLAGS: &[&str] = &["--session", "-S", "--continue", "-c"];

const KIMI_FRESH: &str =
    "kagan could not tell which Kimi conversation was this thread's, so Kimi starts a new one.";

const CODEX_FRESH: &str =
    "kagan could not tell which Codex conversation was this thread's, so Codex starts a new one.";

const NO_CONVERSATION: &str =
    "This thread has no saved conversation to resume, so the agent starts a new one.";

const LOST_CONVERSATION: &str =
    "kagan could not find the agent's last conversation, so it starts a new one.";

enum Last {
    None,
    Gone,
    Kept(Conversation),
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

#[derive(Deserialize)]
struct CursorMeta {
    cwd: Option<PathBuf>,
}

/// The arguments that resume the thread's conversation or begin one kagan can find again, and a
/// notice when Start again could not resume.
pub(super) async fn args(
    this: &WeakEntity<Workspace>,
    known: &Known,
    record: &kg_domain::Thread,
    args: &[String],
    folder: &Path,
    start: Start,
    cx: &mut AsyncApp,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    match known {
        Known::Claude if picks(args, CLAUDE_FLAGS) => Ok((Vec::new(), None)),
        Known::Claude => claude(this, record, start, cx).await,
        Known::Codex if picks_codex(args) || start == Start::First => {
            if start == Start::First && !picks_codex(args) {
                written::note_when_written(this, record, folder, false, cx);
            }
            Ok((Vec::new(), None))
        }
        Known::Codex if !args.is_empty() => Ok((Vec::new(), Some(CODEX_FRESH))),
        Known::Codex => codex(this, record, folder, cx).await,
        Known::Cursor if picks(args, CURSOR_FLAGS) => Ok((Vec::new(), None)),
        Known::Cursor => cursor(this, record, folder, start, cx).await,
        Known::OpenCode if picks(args, OPENCODE_FLAGS) => Ok((Vec::new(), None)),
        Known::OpenCode => named(this, record, "--session", "ses_", start, cx).await,
        Known::Pi if picks(args, PI_FLAGS) => Ok((Vec::new(), None)),
        Known::Pi => named(this, record, "--session-id", "", start, cx).await,
        Known::Kimi if picks(args, KIMI_FLAGS) || start == Start::First => {
            if start == Start::First && !picks(args, KIMI_FLAGS) {
                written::note_when_written(this, record, folder, true, cx);
            }
            Ok((Vec::new(), None))
        }
        Known::Kimi => kimi(this, record, folder, cx).await,
    }
}

async fn claude(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    start: Start,
    cx: &mut AsyncApp,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let (database, config) = this
        .update(cx, |workspace, _| {
            (
                workspace.database.clone(),
                workspace.home("CLAUDE_CONFIG_DIR", ".claude"),
            )
        })
        .map_err(closed)?;
    let id = record.id.clone();
    let stored = database.call(move |store| store.conversation(&id)).await?;
    let last = match stored {
        None => Last::None,
        Some(conversation) => {
            cx.background_spawn(async move {
                if config.is_some_and(|config| claude_kept(&config, &conversation)) {
                    Last::Kept(conversation)
                } else {
                    Last::Gone
                }
            })
            .await
        }
    };
    remember(&database, &record.id, last, "--session-id", start).await
}

async fn codex(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    folder: &Path,
    cx: &mut AsyncApp,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let (database, codex_home) = this
        .update(cx, |workspace, _| {
            (
                workspace.database.clone(),
                workspace.home("CODEX_HOME", ".codex"),
            )
        })
        .map_err(closed)?;
    let id = record.id.clone();
    let (stored, since) = database
        .call(move |store| Ok((store.conversation(&id)?, store.last_started(&id)?)))
        .await?;
    let folder = folder.to_owned();
    let scan = folder.clone();
    let kept = stored.clone();
    let found = cx
        .background_spawn(async move {
            let sessions = codex_home?.join("sessions");
            kept.filter(|conversation| codex_kept(&sessions, conversation))
                .or_else(|| codex_started(&sessions, &scan, since?))
        })
        .await;
    let Some(conversation) = found else {
        written::note_when_written(this, record, &folder, false, cx);
        return Ok((Vec::new(), Some(CODEX_FRESH)));
    };
    if stored.as_ref() != Some(&conversation) {
        let id = record.id.clone();
        let save = conversation.clone();
        database
            .call(move |store| store.set_conversation(&id, &save))
            .await?;
    }
    Ok((resume("resume", &conversation), None))
}

async fn cursor(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    folder: &Path,
    start: Start,
    cx: &mut AsyncApp,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let (database, config) = this
        .update(cx, |workspace, _| {
            (workspace.database.clone(), workspace.cursor_root())
        })
        .map_err(closed)?;
    let id = record.id.clone();
    let stored = database.call(move |store| store.conversation(&id)).await?;
    let folder = folder.to_owned();
    let last = match stored {
        None => Last::None,
        Some(conversation) => {
            cx.background_spawn(async move {
                if config.is_some_and(|root| cursor_kept(&root, &conversation, &folder)) {
                    Last::Kept(conversation)
                } else {
                    Last::Gone
                }
            })
            .await
        }
    };
    remember(&database, &record.id, last, "--new-session-id", start).await
}

async fn remember(
    database: &crate::host::database::Database,
    thread: &kg_domain::ThreadId,
    last: Last,
    flag: &str,
    start: Start,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let notice = match last {
        Last::Kept(conversation) => return Ok((resume("--resume", &conversation), None)),
        Last::None => NO_CONVERSATION,
        Last::Gone => LOST_CONVERSATION,
    };
    let conversation = Conversation::fresh();
    let id = thread.clone();
    let stored = conversation.clone();
    database
        .call(move |store| store.set_conversation(&id, &stored))
        .await?;
    Ok((
        resume(flag, &conversation),
        (start == Start::Again).then_some(notice),
    ))
}

async fn named(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    flag: &str,
    prefix: &str,
    start: Start,
    cx: &mut AsyncApp,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let database = crate::workspace::database(this, cx)?;
    let id = record.id.clone();
    let stored = database.call(move |store| store.conversation(&id)).await?;
    let conversation = stored.clone().unwrap_or_else(Conversation::fresh);
    if stored.is_none() {
        let id = record.id.clone();
        let save = conversation.clone();
        database
            .call(move |store| store.set_conversation(&id, &save))
            .await?;
    }
    Ok((
        vec![OsString::from(flag), session(prefix, &conversation)],
        (stored.is_none() && start == Start::Again).then_some(NO_CONVERSATION),
    ))
}

// OpenCode 2.x refuses a session id that does not start with `ses_`; its own ids carry it.
fn session(prefix: &str, conversation: &Conversation) -> OsString {
    if conversation.as_str().starts_with(prefix) {
        conversation.to_string().into()
    } else {
        format!("{prefix}{conversation}").into()
    }
}

async fn kimi(
    this: &WeakEntity<Workspace>,
    record: &kg_domain::Thread,
    folder: &Path,
    cx: &mut AsyncApp,
) -> Result<(Vec<OsString>, Option<&'static str>)> {
    let (database, root) = this
        .update(cx, |workspace, _| {
            (
                workspace.database.clone(),
                workspace.home("KIMI_CODE_HOME", ".kimi-code"),
            )
        })
        .map_err(closed)?;
    let id = record.id.clone();
    let (stored, since) = database
        .call(move |store| Ok((store.conversation(&id)?, store.last_started(&id)?)))
        .await?;
    let folder = folder.to_owned();
    let scan = folder.clone();
    let kept = stored.clone();
    let found = cx
        .background_spawn(async move {
            let root = root?;
            kept.filter(|conversation| kimi_kept(&root, conversation))
                .or_else(|| kimi_started(&root, &scan, since?))
        })
        .await;
    let Some(conversation) = found else {
        let notice = if stored.is_some() {
            LOST_CONVERSATION
        } else {
            KIMI_FRESH
        };
        written::note_when_written(this, record, &folder, true, cx);
        return Ok((Vec::new(), Some(notice)));
    };
    if stored.as_ref() != Some(&conversation) {
        let id = record.id.clone();
        let save = conversation.clone();
        database
            .call(move |store| store.set_conversation(&id, &save))
            .await?;
    }
    Ok((kimi_resume(&conversation), None))
}

fn resume(word: &str, conversation: &Conversation) -> Vec<OsString> {
    vec![OsString::from(word), conversation.to_string().into()]
}

fn kimi_resume(conversation: &Conversation) -> Vec<OsString> {
    vec![
        OsString::from("--session"),
        format!("session_{conversation}").into(),
    ]
}

fn picks(args: &[String], flags: &[&str]) -> bool {
    args.iter().any(|arg| {
        flags.iter().any(|flag| {
            arg.strip_prefix(flag)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
        })
    })
}

fn picks_codex(args: &[String]) -> bool {
    args.iter()
        .any(|arg| CODEX_SUBCOMMANDS.contains(&arg.as_str()))
}

impl Workspace {
    fn cursor_root(&self) -> Option<PathBuf> {
        self.home_set("CURSOR_CONFIG_DIR")
            .or_else(|| {
                crate::host::program::home_set("XDG_CONFIG_HOME").map(|dir| dir.join("cursor"))
            })
            .or_else(|| crate::host::program::user_home().map(|home| home.join(".cursor")))
    }
}

// Kimi Code writes `sessions/<workspace>/session_<uuid>/state.json`. `--session` resumes that id
// and does not create one, so the id has to be read from the file. The layout is what Kimi Code
// 2.4 writes, and what herdr resumes with `kimi --session <id>`.
fn kimi_kept(root: &Path, conversation: &Conversation) -> bool {
    let name = format!("session_{conversation}");
    entries(&root.join("sessions"))
        .any(|workspace| workspace.join(&name).join("state.json").is_file())
}

fn kimi_started(root: &Path, folder: &Path, since: kg_domain::Timestamp) -> Option<Conversation> {
    match kimi_matches(root, folder, since).as_slice() {
        [only] => Some(only.clone()),
        _ => None,
    }
}

pub(super) fn kimi_matches(
    root: &Path,
    folder: &Path,
    since: kg_domain::Timestamp,
) -> Vec<Conversation> {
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

#[derive(Deserialize)]
struct KimiState {
    id: String,
    cwd: PathBuf,
    #[serde(rename = "createdAt")]
    created_at: i64,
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
fn claude_kept(config: &Path, conversation: &Conversation) -> bool {
    let name = format!("{conversation}.jsonl");
    entries(&config.join("projects")).any(|folder| folder.join(&name).is_file())
}

// Codex writes `sessions/<year>/<month>/<day>/rollout-<local time>-<id>.jsonl`.
fn codex_kept(sessions: &Path, conversation: &Conversation) -> bool {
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
fn codex_started(sessions: &Path, folder: &Path, since: Timestamp) -> Option<Conversation> {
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

// Cursor Agent 2026.10.22 writes `chats/<hash>/<id>/` under `CURSOR_CONFIG_DIR`,
// `$XDG_CONFIG_HOME/cursor`, or `~/.cursor`. `meta.json` records `cwd`. The first
// start passes `--new-session-id`, which reserves that directory. Start again
// passes `--resume` only while it is still there and the recorded folder is this
// thread's. A different folder belongs to another thread.
fn cursor_kept(config: &Path, conversation: &Conversation, folder: &Path) -> bool {
    let name = conversation.to_string();
    let folder = dunce::canonicalize(folder).ok();
    entries(&config.join("chats")).any(|bucket| {
        let dir = bucket.join(&name);
        dir.is_dir()
            && match cursor_cwd(&dir) {
                None => true,
                Some(cwd) => folder.as_ref().is_some_and(|folder| {
                    dunce::canonicalize(&cwd).is_ok_and(|cwd| cwd == *folder)
                }),
            }
    })
}

fn cursor_cwd(dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(dir.join("meta.json")).ok()?;
    serde_json::from_str::<CursorMeta>(&text).ok()?.cwd
}

fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn a_flag_picks_a_conversation_only_as_a_whole_flag() {
        assert!(picks(&args(&["--resume", "abc"]), CLAUDE_FLAGS));
        assert!(picks(&args(&["--resume=abc"]), CLAUDE_FLAGS));
        assert!(picks(&args(&["-c"]), CLAUDE_FLAGS));
        assert!(!picks(&args(&["--resume-from", "abc"]), CLAUDE_FLAGS));
        assert!(!picks(&args(&["--person-arg"]), CLAUDE_FLAGS));
    }

    #[test]
    fn a_codex_subcommand_picks_a_conversation() {
        assert!(picks_codex(&args(&["resume", "abc"])));
        assert!(picks_codex(&args(&["fork"])));
        assert!(!picks_codex(&args(&["--model", "x"])));
    }

    #[test]
    fn an_opencode_session_gets_the_ses_prefix_once() {
        let plain: Conversation = "8b9d5498-59fe-401d-b04c-59fb8191b809".parse().unwrap();
        assert_eq!(
            session("ses_", &plain),
            OsString::from("ses_8b9d5498-59fe-401d-b04c-59fb8191b809")
        );
        assert_eq!(session("", &plain), OsString::from(plain.as_str()));
        let named: Conversation = "ses_8b9d".parse().unwrap();
        assert_eq!(session("ses_", &named), OsString::from("ses_8b9d"));
    }

    #[test]
    fn a_cursor_resume_or_new_id_picks_a_conversation() {
        assert!(picks(&args(&["--resume", "abc"]), CURSOR_FLAGS));
        assert!(picks(&args(&["--continue"]), CURSOR_FLAGS));
        assert!(picks(&args(&["--new-session-id=abc"]), CURSOR_FLAGS));
        assert!(!picks(&args(&["--plugin-dir", "x"]), CURSOR_FLAGS));
    }
}
